//! How the connections driven message by message tell the end from a failure.

use futures_util::{SinkExt, StreamExt};
use gradium::{ApiKey, Client, Location, api::TtsSetup};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{
    Message,
    protocol::{CloseFrame, frame::coding::CloseCode},
};

/// Answers a setup, then closes the connection with `code`.
async fn client(code: Option<CloseCode>) -> anyhow::Result<Client> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::from_location(ApiKey::from("key"), Location::Default)
        .with_base_url(format!("http://{}/api", listener.local_addr()?))?;
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        let mut socket = tokio_tungstenite::accept_async(socket).await?;
        socket.next().await.unwrap()?;
        let ready = json!({
            "type": "ready", "model_name": "default", "sample_rate": 24000, "frame_size": 480,
            "request_id": "id"
        });
        socket.send(Message::Text(ready.to_string().into())).await?;
        socket.close(code.map(|code| CloseFrame { code, reason: "".into() })).await?;
        while let Some(Ok(_)) = socket.next().await {}
        anyhow::Ok(())
    });
    Ok(client)
}

#[tokio::test]
async fn only_a_normal_close_is_the_end_of_the_output() -> anyhow::Result<()> {
    for (code, failure) in [
        (None, None),
        (Some(CloseCode::Normal), None),
        (Some(CloseCode::Away), Some("1001")),
        (Some(CloseCode::Error), Some("1011")),
    ] {
        let setup = || TtsSetup::builder().voice_id("voice");

        let mut realtime = client(code).await?.tts_realtime(setup().build()).await?;
        let single = realtime.next_message().await;

        let mut multiplex = client(code).await?.tts_multiplex().await?;
        multiplex.send_setup(setup().client_req_id("a").close_ws_on_eos(false).build()).await?;
        assert!(multiplex.next_message().await?.is_some(), "the answer to the setup");
        let several = multiplex.next_message().await;

        for result in [single, several] {
            match (failure, result) {
                (None, result) => assert!(result?.is_none()),
                (Some(code), Ok(message)) => panic!("{code}: {message:?}"),
                (Some(code), Err(error)) => {
                    assert!(error.to_string().contains(&format!("with code {code}")), "{error}");
                }
            }
        }
    }
    Ok(())
}
