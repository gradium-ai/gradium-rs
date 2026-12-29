//! Creates a pronunciation dictionary, speaks with it, then deletes it.

use anyhow::Result;
use clap::Parser;
use gradium::{
    Client,
    api::{AudioFormat, PronunciationDictionaryCreate, PronunciationRuleCreate, TtsSetup},
};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long, default_value = "I like SQL.")]
    text: String,

    /// What to replace in the text.
    #[arg(long, default_value = "SQL")]
    original: String,

    /// What to read instead.
    #[arg(long, default_value = "sequel")]
    rewrite: String,

    #[arg(long)]
    out_file: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(None, None)?;
    let rule =
        PronunciationRuleCreate::builder().original(args.original).rewrite(args.rewrite).build();
    let dictionary = PronunciationDictionaryCreate::builder()
        .name("gradium-rs example")
        .language("en")
        .rules([rule])
        .build();
    let dictionary = client.create_pronunciation(&dictionary).await?;
    println!("Created {}", dictionary.uid);

    let setup = TtsSetup::builder()
        .voice_id("Bla6SbVMczYnOhfK")
        .output_format(AudioFormat::Wav)
        .pronunciation_id(&dictionary.uid)
        .build();
    let speech = client.tts(setup, args.text).await;

    // Even if the speech failed, so that nothing is left behind.
    client.delete_pronunciation(&dictionary.uid).await?;
    println!("Deleted {}", dictionary.uid);

    tokio::fs::write(&args.out_file, speech?.raw_data()).await?;
    Ok(())
}
