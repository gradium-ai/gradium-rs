//! What a client authenticates with: an API key, the identity its workload has on its
//! platform, or a temporary token.

mod workload_identity;

pub use workload_identity::{
    DEFAULT_AUDIENCE, DEFAULT_EXCHANGE_TIMEOUT, DEFAULT_RENEWAL_MARGIN, DEFAULT_RETRY_DELAY,
    WorkloadIdentity,
};

use crate::Result;
use crate::api::TempToken;

secret! {
    /// A Gradium API key.
    ApiKey;
    /// The token by which a platform, such as Kubernetes or GitHub Actions, vouches for a
    /// workload: an OpenID Connect JWT.
    IdentityToken;
}

text! {
    /// The ID of an identity provider: a platform your organization trusts to vouch for its
    /// workloads.
    ProviderId;
    /// Who an identity token is meant for: its `aud` claim.
    Audience;
}

/// What a client authenticates with.
///
/// Each kind converts into it. A string does not, as it could be an API key or a temporary
/// token.
///
/// # Example
///
/// ```
/// use gradium::{ApiKey, Client, Credentials, Location};
///
/// let credentials = Credentials::from(ApiKey::from("your-api-key"));
/// let client = Client::from_location(credentials, Location::EU);
/// ```
#[derive(Debug, Clone)]
pub enum Credentials {
    ApiKey(ApiKey),
    /// The client gets short-lived access tokens and renews them.
    WorkloadIdentity(WorkloadIdentity),
    /// The client can open one WebSocket, and send no HTTP request. See
    /// [`Client::generate_temp_token`](crate::Client::generate_temp_token).
    TempToken(TempToken),
}

impl Credentials {
    /// The credentials that the environment holds, the first found of:
    ///
    /// 1. an API key in `GRADIUM_API_KEY`;
    /// 2. a workload identity, when `GRADIUM_PROVIDER_UID` is set. See
    ///    [`WorkloadIdentity::from_env`].
    ///
    /// An empty variable counts as unset.
    ///
    /// # Errors
    ///
    /// Fails if there are none, or if the workload identity has no identity token.
    pub fn from_env() -> Result<Self> {
        if let Some(api_key) = env("GRADIUM_API_KEY") {
            return Ok(ApiKey::from(api_key).into());
        }
        let Some(identity) = WorkloadIdentity::from_env()? else {
            bail!(
                "no credentials: pass some, or set GRADIUM_API_KEY (or GRADIUM_PROVIDER_UID for \
                 a workload identity)"
            );
        };
        Ok(identity.into())
    }
}

/// An environment variable, unless it is empty.
pub(crate) fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

impl From<ApiKey> for Credentials {
    fn from(api_key: ApiKey) -> Self {
        Self::ApiKey(api_key)
    }
}

impl From<TempToken> for Credentials {
    fn from(temp_token: TempToken) -> Self {
        Self::TempToken(temp_token)
    }
}

impl From<WorkloadIdentity> for Credentials {
    fn from(identity: WorkloadIdentity) -> Self {
        Self::WorkloadIdentity(identity)
    }
}
