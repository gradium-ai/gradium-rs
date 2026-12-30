//! The streams that send their input in the background.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt, stream};
use gradium::{
    ApiKey, Client, Location,
    api::{AudioInput, Seconds, SttSetup, TextInput, TtsSetup},
};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::CloseFrame, protocol::frame::coding::CloseCode},
};

type Socket = WebSocketStream<TcpStream>;

/// Runs `serve` on the first connection, once its setup is answered.
async fn server<F, T>(
    serve: impl FnOnce(Socket) -> F + Send + 'static,
) -> anyhow::Result<(Client, tokio::task::JoinHandle<anyhow::Result<T>>)>
where
    F: Future<Output = anyhow::Result<T>> + Send,
    T: Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::from_location(ApiKey::from("key"), Location::Default)
        .with_base_url(format!("http://{}/api", listener.local_addr()?))?;
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        let mut socket = tokio_tungstenite::accept_async(socket).await?;
        assert_eq!(receive(&mut socket).await?["type"], "setup");
        let ready = json!({
            "type": "ready", "model_name": "default", "sample_rate": 24000, "frame_size": 480,
            "delay_in_frames": 0, "request_id": "id", "text_stream_names": ["source"]
        });
        send(&mut socket, ready).await?;
        tokio::time::timeout(Duration::from_secs(5), serve(socket)).await?
    });
    Ok((client, task))
}

async fn receive(socket: &mut Socket) -> anyhow::Result<Value> {
    Ok(serde_json::from_str(&socket.next().await.unwrap()?.into_text()?)?)
}

async fn send(socket: &mut Socket, message: Value) -> anyhow::Result<()> {
    Ok(socket.send(Message::Text(message.to_string().into())).await?)
}

async fn close(socket: &mut Socket, code: CloseCode) -> anyhow::Result<()> {
    Ok(socket.close(Some(CloseFrame { code, reason: "".into() })).await?)
}

fn audio() -> Value {
    json!({"type": "audio", "audio": "AQI=", "start_s": 0.0, "stop_s": 0.1})
}

fn setup() -> TtsSetup {
    TtsSetup::builder().voice_id("voice").build()
}

#[tokio::test]
async fn output_arrives_while_the_input_is_still_open() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        let mut texts = Vec::new();
        loop {
            let message = receive(&mut socket).await?;
            if message["type"] == "end_of_stream" {
                send(&mut socket, json!({"type": "end_of_stream"})).await?;
                return Ok(texts);
            }
            texts.push(message["text"].as_str().unwrap().to_string());
            send(&mut socket, audio()).await?;
        }
    })
    .await?;
    let (pieces, input) = tokio::sync::mpsc::channel::<&str>(1);
    let input = stream::unfold(input, |mut input| async { Some((Ok(input.recv().await?), input)) });
    let mut output = client.tts_stream(setup(), TextInput::from_stream(input)).await?;

    // Each piece is only sent once the audio of the previous one is there.
    for piece in ["Hello,", "world!"] {
        pieces.send(piece).await?;
        assert_eq!(output.next_audio().await?.unwrap().audio, [1, 2]);
    }
    drop(pieces);

    assert_eq!(output.next_audio().await?, None);
    assert_eq!(output.next_audio().await?, None);
    assert_eq!(server.await??, ["Hello,", "world!"]);
    Ok(())
}

#[tokio::test]
async fn a_failing_input_ends_the_request_with_its_error() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        assert_eq!(receive(&mut socket).await?["text"], "Hello,");
        // The client goes away, without `end_of_stream`.
        Ok(matches!(socket.next().await, None | Some(Err(_) | Ok(Message::Close(_)))))
    })
    .await?;
    let input = stream::iter([Ok("Hello,"), Err(anyhow::anyhow!("no more words"))]);

    // The failure may come before the answer to the setup.
    let error = match client.tts_stream(setup(), TextInput::from_stream(input)).await {
        Ok(mut output) => {
            let error = output.next_audio().await.unwrap_err();
            assert_eq!(output.next_audio().await?, None);
            error
        }
        Err(error) => error,
    };

    assert_eq!(format!("{error:#}"), "cannot read the input: no more words");
    assert!(server.await??);
    Ok(())
}

