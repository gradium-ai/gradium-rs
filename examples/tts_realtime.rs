//! Sends a text word by word while the audio comes back.

use anyhow::Result;
use clap::Parser;
use gradium::{
    Client,
    api::{AudioFormat, TtsResponse, TtsSetup},
};
use tokio::io::AsyncWriteExt;

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    text: String,

    #[arg(long)]
    out_file: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(None, None)?;
    let setup =
        TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").output_format(AudioFormat::Wav).build();
    let (mut sender, mut receiver) = client.tts_realtime(setup).await?.split();

    let send = async {
        for word in args.text.split_whitespace() {
            sender.send_text(word).await?;
        }
        sender.send_eos().await?;
        anyhow::Ok(())
    };
    let receive = async {
        let mut out_file = tokio::fs::File::create(&args.out_file).await?;
        while let Some(message) = receiver.next_message().await? {
            match message {
                TtsResponse::Audio(audio) => out_file.write_all(&audio.raw_audio()?).await?,
                TtsResponse::Text(text) => println!("[{:.2} s] {}", text.start_s, text.text),
                _ => {}
            }
        }
        out_file.flush().await?;
        Ok(())
    };
    tokio::try_join!(send, receive)?;
    Ok(())
}
