//! `/voices`: the catalog, and the voices of your organization.

use super::{AudioFile, AudioFormat, Filename, LanguageCode, Seconds, VoiceId};
use crate::Client;
use crate::Result;
use crate::client::path_segment;
use reqwest::Method;

text! {
    /// A language and its accent, such as `es-mx`.
    Locale;
    /// `male`, `female` or `neutral`.
    Gender;
    /// How old a voice sounds.
    Age;
    /// What a voice is made for, such as `Customer Service` or `Narration`.
    UseCase;
    /// What a voice is approved for: `telephony` or `on-device`.
    Channel;
    TagCategory;
    TagValue;
}

number! {
    /// Cosine similarity, from -1 to 1. Use it to order voices, not as a threshold.
    Similarity(f64);
    /// The display order in the catalog, lowest first.
    Rank(f64);
    /// The ID of a preview of a voice.
    PreviewId(i64);
}

/// A voice to clone from an audio sample.
///
/// At least 10 seconds of clear audio give the best results.
#[derive(Debug, Clone, PartialEq, bon::Builder)]
pub struct CreateVoiceBody {
    /// The audio sample.
    pub audio_file: AudioFile,
    #[builder(into)]
    pub name: String,
    /// The language spoken in the sample.
    #[builder(into)]
    pub language: LanguageCode,
    /// The format of the sample. Unset, the server infers it from the file name.
    #[builder(into)]
    pub input_format: Option<AudioFormat>,
    #[builder(into)]
    pub description: Option<String>,
    /// Where the sample starts in the file. The start of the file by default.
    #[builder(into)]
    pub start_s: Option<Seconds>,
    /// Whether the server enhances the clone. It does by default.
    pub enhance: Option<bool>,
    /// How long the server waits for the voice to be ready. 10 seconds by default.
    #[builder(into)]
    pub timeout_s: Option<Seconds>,
}

/// The answer to the creation of a voice. A refusal comes as an `error` without `uid`.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Deserialize)]
pub(crate) struct VoiceCreateResponse {
    #[serde(default)]
    #[builder(into)]
    pub uid: Option<VoiceId>,
    /// With a `uid`, the voice exists but is not ready yet.
    #[serde(default)]
    #[builder(into)]
    pub error: Option<String>,
}

/// What to change in a voice. An unset field stays as it is.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct VoiceUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub language: Option<LanguageCode>,
    /// Where the sample starts in its file.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub start_s: Option<Seconds>,
    /// Replaces all the tags.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(with = FromIterator::from_iter)]
    pub tags: Option<Vec<ExportedTag>>,
}

/// Filters of [`Client::list_voices`](crate::Client::list_voices). They combine, and an
/// unset one is not sent.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct GetVoicesQuery {
    /// Number of voices to skip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<u32>,
    /// Number of voices to return, at most. The server defaults to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Whether to return the Gradium catalog after your organization's voices.
    /// The server defaults to `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_catalog: Option<bool>,
    /// Language code, in every accent, such as `es`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub language: Option<LanguageCode>,
    /// A single accent, such as `es-mx`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub locale: Option<Locale>,
    /// `male`, `female` or `neutral`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub gender: Option<Gender>,
    /// Use case, such as `Customer Service` or `Narration`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub use_case: Option<UseCase>,
    /// Channel a catalog voice is approved for: `telephony` or `on-device`. Your
    /// organization's own voices never match.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub channel: Option<Channel>,
}

/// Filters of [`Client::similar_voices`](crate::Client::similar_voices).
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub(crate) struct SimilarVoicesQuery {
    #[builder(into)]
    pub language: LanguageCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
}

/// A tag of a voice, such as its gender or accent.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct ExportedTag {
    #[serde(default)]
    #[builder(into)]
    pub category: Option<TagCategory>,
    #[builder(into)]
    pub value: TagValue,
}

/// A recorded example of a voice. Get its audio with
/// [`Client::voice_preview_audio`](crate::Client::voice_preview_audio).
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct PreviewSample {
    #[builder(into)]
    pub id: PreviewId,
    /// What the voice says.
    #[serde(default)]
    #[builder(into)]
    pub text: Option<String>,
    pub is_default: bool,
}

