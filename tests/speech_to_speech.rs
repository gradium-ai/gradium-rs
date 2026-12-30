use futures_util::{SinkExt, StreamExt};
use gradium::{
    ApiKey, Client, Location,
    api::{S2sResponse, S2sSetup, Seconds},
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Server = tokio::task::JoinHandle<anyhow::Result<Vec<Value>>>;

/// Reads messages up to the last `end_of_stream` of `requests` requests, answers with an
/// output for each, then returns what it received.
async fn serve(requests: usize) -> anyhow::Result<(Client, Server)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::from_location(ApiKey::from("key"), Location::Default)
        .with_base_url(format!("http://{}/api", listener.local_addr()?))?;
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        let mut path = String::new();
        #[allow(clippy::result_large_err, reason = "The type tungstenite asks for")]
        let read = |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                    response| {
            path = request.uri().path().to_string();
            Ok(response)
        };
        let mut socket = tokio_tungstenite::accept_hdr_async(socket, read).await?;
        assert_eq!(path, "/api/speech/s2s");
        let mut received = Vec::new();
        let mut ended = 0;
        while ended < requests {
            let message: Value = serde_json::from_str(&socket.next().await.unwrap()?.into_text()?)?;
            let id = message.get("client_req_id").cloned();
            let mut answers = match message["type"].as_str() {
                Some("setup") => vec![json!({
                    "type": "ready", "model_name": "s2s-translate", "model_ext": "resolved",
                    "sample_rate": 48000, "frame_size": 3840, "request_id": "s2s-test",
                    "residency": null
                })],
                Some("end_of_stream") => {
                    ended += 1;
                    vec![
                        json!({"type": "text", "text": "Hello", "start_s": 0.0, "stop_s": 0.5}),
                        json!({"type": "audio", "audio": "AQI=", "start_s": 0.0, "stop_s": 0.1}),
                        json!({"type": "future_message"}),
                        json!({"type": "text", "text": "world", "start_s": 0.5, "stop_s": 1.0}),
                        json!({"type": "audio", "audio": "AwQ=", "start_s": 0.1, "stop_s": 0.2}),
                        json!({"type": "end_of_stream"}),
                    ]
                }
                _ => vec![],
            };
            received.push(message);
            for answer in &mut answers {
                if let Some(id) = &id {
                    answer["client_req_id"] = id.clone();
                }
                socket.send(Message::Text(answer.to_string().into())).await?;
            }
        }
        Ok(received)
    });
    Ok((client, server))
}

fn setup() -> S2sSetup {
    S2sSetup::builder().voice_id("voice").json_config(&json!({"target_language": "en"})).build()
}

#[tokio::test]
async fn one_shot_request_returns_the_audio_and_its_text() -> anyhow::Result<()> {
    let (client, server) = serve(1).await?;

    let result =
        client.s2s(S2sSetup { output_format: "opus".into(), ..setup() }, vec![5, 6]).await?;

    assert_eq!(result.raw_data(), [1, 2, 3, 4]);
    assert_eq!(result.text(), "Hello world");
    assert_eq!(result.text_with_timestamps()[1].stop_s, Some(Seconds(1.0)));
    assert_eq!(result.sample_rate(), 48000);
    assert_eq!(result.request_id().as_str(), "s2s-test");
    let expected = [
        json!({
            "type": "setup", "model_name": "s2s-translate", "stt_model_name": "stt-translate",
            "tts_model_name": "default", "input_format": "pcm", "output_format": "opus",
            "voice_id": "voice", "json_config": r#"{"target_language":"en"}"#
        }),
        json!({"type": "audio", "audio": "BQY="}),
        json!({"type": "end_of_stream"}),
    ];
    assert_eq!(server.await??, expected);
    Ok(())
}

#[tokio::test]
async fn realtime_connection_leaves_both_directions_to_the_caller() -> anyhow::Result<()> {
    let (client, server) = serve(1).await?;

    let mut connection = client.s2s_realtime(setup()).await?;
    assert_eq!(connection.model_ext(), Some(&"resolved".into()));
    connection.send_audio([1, 2]).await?;
    connection.send_audio_base64("AwQ=").await?;
    connection.send_eos().await?;

    let mut audio = Vec::new();
    while let Some(message) = connection.next_message().await? {
        if let S2sResponse::Audio(chunk) = message {
            audio.extend(chunk.raw_audio()?);
        }
    }
    assert_eq!(audio, [1, 2, 3, 4]);
    let received = server.await??;
    assert_eq!((&received[1]["audio"], &received[2]["audio"]), (&json!("AQI="), &json!("AwQ=")));
    Ok(())
}

#[tokio::test]
async fn multiplexed_requests_share_a_connection() -> anyhow::Result<()> {
    let (client, server) = serve(2).await?;
    let (mut sender, mut receiver) = client.s2s_multiplex().await?.split();
    assert!(sender.send_setup(setup()).await.is_err());

    for id in ["a", "b"] {
        let setup =
            S2sSetup { client_req_id: Some(id.into()), close_ws_on_eos: Some(false), ..setup() };
        sender.send_setup(setup).await?;
        sender.send_audio([1, 2], id).await?;
        sender.send_eos(id).await?;
    }

    let mut ended = Vec::new();
    while ended.len() < 2 {
        if let Some(S2sResponse::EndOfStream(end)) = receiver.next_message().await? {
            ended.push(end.client_req_id.unwrap());
        }
    }
    assert_eq!(ended, ["a", "b"]);
    let ids: Vec<_> = server.await??.iter().map(|sent| sent["client_req_id"].clone()).collect();
    assert_eq!(ids, ["a", "a", "a", "b", "b", "b"]);
    Ok(())
}
