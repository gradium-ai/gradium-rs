use futures_util::{SinkExt, StreamExt};
use gradium::{Client, ServerError, protocol::tts};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

async fn reject_setup(listener: TcpListener, error: serde_json::Value) -> anyhow::Result<()> {
    let (socket, _) = listener.accept().await?;
    let mut ws = tokio_tungstenite::accept_async(socket).await?;
    ws.next().await.unwrap()?;
    ws.send(Message::Text(error.to_string().into())).await?;
    Ok(())
}

async fn tts_error(error: serde_json::Value) -> anyhow::Result<ServerError> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(reject_setup(listener, error));
    let client = Client::new("test").with_base_url(&format!("http://{address}/api"))?;
    let error = client.tts("Hello", tts::Setup::new("voice")).await.unwrap_err();
    server.await??;
    Ok(error.downcast_ref::<ServerError>().expect("a server error").clone())
}

#[tokio::test]
async fn a_rejected_request_names_its_error_class() -> anyhow::Result<()> {
    let error = tts_error(json!({
        "type": "error", "code": 1011, "message": "unsupported language: sv",
        "error_class": "invalid_request"
    }))
    .await?;
    assert_eq!(
        error,
        ServerError {
            code: Some(1011),
            message: "unsupported language: sv".into(),
            error_class: Some("invalid_request".into()),
        }
    );
    assert_eq!(error.to_string(), "error from server 1011: unsupported language: sv");
    Ok(())
}

#[tokio::test]
async fn a_server_failure_has_no_error_class() -> anyhow::Result<()> {
    let error =
        tts_error(json!({"type": "error", "code": 1011, "message": "internal error"})).await?;
    assert_eq!(error.error_class, None);
    Ok(())
}
