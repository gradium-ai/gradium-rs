use futures_util::{SinkExt, StreamExt};
use gradium::{
    ApiKey, Client, Credentials, Location, WorkloadIdentity,
    api::{TempToken, TtsSetup},
};
use serde_json::json;
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{ErrorResponse, Request, Response},
};

mod common;

use common::{Server, credits, serve};

/// A workload whose platform vouches for it with `identity`.
fn identity() -> WorkloadIdentity {
    WorkloadIdentity::from_fn("provider", || async { Ok("identity".into()) })
}

/// The answer to the exchange of an identity token.
fn issued() -> (&'static str, String) {
    ("200 OK", json!({"access_token": "issued", "expires_in": 3600}).to_string())
}

/// Accepts one TTS session, and returns its `authorization` and `x-api-key` headers, and the
/// query of its URL.
async fn serve_tts() -> anyhow::Result<(String, Server<[Option<String>; 3]>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base_url = format!("http://{}/api", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        // A workload identity asks for its access token first.
        let mut start = [0; 4];
        socket.peek(&mut start).await?;
        if &start == b"POST" {
            common::answer(&mut socket, issued()).await?;
            (socket, _) = listener.accept().await?;
        }
        let mut credentials = [None, None, None];
        #[allow(clippy::result_large_err, reason = "The type tungstenite asks for")]
        let read = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            let header = |name| Some(request.headers().get(name)?.to_str().unwrap().to_string());
            let query = request.uri().query().map(str::to_string);
            credentials = [header("authorization"), header("x-api-key"), query];
            Ok(response)
        };
        let mut websocket = tokio_tungstenite::accept_hdr_async(socket, read).await?;
        websocket.next().await.unwrap()?;
        let ready = json!({
            "type": "ready", "model_name": "default", "sample_rate": 48000, "frame_size": 3840,
            "request_id": "auth-test"
        });
        websocket.send(Message::Text(ready.to_string().into())).await?;
        Ok(credentials)
    });
    Ok((base_url, server))
}

#[tokio::test]
async fn websockets_carry_the_credentials_of_the_client() -> anyhow::Result<()> {
    for (client, expected) in [
        (
            Client::from_location(ApiKey::from("key"), Location::Default)
                .with_workload_identity(identity()),
            [Some("Bearer issued".to_string()), None, None],
        ),
        (
            Client::from_location(ApiKey::from("key"), Location::Default),
            [None, Some("key".to_string()), None],
        ),
        (
            Client::from_location(identity(), Location::Default).with_api_key("key"),
            [None, Some("key".to_string()), None],
        ),
        // It replaces the key, and its characters are escaped.
        (
            Client::from_location(ApiKey::from("key"), Location::Default).with_temp_token("a+b&c"),
            [None, None, Some("token=a%2Bb%26c".to_string())],
        ),
    ] {
        let (base_url, server) = serve_tts().await?;
        client
            .with_base_url(&base_url)?
            .tts_realtime(TtsSetup::builder().voice_id("voice").build())
            .await?;
        assert_eq!(server.await??, expected);
    }
    Ok(())
}

#[test]
fn every_kind_of_string_makes_a_secret() {
    let expected = ApiKey::from("secret");
    assert_eq!(expected.as_str(), "secret");
    assert_eq!(ApiKey::from("secret".to_string()), expected);
    assert_eq!(ApiKey::from(&"secret".to_string()), expected);
}

#[test]
fn debug_hides_the_secrets() {
    let identity = WorkloadIdentity::from_fn("provider", || async { Ok("secret".into()) });
    for (credentials, expected) in [
        (Credentials::from(ApiKey::from("secret")), "ApiKey(ApiKey(***))"),
        (TempToken::from("secret").into(), "TempToken(TempToken(***))"),
        (identity.into(), "WorkloadIdentity(WorkloadIdentity { provider_id: \"provider\", .. })"),
    ] {
        assert_eq!(format!("{credentials:?}"), expected);
    }
}

#[tokio::test]
async fn workload_identity_replaces_the_api_key() -> anyhow::Result<()> {
    let (base_url, server) = serve(vec![issued(), credits()]).await?;
    let client = Client::from_location(ApiKey::from("key"), Location::Default)
        .with_workload_identity(identity())
        .with_base_url(&base_url)?;
    client.credits().await?;
    let request = &server.await??[1];
    assert!(request.contains("authorization: Bearer issued\r\n"), "{request}");
    assert!(!request.contains("x-api-key"), "{request}");
    Ok(())
}

#[tokio::test]
async fn generate_temp_token_returns_a_secret() -> anyhow::Result<()> {
    let answer = json!({"token": "temporary", "expires_at": "2026-05-23T12:00:00Z"});
    let (base_url, server) = serve(vec![("200 OK", answer.to_string())]).await?;
    let client =
        Client::from_location(ApiKey::from("key"), Location::Default).with_base_url(&base_url)?;
    let temporary = client.generate_temp_token().await?;
    assert_eq!(temporary.token.as_str(), "temporary");
    assert_eq!(temporary.expires_at, "2026-05-23T12:00:00Z");
    assert!(!format!("{temporary:?}").contains("\"temporary\""));
    let request = &server.await??[0];
    assert!(request.starts_with("GET /api/api-keys/token HTTP/1.1\r\n"), "{request}");
    Ok(())
}

#[tokio::test]
async fn a_temporary_token_sends_no_http_request() {
    let client = Client::from_location(TempToken::from("temporary"), Location::Default)
        .with_base_url("http://127.0.0.1:1/api")
        .unwrap();
    let error = client.credits().await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "a temporary token only opens a WebSocket: use other credentials"
    );
}
