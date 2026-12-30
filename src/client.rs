//! The client to use the Gradium API with.

mod json_lines;
mod transport;

pub(crate) use json_lines::JsonLines;
pub(crate) use transport::{WebSocket, path_segment};

use crate::Result;
use crate::api::TempToken;
use crate::auth::{ApiKey, Credentials, WorkloadIdentity, env};
use anyhow::Context;

secret! {
    /// The value of an additional HTTP header.
    HeaderValue;
}

text! {
    /// The URL the endpoints are under, such as `https://api.gradium.ai/api`.
    BaseUrl;
    /// A host, with an optional port.
    ServerAddr;
    /// The path of a URL, without its first `/`.
    UrlPath;
    /// Names the calling client, in the `x-api-source` header.
    ApiSource;
    HeaderName;
}

const DEFAULT_API_SOURCE: &str = concat!("rust-client/", env!("CARGO_PKG_VERSION"));

/// The `user-agent` header of every request to the API.
pub(crate) const USER_AGENT: &str = concat!("gradium-rs/", env!("CARGO_PKG_VERSION"));

/// A deployment of the Gradium API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Default,
    EU,
    US,
}

impl Location {
    pub fn as_str(&self) -> &'static str {
        match self {
            Location::Default => "default",
            Location::EU => "eu",
            Location::US => "us",
        }
    }

    pub fn server_addr(&self) -> ServerAddr {
        match self {
            Location::Default => "api.gradium.ai",
            Location::EU => "eu.api.gradium.ai",
            Location::US => "us.api.gradium.ai",
        }
        .into()
    }
}

/// The client of the Gradium API.
///
/// It is cheap to clone, and the clones share their HTTP connections.
///
/// | | From a known input | Message by message | Several requests |
/// |---|---|---|---|
/// | Text to speech | [`tts`](Self::tts), [`tts_stream`](Self::tts_stream) | [`tts_realtime`](Self::tts_realtime) | [`tts_multiplex`](Self::tts_multiplex) |
/// | Speech to text | [`stt`](Self::stt), [`stt_stream`](Self::stt_stream) | [`stt_realtime`](Self::stt_realtime) | [`stt_multiplex`](Self::stt_multiplex) |
/// | Speech to speech | [`s2s`](Self::s2s), [`s2s_stream`](Self::s2s_stream) | [`s2s_realtime`](Self::s2s_realtime) | [`s2s_multiplex`](Self::s2s_multiplex) |
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, api::{AudioFormat, TtsSetup}};
///
/// # async fn example() -> anyhow::Result<()> {
/// let client = Client::from_env(None, None)?;
/// let setup = TtsSetup::builder()
///     .voice_id("Bla6SbVMczYnOhfK")
///     .output_format(AudioFormat::Wav)
///     .build();
/// let result = client.tts(setup, "Hello, world!").await?;
/// tokio::fs::write("output.wav", result.raw_data()).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Client {
    credentials: Credentials,
    server_addr: ServerAddr,
    use_https: bool,
    /// What the path of every endpoint starts with.
    path: UrlPath,
    api_source: ApiSource,
    /// Sent with every request. They replace the client's own headers.
    additional_headers: Vec<(HeaderName, HeaderValue)>,
    http: reqwest::Client,
}

/// Creating and configuring a client.
impl Client {
    /// Creates a client for a location, with an `ApiKey`, a `WorkloadIdentity` or
    /// a `TempToken`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{ApiKey, Client, Location};
    ///
    /// let client = Client::from_location(ApiKey::from("your-api-key"), Location::EU);
    /// ```
    pub fn from_location(credentials: impl Into<Credentials>, location: Location) -> Self {
        Self {
            credentials: credentials.into(),
            server_addr: location.server_addr(),
            use_https: true,
            path: "api".into(),
            api_source: DEFAULT_API_SOURCE.into(),
            additional_headers: Vec::new(),
            http: transport::http_client(),
        }
    }

