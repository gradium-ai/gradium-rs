//! Transcribes a WAV recording.

use anyhow::Result;
use clap::Parser;
use gradium::{
    ApiKey, Client,
    api::{AudioFormat, SttSetup},
    client::BaseUrl,
};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    in_file: String,

    #[arg(long)]
    api_key: Option<ApiKey>,

    #[arg(long)]
    base_url: Option<BaseUrl>,

    #[arg(long)]
    streaming: bool,

    /// Language spoken in the audio, e.g. `en` or `fr`.
    #[arg(long, default_value = "en")]
    language: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(args.base_url, args.api_key.map(Into::into))?;
    let setup = SttSetup::builder()
        .input_format(AudioFormat::Wav)
        .json_config(&serde_json::json!({ "language": args.language }))
        .build();

    let raw_data = tokio::fs::read(&args.in_file).await?;
    if args.streaming {
        // The recording is sent in the background while the transcript arrives.
        let mut stream = client.stt_stream(setup, raw_data).await?;
        println!("request-id: {}", stream.request_id());
        while let Some(piece) = stream.next_text().await? {
            println!("{piece:?}");
        }
    } else {
        // Non-streaming case, a single call to `client.stt` can be used to
        // generate the transcription.
        let stt_result = client.stt(setup, raw_data).await?;
        println!("request-id: {}", stt_result.request_id());
        for row in stt_result.text_with_timestamps() {
            println!("{row:?}");
        }
    }
    Ok(())
}
