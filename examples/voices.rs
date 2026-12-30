//! Lists, compares, clones, renames and deletes voices.

use anyhow::Result;
use clap::{Parser, Subcommand};
use gradium::{
    Client,
    api::{AudioFile, CreateVoiceBody, GetVoicesQuery, LanguageCode, VoiceId, VoiceUpdate},
};

#[derive(Parser, Debug)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Lists your voices, then those of the catalog.
    List {
        #[arg(long)]
        language: Option<LanguageCode>,

        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Finds the catalog voices that sound like another one.
    Similar {
        voice_id: VoiceId,

        #[arg(long, default_value = "en")]
        language: LanguageCode,
    },
    /// Finds the catalog voices that sound like a recording.
    Search {
        file: String,

        #[arg(long, default_value = "en")]
        language: LanguageCode,
    },
    /// Clones a voice from a recording of at least 10 seconds.
    Clone {
        file: String,

        #[arg(long)]
        name: String,

        #[arg(long, default_value = "en")]
        language: LanguageCode,
    },
    /// Renames one of your voices.
    Rename { voice_id: VoiceId, name: String },
    /// Deletes one of your voices. This cannot be undone.
    Delete { voice_id: VoiceId },
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(None, None)?;
    match args.command {
        Command::List { language, limit } => {
            let query = GetVoicesQuery::builder()
                .include_catalog(true)
                .maybe_language(language)
                .skip(0)
                .limit(limit)
                .build();
            for voice in client.list_voices(&query).await? {
                println!("{}: {}", voice.uid, voice.name);
            }
        }
        Command::Similar { voice_id, language } => {
            for found in client.similar_voices(voice_id, language, Some(5)).await? {
                println!("{}: {} ({:.2})", found.voice.uid, found.voice.name, found.similarity);
            }
        }
        Command::Search { file, language } => {
            let recording = AudioFile::read(file).await?;
            for found in client.search_voices(recording, language, Some(5)).await? {
                println!("{}: {} ({:.2})", found.voice.uid, found.voice.name, found.similarity);
            }
        }
        Command::Clone { file, name, language } => {
            let voice = CreateVoiceBody::builder()
                .name(name)
                .audio_file(AudioFile::read(file).await?)
                .language(language)
                .build();
            println!("Created {}", client.create_voice(voice).await?);
        }
        Command::Rename { voice_id, name } => {
            let changes = VoiceUpdate::builder().name(name).build();
            let voice = client.update_voice(voice_id, &changes).await?;
            println!("{} is now {}", voice.uid, voice.name);
        }
        Command::Delete { voice_id } => {
            client.delete_voice(&voice_id).await?;
            println!("Deleted {voice_id}");
        }
    }
    Ok(())
}
