//! `/voice-generator`: voices made from a description.

use super::{IsoDateTime, LanguageCode, VoiceId};
use crate::Client;
use crate::Result;
use reqwest::Method;

text! {
    /// The ID of a voice candidate. It also goes where a [`VoiceId`] does, to listen to the
    /// candidate.
    EmbeddingId;
}

impl From<EmbeddingId> for VoiceId {
    fn from(id: EmbeddingId) -> Self {
        String::from(id).into()
    }
}

impl From<&EmbeddingId> for VoiceId {
    fn from(id: &EmbeddingId) -> Self {
        id.as_str().into()
    }
}

/// The description of a voice to generate.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct VoiceGenerationRequest {
    /// What the voice sounds like.
    #[builder(into)]
    pub prompt: String,
    /// The language the voice will speak.
    #[builder(into)]
    pub language: LanguageCode,
    /// How many candidates to generate, from 1 to 5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n_samples: Option<u32>,
}

/// Filters of [`Client::list_voice_embeddings`](crate::Client::list_voice_embeddings).
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct ListVoiceEmbeddingsQuery {
    /// Number of candidates to skip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<u32>,
    /// Number of candidates to return, at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Only this candidate.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub embedding_id: Option<EmbeddingId>,
}

/// A voice candidate.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct GeneratedEmbedding {
    #[builder(into)]
    pub embedding_id: EmbeddingId,
    /// Whether the candidate can be listened to.
    pub ready: bool,
    /// When the server removes the candidate.
    #[serde(default)]
    #[builder(into)]
    pub expires_at: Option<IsoDateTime>,
}

#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Deserialize)]
pub(crate) struct VoiceEmbeddingsResponse {
    #[builder(with = FromIterator::from_iter)]
    pub embeddings: Vec<GeneratedEmbedding>,
}

/// Voice generation.
impl Client {
    /// Starts to generate voice candidates from a description.
    ///
    /// They are not ready yet: wait for them with
    /// [`list_voice_embeddings`](Self::list_voice_embeddings), then listen to them with
    /// [`tts_post`](Self::tts_post).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::{ListVoiceEmbeddingsQuery, VoiceGenerationRequest}};
    ///
    /// # async fn example(client: Client) -> anyhow::Result<()> {
    /// let request = VoiceGenerationRequest::builder()
    ///     .prompt("A calm narrator with a deep voice")
    ///     .language("en")
    ///     .build();
    /// for candidate in client.generate_voice(&request).await? {
    ///     let query =
    ///         ListVoiceEmbeddingsQuery::builder().embedding_id(candidate.embedding_id).build();
    ///     while !client.list_voice_embeddings(&query).await?.iter().any(|found| found.ready) {
    ///         tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn generate_voice(
        &self,
        request: &VoiceGenerationRequest,
    ) -> Result<Vec<GeneratedEmbedding>> {
        let response: VoiceEmbeddingsResponse =
            self.send_json(Method::POST, "voice-generator/generate", request).await?;
        Ok(response.embeddings)
    }

    /// Lists the voice candidates of your organization, newest first.
    pub async fn list_voice_embeddings(
        &self,
        query: &ListVoiceEmbeddingsQuery,
    ) -> Result<Vec<GeneratedEmbedding>> {
        let response: VoiceEmbeddingsResponse =
            self.get("voice-generator/embeddings", query).await?;
        Ok(response.embeddings)
    }
}
