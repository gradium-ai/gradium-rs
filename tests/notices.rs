//! The notices of the `ready` message.

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use gradium::{
    ApiKey, Client, Location,
    api::{NoticeCode, S2sResponse, SttResponse, SttSetup, TtsResponse, TtsSetup},
};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

fn ready(notices: Option<Value>) -> Value {
    let mut ready = json!({
        "type": "ready", "model_name": "default", "sample_rate": 24000, "frame_size": 480,
        "delay_in_frames": 0, "request_id": "id"
    });
    if let Some(notices) = notices {
        ready["notices"] = notices;
    }
    ready
}

fn low_credits() -> Value {
    json!([{"code": "low_credits", "message": "Top up to avoid interruptions."}])
}

#[test]
fn every_ready_message_has_notices() {
    let future = json!([{"code": "from_the_future", "message": "Hi.", "url": "ignored"}]);
    for (notices, expected) in [
        (None, None),
        (Some(Value::Null), None),
        (Some(json!([])), None),
        (Some(low_credits()), Some(NoticeCode::LowCredits)),
        (Some(future), Some(NoticeCode::Other("from_the_future".to_string()))),
    ] {
        let message = ready(notices);
        let TtsResponse::Ready(tts) = serde_json::from_value(message.clone()).unwrap() else {
            panic!("not ready");
        };
        let SttResponse::Ready(stt) = serde_json::from_value(message.clone()).unwrap() else {
            panic!("not ready");
        };
        let S2sResponse::Ready(s2s) = serde_json::from_value(message).unwrap() else {
            panic!("not ready");
        };
        for notices in [tts.notices, stt.notices, s2s.notices] {
            let codes: Vec<_> = notices.into_iter().map(|notice| notice.code).collect();
            assert_eq!(codes, Vec::from_iter(expected.clone()));
        }
    }
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    /// The lines about notices since the last call.
    fn take(&self) -> Vec<String> {
        let logs = String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap();
        logs.lines().filter(|line| line.contains("server notice")).map(str::to_string).collect()
    }
}

#[tokio::test]
async fn notices_are_logged_once_on_every_kind_of_connection() -> anyhow::Result<()> {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::from_location(ApiKey::from("key"), Location::Default)
        .with_base_url(format!("http://{}/api", listener.local_addr()?))?;
    // Answers the setup of each connection, one after the other.
    let server = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await?;
            let mut socket = tokio_tungstenite::accept_async(socket).await?;
            socket.next().await.unwrap()?;
            socket.send(Message::Text(ready(Some(low_credits())).to_string().into())).await?;
            socket.send(Message::Text(json!({"type": "end_of_stream"}).to_string().into())).await?;
            while let Some(Ok(_)) = socket.next().await {}
        }
        #[allow(unreachable_code)]
        anyhow::Ok(())
    });
    let setup = || TtsSetup::builder().voice_id("voice");
    let expected =
        [" INFO gradium::api::speech::websocket: server notice: Top up to avoid interruptions. \
         code=\"low_credits\""];

    let mut stream = client.tts_stream(setup().build(), "Hello").await?;
    assert_eq!(stream.notices()[0].code, NoticeCode::LowCredits);
    while stream.next_message().await?.is_some() {}
    assert_eq!(logs.take(), expected);

    let realtime = client.stt_realtime(SttSetup::builder().build()).await?;
    assert_eq!(realtime.notices()[0].message, "Top up to avoid interruptions.");
    drop(realtime);
    assert_eq!(logs.take(), expected);

    let mut multiplex = client.tts_multiplex().await?;
    multiplex.send_setup(setup().client_req_id("a").close_ws_on_eos(false).build()).await?;
    let message = multiplex.next_message().await?;
    assert!(matches!(message, Some(TtsResponse::Ready(ready)) if ready.notices.len() == 1));
    assert_eq!(logs.take(), expected);

    server.abort();
    Ok(())
}
