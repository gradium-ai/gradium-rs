//! How the client sends its requests, over HTTP and WebSockets.

use super::{Client, JsonLines, USER_AGENT};
use crate::auth::Credentials;
use crate::{Error, Result};
use reqwest::{
    Method, RequestBuilder, StatusCode, Upgraded,
    header::{self, HeaderMap},
    multipart::Form,
    redirect,
};
use serde::{Serialize, de::DeserializeOwned};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        protocol::Role,
    },
};

pub(crate) type WebSocket = WebSocketStream<Upgraded>;

const MAX_REDIRECTS: usize = 10;

/// The HTTP client of the API. It only follows the redirects that stay on the same server.
///
/// `reqwest` removes the `authorization` header when a redirect leads to another host, but
/// it would send the other headers there, `x-api-key` among them.
///
/// # Panics
///
/// Panics if the TLS backend cannot be initialized, like `reqwest::Client::new`.
pub(super) fn http_client() -> reqwest::Client {
    let policy = redirect::Policy::custom(|attempt| {
        let from = attempt.previous().last().map(url::Url::origin);
        if from != Some(attempt.url().origin()) {
            attempt.error("refused a redirect to another server")
        } else if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    });
    // A WebSocket cannot be opened on an HTTP/2 connection.
    reqwest::Client::builder()
        .http1_only()
        .redirect(policy)
        .build()
        .expect("cannot create the HTTP client")
}

impl Client {
    fn url(&self, endpoint: &str) -> String {
        let tls = if self.use_https { "s" } else { "" };
        let separator = if self.path.as_str().is_empty() { "" } else { "/" };
        format!("http{tls}://{}/{}{separator}{endpoint}", self.server_addr, self.path)
    }

    fn http_url(&self, endpoint: &str) -> Result<url::Url> {
        url::Url::parse(&self.url(endpoint)).map_err(Error::other)
    }

    /// The headers of every request: the credentials, the user agent, the source and the
    /// additional ones.
    async fn headers(&self) -> anyhow::Result<HeaderMap> {
        let credentials = match &self.credentials {
            Credentials::ApiKey(key) => {
                Some((header::HeaderName::from_static("x-api-key"), key.as_str().to_string()))
            }
            Credentials::WorkloadIdentity(identity) => {
                let token = identity.access_token(&self.url("oauth/token")).await?;
                Some((header::AUTHORIZATION, format!("Bearer {}", token.as_str())))
            }
            // It goes in the URL: see `open_websocket`.
            Credentials::TempToken(_) => None,
        };
        let mut headers = HeaderMap::new();
        if let Some((name, value)) = credentials {
            let mut value = header::HeaderValue::from_str(&value)?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        headers.insert(header::USER_AGENT, header::HeaderValue::from_static(USER_AGENT));
        headers.insert("x-api-source", header::HeaderValue::from_str(self.api_source.as_str())?);
        for (name, value) in &self.additional_headers {
            headers.insert(
                header::HeaderName::from_bytes(name.as_str().as_bytes())?,
                header::HeaderValue::from_str(value.as_str())?,
            );
        }
        Ok(headers)
    }

    /// Opens a WebSocket on an endpoint.
    ///
    /// `reqwest` sends the handshake, not `tungstenite`: when the server refuses it, the
    /// latter closes the connection without waiting for the whole reason.
    pub(crate) async fn open_websocket(&self, endpoint: &str) -> Result<WebSocket> {
        let mut url = self.http_url(endpoint)?;
        if let Credentials::TempToken(token) = &self.credentials {
            url.query_pairs_mut().append_pair("token", token.as_str());
        }
        let key = generate_key();
        let request = self
            .http
            .get(url)
            .headers(self.headers().await?)
            .header(header::CONNECTION, "Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_KEY, &key);
        // The URL may hold a token, which must not show in an error.
        let response = request.send().await.map_err(|error| Error::other(error.without_url()))?;
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            return Err(refusal(response).await);
        }
        let accepted_key = response.headers().get(header::SEC_WEBSOCKET_ACCEPT);
        if accepted_key.is_none_or(|accepted| *accepted != derive_accept_key(key.as_bytes())) {
            bail!("the server did not accept the WebSocket handshake");
        }
        let connection =
            response.upgrade().await.map_err(|error| Error::other(error.without_url()))?;
        Ok(WebSocketStream::from_raw_socket(connection, Role::Client, None).await)
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &impl Serialize,
    ) -> Result<T> {
        let mut url = self.http_url(endpoint)?;
        add_query(&mut url, query)?;
        send(self.request(Method::GET, url).await?).await
    }

    pub(crate) async fn get_bytes(&self, endpoint: &str) -> Result<Vec<u8>> {
        let url = self.http_url(endpoint)?;
        let response = accepted(self.request(Method::GET, url).await?).await?;
        Ok(response.bytes().await.map_err(Error::other)?.into())
    }

    pub(crate) async fn post_form<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        form: Form,
    ) -> Result<T> {
        let url = self.http_url(endpoint)?;
        send(self.request(Method::POST, url).await?.multipart(form)).await
    }

