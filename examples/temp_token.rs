//! Speaks with a temporary token, which an application can hold in place of your API key.

use anyhow::Result;
use clap::Parser;
use gradium::{
    Client,
    api::{AudioFormat, TempToken, TtsSetup},
};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    text: String,

    #[arg(long)]
    out_file: String,
}

/// Runs on your server, which has the API key.
async fn server() -> Result<TempToken> {
    let client = Client::from_env(None, None)?;
    let temporary = client.generate_temp_token().await?;
    println!("The token expires at {}", temporary.expires_at);
    Ok(temporary.token)
}

/// Runs on the device of a user. The token opens a single WebSocket, within 5 seconds.
async fn device(token: TempToken, args: Args) -> Result<()> {
    let client = Client::from_env(None, Some(token.into()))?;
    let setup =
        TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").output_format(AudioFormat::Wav).build();
    let speech = client.tts(setup, args.text).await?;
    tokio::fs::write(&args.out_file, speech.raw_data()).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let token = server().await?;
    device(token, args).await
}
