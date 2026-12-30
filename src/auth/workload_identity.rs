//! Workload Identity Federation: authenticating with the identity a workload already has
//! on its platform, instead of an API key.

use super::{Audience, IdentityToken, ProviderId, env};
use crate::api::oauth::{AccessToken, exchange_token};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// The audience a provider expects, unless it was set up with another. See
/// [`WorkloadIdentity::with_audience`].
pub const DEFAULT_AUDIENCE: &str = "https://api.gradium.ai";

/// See [`WorkloadIdentity::with_exchange_timeout`].
pub const DEFAULT_EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);
/// See [`WorkloadIdentity::with_renewal_margin`].
pub const DEFAULT_RENEWAL_MARGIN: Duration = Duration::from_secs(60);
/// See [`WorkloadIdentity::with_retry_delay`].
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(10);

type Answer = Pin<Box<dyn Future<Output = Result<IdentityToken>> + Send>>;

/// The identity a workload has on its platform, such as Kubernetes, a cloud or a CI.
///
/// The client exchanges the platform's identity token, an OpenID Connect JWT, for a
/// Gradium access token. It does so on its first request, then again shortly before the
/// access token expires. Clones share the access token, one per base URL,
/// until a `with_` method changes the settings of one.
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, Location, WorkloadIdentity};
///
/// // Kubernetes keeps this file up to date.
/// let identity = WorkloadIdentity::from_file("provider-id", "/var/run/secrets/gradium/token");
/// let client = Client::from_location(identity, Location::Default);
/// ```
#[derive(Clone)]
pub struct WorkloadIdentity {
    provider_id: ProviderId,
    identity_token: Arc<dyn Fn(&Audience) -> Answer + Send + Sync>,
    audience: Audience,
    exchange_timeout: Duration,
    renewal_margin: Duration,
    retry_delay: Duration,
    /// By exchange endpoint: a token is only sent to the deployment that issued it.
    caches: Arc<Mutex<HashMap<String, Arc<Cache>>>>,
    /// Shared across exchanges; built lazily with redirects disabled.
    http: Arc<tokio::sync::OnceCell<reqwest::Client>>,
}

#[derive(Default)]
struct Cache {
    last: Mutex<LastExchange>,
    /// Held during an exchange, so that concurrent requests share one.
    exchanging: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct LastExchange {
    access_token: Option<IssuedToken>,
    /// When the last exchange failed, if it did, and why.
    failure: Option<(Instant, String)>,
}

#[derive(Clone)]
struct IssuedToken {
    value: AccessToken,
    renew_at: Instant,
    expires_at: Instant,
}

impl std::fmt::Debug for WorkloadIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkloadIdentity")
            .field("provider_id", &self.provider_id.as_str())
            .finish_non_exhaustive()
    }
}