    pub(crate) async fn post_form_for_lines(
        &self,
        endpoint: &str,
        form: Form,
    ) -> Result<JsonLines> {
        let url = self.http_url(endpoint)?;
        let request = self.request(Method::POST, url).await?.multipart(form);
        Ok(JsonLines::new(accepted(request).await?))
    }

    pub(crate) async fn post_json_for_lines(
        &self,
        endpoint: &str,
        body: &impl Serialize,
    ) -> Result<JsonLines> {
        let url = self.http_url(endpoint)?;
        let request = self.request(Method::POST, url).await?.json(body);
        Ok(JsonLines::new(accepted(request).await?))
    }

    pub(crate) async fn send_json<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        body: &impl Serialize,
    ) -> Result<T> {
        let url = self.http_url(endpoint)?;
        send(self.request(method, url).await?.json(body)).await
    }

    pub(crate) async fn delete(&self, endpoint: &str) -> Result<()> {
        let url = self.http_url(endpoint)?;
        accepted(self.request(Method::DELETE, url).await?).await?;
        Ok(())
    }

    async fn request(&self, method: Method, url: url::Url) -> Result<RequestBuilder> {
        if let Credentials::TempToken(_) = self.credentials {
            bail!("a temporary token only opens a WebSocket: use other credentials");
        }
        let mut headers = self.headers().await?;
        // The body sets its own content type.
        headers.remove(header::CONTENT_TYPE);
        Ok(self.http.request(method, url).headers(headers))
    }
}

/// Sends an HTTP request and decodes its JSON response.
async fn send<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    accepted(request).await?.json().await.map_err(Error::other)
}

/// Sends an HTTP request, and fails unless the server accepts it.
///
/// When the server refuses the request, the error is an [`Error::Http`].
async fn accepted(request: RequestBuilder) -> Result<reqwest::Response> {
    let response = request.send().await.map_err(Error::other)?;
    if response.status().is_success() { Ok(response) } else { Err(refusal(response).await) }
}

/// The error for a response that is not the one asked for.
async fn refusal(response: reqwest::Response) -> Error {
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        let body = response.text().await.unwrap_or_default();
        return Error::Http { status, detail: error_detail(&body) };
    }
    // Such as a redirect that says not where to.
    Error::other(anyhow::anyhow!("unexpected status from server: {status}"))
}

/// The reason in an error body: a string, or a list of validation errors.
fn error_detail(body: &str) -> Option<String> {
    let body: serde_json::Value = serde_json::from_str(body).ok()?;
    match body.get("detail")? {
        serde_json::Value::Null => None,
        serde_json::Value::String(detail) => Some(detail.clone()),
        detail => Some(detail.to_string()),
    }
}

/// Adds the fields of `query` that are set.
fn add_query(url: &mut url::Url, query: &impl Serialize) -> anyhow::Result<()> {
    let serde_json::Value::Object(fields) = serde_json::to_value(query)? else {
        return Ok(());
    };
    if fields.is_empty() {
        return Ok(());
    }
    let mut pairs = url.query_pairs_mut();
    for (name, value) in &fields {
        match value {
            serde_json::Value::String(value) => pairs.append_pair(name, value),
            value => pairs.append_pair(name, &value.to_string()),
        };
    }
    Ok(())
}

/// Encodes an ID as one URL path segment, so that it can never reach another endpoint.
pub(crate) fn path_segment(id: &str) -> anyhow::Result<String> {
    // `url` skips dot segments, and drops tabs and newlines.
    if matches!(id, "" | "." | "..") || id.contains(['\t', '\n', '\r']) {
        anyhow::bail!("{id:?} is not a valid ID");
    }
    let mut url = url::Url::parse("http://localhost")?;
    url.path_segments_mut().map_err(|()| anyhow::anyhow!("cannot encode {id:?}"))?.push(id);
    Ok(url.path().trim_start_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use crate::{ApiKey, Client, Location};

    fn client(location: Location) -> Client {
        Client::from_location(ApiKey::from("key"), location)
    }

    #[test]
    fn locations_select_the_regional_endpoint() {
        let expected = "https://us.api.gradium.ai/api/usages/credits";
        assert_eq!(client(Location::US).url("usages/credits"), expected);
        let moved = client(Location::EU).with_base_url("http://localhost:8080/custom").unwrap();
        assert_eq!(moved.with_location(Location::US).url("usages/credits"), expected);
    }

    #[test]
    fn base_urls_give_the_scheme_the_port_and_the_path() {
        for (base_url, expected) in [
            ("http://localhost:8080/v2", "http://localhost:8080/v2/"),
            ("https://example.com", "https://example.com/"),
            ("https://example.com/api/", "https://example.com/api/"),
        ] {
            let client = client(Location::EU).with_base_url(base_url).unwrap();
            assert_eq!(client.url("speech/tts"), format!("{expected}speech/tts"));
        }
    }

    #[test]
    fn base_urls_of_another_scheme_are_refused() {
        // They must not turn TLS off.
        for base_url in ["wss://example.com/api", "ws://example.com/api", "ftp://example.com"] {
            let error = client(Location::EU).with_base_url(base_url).unwrap_err();
            assert!(error.to_string().contains("neither http nor https"), "{error}");
        }
    }
}
