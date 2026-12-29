//! Sends a recording at the speed it was spoken, like a microphone would, while the
//! transcript comes back.

use anyhow::Result;
use clap::Parser;
use gradium::{
    Client,
    api::{SttResponse, SttSetup},
};
use std::time::Duration;

const SAMPLE_RATE: usize = 24_000;
/// 80 ms of 16-bit samples.
const CHUNK_SIZE: usize = SAMPLE_RATE * 2 * 80 / 1000;

#[derive(Parser, Debug)]
struct Args {
    /// Raw audio: mono, signed 16-bit little-endian samples at 24 kHz.
    #[arg(long)]
    in_file: String,

    /// Language spoken in the audio, e.g. `en` or `fr`.
    #[arg(long, default_value = "en")]
    language: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let recording = tokio::fs::read(&args.in_file).await?;

    let client = Client::from_env(None, None)?;
    // The input format is PCM by default.
    let setup =
        SttSetup::builder().json_config(&serde_json::json!({ "language": args.language })).build();
    let (mut sender, mut receiver) = client.stt_realtime(setup).await?.split();

    let send = async {
        let mut clock = tokio::time::interval(Duration::from_millis(80));
        for chunk in recording.chunks(CHUNK_SIZE) {
            clock.tick().await;
            sender.send_audio(chunk).await?;
        }
        sender.send_eos().await
    };
    let receive = async {
        while let Some(message) = receiver.next_message().await? {
            match message {
                SttResponse::Text(text) => println!("[{:.2} s] {}", text.start_s, text.text),
                SttResponse::EndText(end) => println!("[{:.2} s] end of the segment", end.stop_s),
                _ => {}
            }
        }
        Ok(())
    };
    tokio::try_join!(send, receive)?;
    Ok(())
}
