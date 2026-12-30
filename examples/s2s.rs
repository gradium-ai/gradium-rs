//! Translates a speech, and writes the translated audio to a file.

use anyhow::Result;
use clap::Parser;
use gradium::{
    ApiKey, Client,
    api::{AudioFormat, S2sSetup},
    client::BaseUrl,
};
use tokio::io::AsyncWriteExt;

#[derive(Parser, Debug)]
struct Args {
    /// A WAV recording of someone speaking.
    #[arg(long)]
    in_file: String,

    #[arg(long)]
    out_file: String,

    /// Language to translate to, e.g. `en` or `fr`.
    #[arg(long, default_value = "en")]
    target_language: String,

    #[arg(long)]
    api_key: Option<ApiKey>,

    #[arg(long)]
    base_url: Option<BaseUrl>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(args.base_url, args.api_key.map(Into::into))?;
    let setup = S2sSetup::builder()
        .voice_id("Bla6SbVMczYnOhfK")
        .input_format(AudioFormat::Wav)
        .output_format(AudioFormat::Wav)
        .json_config(&serde_json::json!({ "target_language": args.target_language }))
        .build();

    let raw_data = tokio::fs::read(&args.in_file).await?;
    let mut stream = client.s2s_stream(setup, raw_data).await?;
    println!("request-id: {}", stream.request_id());
    let mut out_file = tokio::fs::File::create(&args.out_file).await?;
    while let Some(chunk) = stream.next_audio().await? {
        out_file.write_all(&chunk.audio).await?;
    }
    out_file.flush().await?;
    for row in stream.text_with_timestamps() {
        println!("{row:?}");
    }
    Ok(())
}