/// A catalog voice, or one of your organization's own.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct ApiVoiceResponse {
    /// The ID to pass as `voice_id` in a TTS setup.
    #[builder(into)]
    pub uid: VoiceId,
    #[builder(into)]
    pub name: String,
    #[serde(default)]
    #[builder(into)]
    pub description: Option<String>,
    #[serde(default)]
    #[builder(into)]
    pub filename: Option<Filename>,
    #[serde(default)]
    #[builder(into)]
    pub start_s: Option<Seconds>,
    /// Whether the voice belongs to the Gradium catalog.
    pub is_catalog: bool,
    pub is_pro_clone: bool,
    #[serde(default)]
    #[builder(into)]
    pub language: Option<LanguageCode>,
    #[serde(default)]
    #[builder(into)]
    pub locale: Option<Locale>,
    #[serde(default)]
    #[builder(into)]
    pub gender: Option<Gender>,
    #[serde(default)]
    #[builder(into)]
    pub age: Option<Age>,
    /// Catalog display order, lowest first. `None` for custom voices.
    #[serde(default)]
    #[builder(into)]
    pub rank: Option<Rank>,
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, with = FromIterator::from_iter)]
    pub tags: Vec<ExportedTag>,
    /// The default one first.
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, with = FromIterator::from_iter)]
    pub preview_samples: Vec<PreviewSample>,
}

/// A voice and how close it sounds to the one searched for.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct VoiceMatch {
    pub voice: ApiVoiceResponse,
    /// Cosine similarity, from -1 to 1. Use it to order voices, not as a threshold.
    #[builder(into)]
    pub similarity: Similarity,
}

/// The catalog voices closest to a recording or to another voice.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub(crate) struct MatchResponse {
    /// Closest first.
    #[builder(with = FromIterator::from_iter)]
    pub matches: Vec<VoiceMatch>,
}