    /// Creates a client from the environment.
    ///
    /// # Arguments
    ///
    /// * `base_url` - If `None`, `GRADIUM_BASE_URL`, or else the default location
    /// * `credentials` - If `None`, those of the environment. See [`Credentials::from_env`]
    ///
    /// # Errors
    ///
    /// Fails without credentials, or if the base URL is not one.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{ApiKey, Client};
    ///
    /// let client = Client::from_env(None, None)?;
    /// let with_my_key = Client::from_env(None, Some(ApiKey::from("my-key").into()))?;
    /// # Ok::<(), anyhow::Error>(())
    /// ```
    pub fn from_env(base_url: Option<BaseUrl>, credentials: Option<Credentials>) -> Result<Self> {
        let credentials = credentials.map_or_else(Credentials::from_env, Ok)?;
        let client = Self::from_location(credentials, Location::Default);
        match base_url.or_else(|| env("GRADIUM_BASE_URL").map(Into::into)) {
            Some(base_url) => client.with_base_url(base_url),
            None => Ok(client),
        }
    }

    /// Replaces the credentials with an API key.
    pub fn with_api_key(mut self, api_key: impl Into<ApiKey>) -> Self {
        self.credentials = Credentials::ApiKey(api_key.into());
        self
    }

    /// Replaces the credentials with the identity this workload has on its platform.
    ///
    /// The client gets short-lived access tokens and renews them.
    pub fn with_workload_identity(mut self, identity: WorkloadIdentity) -> Self {
        self.credentials = Credentials::WorkloadIdentity(identity);
        self
    }

    /// Replaces the credentials with a temporary token, which opens a single WebSocket.
    ///
    /// See [`generate_temp_token`](Self::generate_temp_token).
    pub fn with_temp_token(mut self, temp_token: impl Into<TempToken>) -> Self {
        self.credentials = Credentials::TempToken(temp_token.into());
        self
    }

    /// Uses the endpoints of a location.
    pub fn with_location(mut self, location: Location) -> Self {
        self.server_addr = location.server_addr();
        self.use_https = true;
        self.path = "api".into();
        self
    }

    /// Uses the endpoints under a URL, such as `https://api.gradium.ai/api`.
    ///
    /// # Errors
    ///
    /// Fails if the URL is not valid, names no host, or is neither `http` nor `https`.
    pub fn with_base_url(mut self, base_url: impl Into<BaseUrl>) -> Result<Self> {
        let base_url = base_url.into();
        let url = url::Url::parse(base_url.as_str())
            .with_context(|| format!("{base_url:?} is not a valid URL"))?;
        let host = url.host_str().with_context(|| format!("{base_url:?} has no host"))?;
        self.server_addr = match url.port() {
            Some(port) => format!("{host}:{port}").into(),
            None => host.into(),
        };
        self.use_https = match url.scheme() {
            "https" => true,
            "http" => false,
            _ => bail!("{base_url:?} is neither http nor https"),
        };
        self.path = url.path().trim_matches('/').into();
        Ok(self)
    }

    /// Sets the host to connect to, with an optional port.
    pub fn with_server_addr(mut self, server_addr: impl Into<ServerAddr>) -> Self {
        self.server_addr = server_addr.into();
        self
    }

    /// Sets whether to use TLS. Leave it on, except for a local server.
    pub fn with_https(mut self, use_https: bool) -> Self {
        self.use_https = use_https;
        self
    }

    /// Sets what the path of every endpoint starts with. It is `api` by default.
    pub fn with_path(mut self, path: impl Into<UrlPath>) -> Self {
        self.path = path.into();
        self
    }

    /// Adds an HTTP header to every request.
    pub fn with_additional_header(
        mut self,
        name: impl Into<HeaderName>,
        value: impl Into<HeaderValue>,
    ) -> Self {
        self.additional_headers.push((name.into(), value.into()));
        self
    }

    /// Sets the name of the calling client, in the `x-api-source` header.
    pub fn with_api_source(mut self, api_source: impl Into<ApiSource>) -> Self {
        self.api_source = api_source.into();
        self
    }
}
