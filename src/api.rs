//! The Gradium API, with one module per path: `/api/voices` is in [`voices`].
//!
//! A module holds what its endpoints take and return, and the methods of
//! [`Client`](crate::Client) that call them. All its types are available here too, next to
//! those that several modules share.
//!
//! # Types
//!
//! A bare `String` or `u32` says nothing about what it holds, and lets a voice ID go where a
//! model name is expected. Every scalar that is an identifier, a coded value, an encoded
//! payload or a quantity with a unit has its own type. Free-form text, such as names,
//! descriptions and the text to synthesize, stays a `String`, and a plain count an integer.
//!
//! The text types convert from any string, and the methods of this crate accept anything
//! that does: `client.similar_voices("voice-id", "en", None)`. The numeric types are written
//! `Seconds(1.5)`, and give their value back as `.0`.
//!
//! They check nothing: the server refuses what it does not support.

pub mod api_keys;
pub(crate) mod oauth;
pub mod podcasts;
pub mod pronunciations;
pub mod speech;
pub mod usages;
pub mod voice_generator;
pub mod voices;
pub mod watermark;

pub use api_keys::*;
pub use podcasts::*;
pub use pronunciations::*;
pub use speech::*;
pub use usages::*;
pub use voice_generator::*;
pub use voices::*;
pub use watermark::*;

use crate::Result;
use anyhow::Context;
use reqwest::multipart::{Form, Part};
use std::path::Path;

coded! {
    /// The encoding of an audio.
    AudioFormat {
        /// Raw PCM audio
        Pcm = "pcm",
        /// WAV file format
        Wav = "wav",
        /// Opus compressed audio, in an Ogg container
        Opus = "opus",
    }
}

text! {
    /// The ID of a voice, from the catalog or your organization.
    VoiceId;
    /// The ID of a pronunciation dictionary.
    PronunciationId;
    /// A language code, such as `es`.
    LanguageCode;
    Filename;
    /// An ISO 8601 date and time, such as `2026-05-23T12:00:00Z`.
    IsoDateTime;
}

number! {
    Seconds(f64);
}

/// An audio file to upload.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct AudioFile {
    /// Name of the file. The server reads the audio format from its extension, such
    /// as `clip.wav`. For raw audio, the extension also gives the sample rate:
    /// `clip.pcm_16000`.
    #[builder(into)]
    pub filename: Filename,
    /// The bytes of the file.
    #[builder(into)]
    pub content: Vec<u8>,
}

impl AudioFile {
    /// Reads a file, and keeps its name.
    pub async fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let filename = path
            .file_name()
            .with_context(|| format!("{} has no file name", path.display()))?
            .to_string_lossy();
        let content = tokio::fs::read(path)
            .await
            .with_context(|| format!("cannot read {}", path.display()))?;
        Ok(Self::builder().filename(filename.as_ref()).content(content).build())
    }

    /// A form that uploads the file.
    pub(crate) fn into_form(self) -> Form {
        let part = Part::bytes(self.content).file_name(String::from(self.filename));
        Form::new().part("audio_file", part)
    }
}

/// Reads a field the server may omit or send as `null` as its default value.
pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(<Option<T> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}