#[tokio::test]
async fn a_server_error_is_reported_even_if_it_stops_the_input() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        receive(&mut socket).await?;
        send(&mut socket, json!({"type": "error", "code": 1008, "message": "refused"})).await?;
        close(&mut socket, CloseCode::Policy).await?;
        // Closing the socket with unread audio would reset the connection.
        while let Some(Ok(_)) = socket.next().await {}
        Ok(())
    })
    .await?;
    let endless = stream::repeat_with(|| Ok(vec![0u8; 1920]));

    let result = async {
        let mut output = client
            .stt_stream(SttSetup::builder().build(), AudioInput::from_stream(endless))
            .await?;
        while output.next_message().await?.is_some() {}
        anyhow::Ok(())
    };
    let error = tokio::time::timeout(Duration::from_secs(5), result).await?.unwrap_err();

    assert_eq!(error.to_string(), "error from server 1008: refused");
    server.await??;
    Ok(())
}

#[tokio::test]
async fn a_connection_closed_before_the_end_is_an_error() -> anyhow::Result<()> {
    // With the whole input received or not, and the code of the close.
    for (whole_input, code, complete) in [
        (true, CloseCode::Normal, true),
        (true, CloseCode::Error, false),
        (false, CloseCode::Normal, false),
    ] {
        let (client, server) = server(move |mut socket| async move {
            receive(&mut socket).await?;
            if whole_input {
                assert_eq!(receive(&mut socket).await?["type"], "end_of_stream");
            }
            send(&mut socket, audio()).await?;
            close(&mut socket, code).await
        })
        .await?;
        let text = if whole_input {
            TextInput::from("Hello")
        } else {
            TextInput::from_stream(stream::iter([Ok("Hello")]).chain(stream::pending()))
        };

        let result = client.tts(setup(), text).await;

        match result {
            Ok(result) => assert!(complete && result.raw_data() == [1, 2]),
            Err(error) => {
                assert!(!complete);
                assert!(error.to_string().contains("closed by server before the end"), "{error}");
            }
        }
        server.await??;
    }
    Ok(())
}

#[tokio::test]
async fn dropping_a_stream_abandons_the_request() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        while let Some(Ok(_)) = socket.next().await {}
        Ok(())
    })
    .await?;
    let input = TextInput::from_stream(stream::pending::<anyhow::Result<String>>());
    drop(client.tts_stream(setup(), input).await?);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn each_end_goes_to_the_last_piece_of_its_stream() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        while receive(&mut socket).await?["type"] != "end_of_stream" {}
        for message in [
            json!({"type": "text", "text": "Hello", "start_s": 0.0, "stream_id": 0}),
            json!({"type": "text", "text": "Hi", "start_s": 0.5, "stream_id": 1}),
            json!({"type": "end_text", "stop_s": 1.0, "stream_id": 0}),
            json!({"type": "text", "text": "there", "start_s": 1.5, "stream_id": 0}),
            json!({"type": "end_of_stream"}),
        ] {
            send(&mut socket, message).await?;
        }
        Ok(())
    })
    .await?;

    let result = client.stt(SttSetup::builder().build(), vec![0; 4000]).await?;

    assert_eq!(result.text(), "Hello Hi there");
    let ends: Vec<_> = result.text_with_timestamps().iter().map(|piece| piece.stop_s).collect();
    assert_eq!(ends, [Some(Seconds(1.0)), None, None]);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn an_end_that_comes_before_the_whole_input_is_an_error() -> anyhow::Result<()> {
    let (client, server) = server(|mut socket| async move {
        assert_eq!(receive(&mut socket).await?["text"], "Hello");
        send(&mut socket, audio()).await?;
        send(&mut socket, json!({"type": "end_of_stream"})).await?;
        while let Some(Ok(_)) = socket.next().await {}
        Ok(())
    })
    .await?;
    let input = stream::iter([Ok("Hello")]).chain(stream::pending());

    let error = client.tts(setup(), TextInput::from_stream(input)).await.err();

    let error = error.expect("the output is cut short").to_string();
    assert!(error.contains("before it got the whole input"), "{error}");
    server.await??;
    Ok(())
}

#[tokio::test]
async fn streams_give_the_model_and_the_text_streams_of_the_server() -> anyhow::Result<()> {
    let (client, _server) = server(|_| async { Ok(()) }).await?;
    let output = client.tts_stream(setup(), "Hello").await?;
    assert_eq!(output.model_name(), "default");

    let (client, _server) = server(|_| async { Ok(()) }).await?;
    let output = client.stt_stream(SttSetup::builder().build(), vec![0; 2]).await?;
    assert_eq!(output.model_name(), "default");
    assert_eq!(output.text_stream_names(), ["source"]);
    Ok(())
}