impl WorkloadIdentity {
    /// Gets the identity token from a function, called for each exchange.
    ///
    /// # Arguments
    ///
    /// * `provider_id` - The ID of the identity provider, from Gradium Studio
    /// * `identity_token` - Returns an identity token of the platform that is still valid.
    ///   Its audience must be the one of the provider. It must not block its thread, and
    ///   its time counts in the [exchange timeout](Self::with_exchange_timeout)
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{IdentityToken, WorkloadIdentity};
    ///
    /// # async fn ask_my_platform() -> anyhow::Result<IdentityToken> { todo!() }
    /// let identity = WorkloadIdentity::from_fn("provider-id", || async {
    ///     ask_my_platform().await
    /// });
    /// ```
    pub fn from_fn<F, Fut>(provider_id: impl Into<ProviderId>, identity_token: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<IdentityToken>> + Send + 'static,
    {
        Self::with_source(provider_id.into(), move |_| Box::pin(identity_token()))
    }

    fn with_source(
        provider_id: ProviderId,
        identity_token: impl Fn(&Audience) -> Answer + Send + Sync + 'static,
    ) -> Self {
        Self {
            provider_id,
            identity_token: Arc::new(identity_token),
            audience: DEFAULT_AUDIENCE.into(),
            exchange_timeout: DEFAULT_EXCHANGE_TIMEOUT,
            renewal_margin: DEFAULT_RENEWAL_MARGIN,
            retry_delay: DEFAULT_RETRY_DELAY,
            caches: Arc::default(),
            http: Arc::default(),
        }
    }

    /// Reads the identity token from a file, again for each exchange.
    ///
    /// # Arguments
    ///
    /// * `provider_id` - The ID of the identity provider, from Gradium Studio
    /// * `path` - A file that the platform keeps up to date, such as a projected service
    ///   account token of Kubernetes
    pub fn from_file(provider_id: impl Into<ProviderId>, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self::from_fn(provider_id, move || {
            let path = path.clone();
            async move {
                let token = tokio::fs::read_to_string(&path)
                    .await
                    .with_context(|| format!("cannot read {}", path.display()))?;
                Ok(token.trim().into())
            }
        })
    }

    /// Asks GitHub Actions who the job is, for each exchange.
    ///
    /// The job needs the `id-token: write` permission. If the provider was set up with an
    /// audience of its own, give it with [`with_audience`](Self::with_audience).
    ///
    /// # Arguments
    ///
    /// * `provider_id` - The ID of the identity provider, from Gradium Studio
    pub fn from_github_actions(provider_id: impl Into<ProviderId>) -> Self {
        Self::with_source(provider_id.into(), |audience| {
            Box::pin(github_identity_token(audience.clone()))
        })
    }

    /// The workload identity that the environment describes, or `None` if
    /// `GRADIUM_PROVIDER_UID` is not set.
    ///
    /// `GRADIUM_PROVIDER_UID` is the ID of the identity provider. The identity token comes
    /// from the file that `GRADIUM_IDENTITY_TOKEN_FILE` names or, without one, from GitHub in
    /// a GitHub Actions job.
    ///
    /// # Errors
    ///
    /// Fails if the provider is set, but there is no identity token.
    pub fn from_env() -> crate::Result<Option<Self>> {
        let Some(provider_id) = env("GRADIUM_PROVIDER_UID") else {
            return Ok(None);
        };
        if let Some(path) = env("GRADIUM_IDENTITY_TOKEN_FILE") {
            return Ok(Some(Self::from_file(provider_id, path)));
        }
        github_token_request().context(
            "GRADIUM_PROVIDER_UID is set but there is no identity token: set \
             GRADIUM_IDENTITY_TOKEN_FILE, or run in a GitHub Actions job",
        )?;
        Ok(Some(Self::from_github_actions(provider_id)))
    }

    /// Sets the audience to ask GitHub Actions for: the one of the provider. It is
    /// [`DEFAULT_AUDIENCE`] by default.
    ///
    /// It changes nothing for a file or a function, whose identity tokens already have an
    /// audience.
    pub fn with_audience(mut self, audience: impl Into<Audience>) -> Self {
        self.audience = audience.into();
        self.without_shared_tokens()
    }

    /// Sets how long to wait for an exchange, which gets an identity token then an access
    /// token. It is [`DEFAULT_EXCHANGE_TIMEOUT`] by default.
    pub fn with_exchange_timeout(mut self, exchange_timeout: Duration) -> Self {
        self.exchange_timeout = exchange_timeout;
        self.without_shared_tokens()
    }

    /// Sets how long before it expires an access token is renewed. It is
    /// [`DEFAULT_RENEWAL_MARGIN`] by default, and never more than half the lifetime of the
    /// token.
    pub fn with_renewal_margin(mut self, renewal_margin: Duration) -> Self {
        self.renewal_margin = renewal_margin;
        self.without_shared_tokens()
    }

    /// Sets how long to wait after a failed renewal before trying again, while the access
    /// token is still valid. It is [`DEFAULT_RETRY_DELAY`] by default.
    pub fn with_retry_delay(mut self, retry_delay: Duration) -> Self {
        self.retry_delay = retry_delay;
        self.without_shared_tokens()
    }

    /// Stops sharing access tokens with the clones that have other settings.
    fn without_shared_tokens(mut self) -> Self {
        self.caches = Arc::default();
        self
    }

    /// An access token that is still valid, from the exchange endpoint at `url`.
    ///
    /// Waits for an exchange only if there is none: a renewal runs in the background.
    pub(crate) async fn access_token(&self, url: &str) -> Result<AccessToken> {
        let cache = lock(&self.caches).entry(url.to_string()).or_default().clone();
        let asked_at = Instant::now();
        if let Some(token) = cache.valid_token() {
            if token.renew_at <= asked_at
                && let Ok(guard) = cache.exchanging.clone().try_lock_owned()
            {
                // Read again: a renewal may have just finished.
                if cache.valid_token().is_none_or(|token| token.renew_at <= Instant::now()) {
                    self.start_exchange(url, cache, guard);
                }
            }
            return Ok(token.value);
        }

        let guard = cache.exchanging.clone().lock_owned().await;
        // Another request may have finished an exchange in the meantime.
        if let Some(token) = cache.valid_token() {
            return Ok(token.value);
        }
        let failure = lock(&cache.last).failure.clone();
        if let Some((_, reason)) = failure.filter(|(failed_at, _)| *failed_at >= asked_at) {
            anyhow::bail!("{reason}");
        }
        self.start_exchange(url, cache, guard)
            .await
            .context("the token exchange was interrupted")?
    }

    /// Runs an exchange in a task of its own, which goes on if the request that needs it is
    /// cancelled.
    fn start_exchange(
        &self,
        url: &str,
        cache: Arc<Cache>,
        guard: tokio::sync::OwnedMutexGuard<()>,
    ) -> tokio::task::JoinHandle<Result<AccessToken>> {
        let identity = self.clone();
        let url = url.to_string();
        tokio::spawn(async move {
            let _guard = guard;
            let result = tokio::time::timeout(identity.exchange_timeout, identity.exchange(&url))
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the token exchange timed out")));
            let mut last = lock(&cache.last);
            match result {
                Ok(token) => {
                    let value = token.value.clone();
                    *last = LastExchange { access_token: Some(token), failure: None };
                    Ok(value)
                }
                Err(error) => {
                    let now = Instant::now();
                    last.failure = Some((now, format!("{error:#}")));
                    if let Some(token) =
                        last.access_token.as_mut().filter(|token| now < token.expires_at)
                    {
                        tracing::warn!("Cannot renew the Gradium access token: {error:#}");
                        token.renew_at =
                            now.checked_add(identity.retry_delay).unwrap_or(token.expires_at);
                    }
                    Err(error)
                }
            }
        })
    }

    async fn exchange(&self, url: &str) -> Result<IssuedToken> {
        let identity_token =
            (self.identity_token)(&self.audience).await.context("cannot get the identity token")?;
        anyhow::ensure!(!identity_token.as_str().is_empty(), "the identity token is empty");
        // A redirect could send the identity token to another host.
        let http = self
            .http
            .get_or_try_init(|| async {
                reqwest::Client::builder()
                    .user_agent(crate::client::USER_AGENT)
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
            })
            .await?;
        // The lifetime counts from before the request, so as not to overestimate it.
        let requested_at = Instant::now();
        let issued = exchange_token(http, url, &self.provider_id, &identity_token).await?;
        let lifetime = Duration::from_secs(issued.expires_in.into());
        Ok(IssuedToken {
            value: issued.access_token,
            renew_at: requested_at + lifetime - self.renewal_margin.min(lifetime / 2),
            expires_at: requested_at + lifetime,
        })
    }
}

impl Cache {
    fn valid_token(&self) -> Option<IssuedToken> {
        let last = lock(&self.last);
        last.access_token.clone().filter(|token| Instant::now() < token.expires_at)
    }
}

/// Where a GitHub Actions job asks for its identity token, and the token to ask with.
fn github_token_request() -> Result<(url::Url, String)> {
    let request = env("ACTIONS_ID_TOKEN_REQUEST_URL").zip(env("ACTIONS_ID_TOKEN_REQUEST_TOKEN"));
    let (url, token) =
        request.context("not in a GitHub Actions job with the `id-token: write` permission")?;
    Ok((url.parse().context("ACTIONS_ID_TOKEN_REQUEST_URL is not a valid URL")?, token))
}

async fn github_identity_token(audience: Audience) -> Result<IdentityToken> {
    #[derive(serde::Deserialize)]
    struct Answer {
        value: IdentityToken,
    }

    let (mut url, token) = github_token_request()?;
    url.query_pairs_mut().append_pair("audience", audience.as_str());
    let response = reqwest::Client::new().get(url).bearer_auth(token).send().await?;
    let answer: Answer = response.error_for_status()?.json().await?;
    Ok(answer.value)
}

/// Nothing panics while holding these locks, so their content is always complete.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
