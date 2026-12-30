//! Every request to the API says which SDK sends it.

use gradium::{ApiKey, Client, Location, WorkloadIdentity};

mod common;
use common::{credits, serve};

const USER_AGENT: &str = concat!("\r\nuser-agent: gradium-rs/", env!("CARGO_PKG_VERSION"), "\r\n");

#[tokio::test]
async fn http_requests_and_token_exchanges_name_the_sdk() -> anyhow::Result<()> {
    let issued = serde_json::json!({
        "access_token": "issued", "expires_in": 3600, "token_type": "Bearer",
        "issued_token_type": "urn:ietf:params:oauth:token-type:access_token"
    });
    let (base_url, server) = serve(vec![("200 OK", issued.to_string()), credits()]).await?;
    let identity = WorkloadIdentity::from_fn("provider", || async { Ok("jwt".into()) });
    Client::from_location(identity, Location::Default).with_base_url(base_url)?.credits().await?;
    for request in server.await?? {
        assert!(request.contains(USER_AGENT), "{request}");
    }
    Ok(())
}

#[tokio::test]
async fn websockets_name_the_sdk() -> anyhow::Result<()> {
    let (base_url, server) = serve(vec![("403 Forbidden", String::new())]).await?;
    let client =
        Client::from_location(ApiKey::from("key"), Location::Default).with_base_url(base_url)?;
    assert!(client.tts_multiplex().await.is_err());
    let request = &server.await??[0];
    assert!(request.to_lowercase().contains(USER_AGENT), "{request}");
    Ok(())
}

#[tokio::test]
async fn an_additional_header_replaces_the_user_agent() -> anyhow::Result<()> {
    let (base_url, server) = serve(vec![credits()]).await?;
    Client::from_location(ApiKey::from("key"), Location::Default)
        .with_base_url(base_url)?
        .with_additional_header("User-Agent", "my-app/1.0")
        .credits()
        .await?;
    let request = &server.await??[0];
    assert!(request.contains("\r\nuser-agent: my-app/1.0\r\n"), "{request}");
    assert!(!request.contains("gradium-rs/"), "{request}");
    Ok(())
}