/// Voices.
impl Client {
    /// Lists your organization's voices and, with `include_catalog`, the Gradium catalog.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::GetVoicesQuery};
    ///
    /// # async fn example() -> anyhow::Result<()> {
    /// let client = Client::from_env(None, None)?;
    /// let query = GetVoicesQuery::builder()
    ///     .include_catalog(true)
    ///     .language("es")
    ///     .build();
    /// for voice in client.list_voices(&query).await? {
    ///     println!("{}: {}", voice.uid, voice.name);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn list_voices(&self, query: &GetVoicesQuery) -> Result<Vec<ApiVoiceResponse>> {
        self.get("voices/", query).await
    }

    /// Clones a voice from an audio sample, and returns its ID.
    ///
    /// If the voice needs more time than `timeout_s`, it is returned anyway, and a warning
    /// goes to `tracing`: requests that use it may fail for a moment.
    ///
    /// # Errors
    ///
    /// Fails if the server refuses the request or the sample.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::{AudioFile, CreateVoiceBody, TtsSetup}};
    ///
    /// # async fn example() -> anyhow::Result<()> {
    /// let client = Client::from_env(None, None)?;
    /// let sample = AudioFile::read("sample.wav").await?;
    /// let voice = CreateVoiceBody::builder()
    ///     .name("My voice")
    ///     .audio_file(sample)
    ///     .language("en")
    ///     .description("Calm")
    ///     .build();
    /// let voice_id = client.create_voice(voice).await?;
    /// let setup = TtsSetup::builder().voice_id(voice_id).build();
    /// let result = client.tts(setup, "Hello, world!").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn create_voice(&self, voice: CreateVoiceBody) -> Result<VoiceId> {
        let fields = [
            ("name", Some(voice.name)),
            ("language", Some(voice.language.into())),
            ("input_format", voice.input_format.map(|format| format.to_string())),
            ("description", voice.description),
            ("start_s", voice.start_s.map(|start| start.to_string())),
            ("enhance", voice.enhance.map(|enhance| enhance.to_string())),
            ("timeout_s", voice.timeout_s.map(|timeout| timeout.to_string())),
        ];
        let mut form = voice.audio_file.into_form();
        for (name, value) in fields {
            if let Some(value) = value {
                form = form.text(name, value);
            }
        }
        let created: VoiceCreateResponse = self.post_form("voices/", form).await?;
        match (created.uid, created.error) {
            (Some(voice_id), None) => Ok(voice_id),
            (Some(voice_id), Some(reason)) => {
                tracing::warn!(%voice_id, "The voice is created, but not ready: {reason}");
                Ok(voice_id)
            }
            (None, Some(reason)) => bail!("the server did not create the voice: {reason}"),
            (None, None) => bail!("the server did not create the voice"),
        }
    }

    /// Gets a voice of your organization or of the catalog.
    pub async fn get_voice(&self, voice_id: impl Into<VoiceId>) -> Result<ApiVoiceResponse> {
        self.get(&voice_endpoint(&voice_id.into())?, &()).await
    }

    /// Gets the audio of one of a voice's `preview_samples`, as Opus in an Ogg container.
    pub async fn voice_preview_audio(
        &self,
        voice_id: impl Into<VoiceId>,
        preview_id: impl Into<PreviewId>,
    ) -> Result<Vec<u8>> {
        let (voice, preview_id) = (voice_endpoint(&voice_id.into())?, preview_id.into());
        self.get_bytes(&format!("{voice}/previews/{preview_id}/audio")).await
    }

    /// Changes the properties of one of your organization's voices, and returns the voice.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::VoiceUpdate};
    ///
    /// # async fn example(client: Client) -> anyhow::Result<()> {
    /// let changes = VoiceUpdate::builder().name("Narrator").build();
    /// let voice = client.update_voice("voice-id", &changes).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn update_voice(
        &self,
        voice_id: impl Into<VoiceId>,
        changes: &VoiceUpdate,
    ) -> Result<ApiVoiceResponse> {
        self.send_json(Method::PUT, &voice_endpoint(&voice_id.into())?, changes).await
    }

    /// Deletes one of your organization's voices. This cannot be undone.
    pub async fn delete_voice(&self, voice_id: impl Into<VoiceId>) -> Result<()> {
        self.delete(&voice_endpoint(&voice_id.into())?).await
    }

    /// Finds the catalog voices that sound closest to a catalog voice, closest first.
    ///
    /// # Arguments
    ///
    /// * `voice_id` - A catalog voice. Your organization's own voices have no similar voices
    /// * `language` - Only voices of this language are returned, such as `en`
    /// * `top_k` - How many voices to return at most, from 1 to 20. The server defaults to 5
    pub async fn similar_voices(
        &self,
        voice_id: impl Into<VoiceId>,
        language: impl Into<LanguageCode>,
        top_k: Option<u32>,
    ) -> Result<Vec<VoiceMatch>> {
        let query = SimilarVoicesQuery::builder().language(language).maybe_top_k(top_k).build();
        let endpoint = format!("{}/similar", voice_endpoint(&voice_id.into())?);
        let response: MatchResponse = self.get(&endpoint, &query).await?;
        Ok(response.matches)
    }

    /// Finds the catalog voices that sound closest to a recording of one person, closest
    /// first.
    ///
    /// Only the first 5 seconds are compared. No voice is created.
    ///
    /// # Arguments
    ///
    /// * `audio_file` - The recording, without music or other voices
    /// * `language` - Only voices of this language are returned, such as `en`
    /// * `top_k` - How many voices to return at most, from 1 to 20. The server defaults to 5
    pub async fn search_voices(
        &self,
        audio_file: AudioFile,
        language: impl Into<LanguageCode>,
        top_k: Option<u32>,
    ) -> Result<Vec<VoiceMatch>> {
        let mut form = audio_file.into_form().text("language", String::from(language.into()));
        if let Some(top_k) = top_k {
            form = form.text("top_k", top_k.to_string());
        }
        let response: MatchResponse = self.post_form("voices/search", form).await?;
        Ok(response.matches)
    }
}

fn voice_endpoint(voice_id: &VoiceId) -> Result<String> {
    Ok(format!("voices/{}", path_segment(voice_id.as_str())?))
}
