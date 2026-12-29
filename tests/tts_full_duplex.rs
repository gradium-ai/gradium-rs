use futures_util::{SinkExt, StreamExt};
use gradium::{ApiKey, Client, Location, api::TtsSetup};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// Accepts one connection, answers its setup, then returns every message up to
/// `end_of_stream`, setup included.
async fn serve() -> anyhow::Result<(Client, tokio::task::JoinHandle<anyhow::Result<Vec<Value>>>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::from_location(ApiKey::from("test-key"), Location::Default)
        .with_base_url(format!("http://{}/api", listener.local_addr()?))?;
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        let mut websocket = tokio_tungstenite::accept_async(socket).await?;
        let mut received: Vec<Value> = Vec::new();
        while let Some(message) = websocket.next().await {
            received.push(serde_json::from_str(&message?.into_text()?)?);
            let kind = received.last().unwrap()["type"].clone();
            if kind == "setup" {
                let ready = json!({
                    "type": "ready", "model_name": "full-duplex-tts", "model_ext": "resolved",
                    "sample_rate": 48000, "frame_size": 3840, "request_id": "duplex-test",
                    "residency": "pinned; zone=eu", "client_req_id": null
                });
                websocket.send(Message::Text(ready.to_string().into())).await?;
            } else if kind == "end_of_stream" {
                break;
            }
        }
        Ok(received)
    });
    Ok((client, server))
}

fn setup() -> TtsSetup {
    TtsSetup::builder()
        .voice_id("voice-0")
        .model_name("full-duplex-tts")
        .additional_voice_ids(["voice-1"])
        .build()
}

/// The speaker and text of each text message. `Null` when no speaker was sent.
fn lines(received: &[Value]) -> Vec<(Value, Value)> {
    received
        .iter()
        .filter(|message| message["type"] == "text")
        .map(|message| (message["speaker_id"].clone(), message["text"].clone()))
        .collect()
}

fn expected() -> Vec<(Value, Value)> {
    vec![(json!(0), json!("Hi.")), (json!(1), json!("Hello.")), (Value::Null, json!("Bye."))]
}

#[tokio::test]
async fn stream_tags_each_text_with_its_speaker() -> anyhow::Result<()> {
    let (client, server) = serve().await?;
    let mut stream = client.tts_realtime(setup()).await?;
    assert_eq!(stream.residency(), Some(&"pinned; zone=eu".into()));
    assert_eq!(stream.model_ext(), Some(&"resolved".into()));
    assert!(stream.audio_stream_names().is_empty());
    stream.send_speaker_text("Hi.", 0_u32).await?;
    stream.send_speaker_text("Hello.", 1_u32).await?;
    stream.send_text("Bye.").await?;
    stream.send_eos().await?;
    let received = server.await??;
    assert_eq!(received[0]["additional_voice_ids"], json!(["voice-1"]));
    assert_eq!(lines(&received), expected());
    assert!(received[3].get("speaker_id").is_none());
    Ok(())
}

#[tokio::test]
async fn split_stream_tags_each_text_with_its_speaker() -> anyhow::Result<()> {
    let (client, server) = serve().await?;
    let (mut sender, _receiver) = client.tts_realtime(setup()).await?.split();
    sender.send_speaker_text("Hi.", 0_u32).await?;
    sender.send_speaker_text("Hello.", 1_u32).await?;
    sender.send_text("Bye.").await?;
    sender.send_eos().await?;
    assert_eq!(lines(&server.await??), expected());
    Ok(())
}

#[tokio::test]
async fn multiplexed_streams_tag_each_text_with_its_speaker_and_request() -> anyhow::Result<()> {
    let setup =
        TtsSetup { client_req_id: Some("req".into()), close_ws_on_eos: Some(false), ..setup() };

    let (client, server) = serve().await?;
    let mut stream = client.tts_multiplex().await?;
    stream.send_setup(setup.clone()).await?;
    stream.send_speaker_text("Hi.", 0_u32, "req").await?;
    stream.send_speaker_text("Hello.", 1_u32, "req").await?;
    stream.send_text("Bye.", "req").await?;
    stream.send_eos("req").await?;
    let received = server.await??;
    assert_eq!(lines(&received), expected());
    assert!(received.iter().all(|message| message["client_req_id"] == "req"));

    let (client, server) = serve().await?;
    let (mut sender, _receiver) = client.tts_multiplex().await?.split();
    sender.send_setup(setup).await?;
    sender.send_speaker_text("Hi.", 0_u32, "req").await?;
    sender.send_speaker_text("Hello.", 1_u32, "req").await?;
    sender.send_text("Bye.", "req").await?;
    sender.send_eos("req").await?;
    let received = server.await??;
    assert_eq!(lines(&received), expected());
    assert!(received.iter().all(|message| message["client_req_id"] == "req"));
    Ok(())
}
