//! Speaks a text, and writes the audio to a file.

use anyhow::Result;
use clap::Parser;
use gradium::{
    ApiKey, Client,
    api::{AudioFormat, TtsSetup},
    client::BaseUrl,
};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    text: String,

    #[arg(long)]
    out_file: String,

    #[arg(long)]
    api_key: Option<ApiKey>,

    #[arg(long)]
    base_url: Option<BaseUrl>,

    #[arg(long)]
    streaming: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(args.base_url, args.api_key.map(Into::into))?;
    let setup =
        TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").output_format(AudioFormat::Wav).build();

    if args.streaming {
        use tokio::io::AsyncWriteExt;

        let mut stream = client.tts_stream(setup, &args.text).await?;
        println!("request-id: {}", stream.request_id());
        let mut out_file = tokio::fs::File::create(&args.out_file).await?;
        while let Some(chunk) = stream.next_audio().await? {
            out_file.write_all(&chunk.audio).await?;
        }
        out_file.flush().await?;
        for row in stream.text_with_timestamps() {
            println!("{row:?}");
        }
    } else {
        // Non-streaming case, a single call to `client.tts` can be used to
        // generate the audio.
        let tts_result = client.tts(setup, &args.text).await?;
        println!("request-id: {}", tts_result.request_id());
        for row in tts_result.text_with_timestamps() {
            println!("{row:?}");
        }
        tokio::fs::write(&args.out_file, tts_result.raw_data()).await?;
    }
    Ok(())
}
