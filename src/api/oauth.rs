//! `/oauth`: the exchange of an identity token for an access token.
//!
//! It is internal: see [`WorkloadIdentity`](crate::WorkloadIdentity).

use crate::auth::{IdentityToken, ProviderId};
use anyhow::{Context, Result};
use reqwest::header;

const TOKEN_EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const JWT: &str = "urn:ietf:params:oauth:token-type:jwt";

secret! {
    /// What an identity token is exchanged for.
    AccessToken;
}

#[derive(Debug, bon::Builder, serde::Deserialize)]
pub(crate) struct TokenExchangeResponse {
    #[builder(into)]
    pub access_token: AccessToken,
    /// The lifetime of the token, in seconds.
    pub expires_in: u32,
}

/// `POST /oauth/token`, at `url`.
///
/// It takes no credentials, as it is what gives them. `http` must not follow redirects: one
/// could send the identity token to another host.
pub(crate) async fn exchange_token(
    http: &reqwest::Client,
    url: &str,
    provider_id: &ProviderId,
    identity_token: &IdentityToken,
) -> Result<TokenExchangeResponse> {
    #[derive(serde::Deserialize)]
    struct Refusal {
        error: String,
        #[serde(default)]
        error_description: String,
    }

    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", TOKEN_EXCHANGE)
        .append_pair("subject_token_type", JWT)
        .append_pair("provider_uid", provider_id.as_str())
        .append_pair("subject_token", identity_token.as_str())
        .finish();
    let response = http
        .post(url)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .context("cannot exchange the identity token")?;
    let status = response.status();
    if !status.is_success() {
        let reason = match response.json::<Refusal>().await {
            Ok(body) if !body.error_description.is_empty() => {
                format!(": {} ({})", body.error_description, body.error)
            }
            Ok(body) => format!(": {}", body.error),
            Err(_) => String::new(),
        };
        anyhow::bail!("the token exchange failed with {status}{reason}");
    }
    response.json().await.context("cannot read the answer of the token exchange")
}
