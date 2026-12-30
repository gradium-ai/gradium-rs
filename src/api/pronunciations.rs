//! `/pronunciations`: the pronunciation dictionaries.

use super::{IsoDateTime, LanguageCode, PronunciationId};
use crate::Client;
use crate::client::path_segment;
use anyhow::Result;
use reqwest::Method;

text! {
    /// The ID of an organization.
    OrgId;
}

number! {
    /// The ID of a rule of a pronunciation dictionary.
    #[derive(Eq)]
    PronunciationRuleId(i64);
}

/// A rule that replaces a written form with one that is read as intended.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct PronunciationRuleCreate {
    /// The text to replace.
    #[builder(into)]
    pub original: String,
    /// What to read instead.
    #[builder(into)]
    pub rewrite: String,
    #[builder(default)]
    pub case_sensitive: bool,
}

/// A pronunciation dictionary to create.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct PronunciationDictionaryCreate {
    #[builder(into)]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub description: Option<String>,
    #[builder(into)]
    pub language: LanguageCode,
    #[builder(default, with = FromIterator::from_iter)]
    pub rules: Vec<PronunciationRuleCreate>,
}

/// What to change in a pronunciation dictionary. An unset field stays as it is.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct PronunciationDictionaryUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub language: Option<LanguageCode>,
    /// Replaces all the rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(with = FromIterator::from_iter)]
    pub rules: Option<Vec<PronunciationRuleCreate>>,
}

/// A rule of a pronunciation dictionary.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct PronunciationRuleResponse {
    #[builder(into)]
    pub id: PronunciationRuleId,
    #[builder(into)]
    pub original: String,
    #[builder(into)]
    pub rewrite: String,
    #[serde(default)]
    #[builder(default)]
    pub case_sensitive: bool,
}

/// A pronunciation dictionary of your organization.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct PronunciationDictionaryResponse {
    #[builder(into)]
    pub uid: PronunciationId,
    #[builder(into)]
    pub org_uid: OrgId,
    #[builder(into)]
    pub name: String,
    #[serde(default)]
    #[builder(into)]
    pub description: Option<String>,
    #[builder(into)]
    pub language: LanguageCode,
    #[builder(into)]
    pub created_at: IsoDateTime,
    #[serde(default)]
    #[builder(default, with = FromIterator::from_iter)]
    pub rules: Vec<PronunciationRuleResponse>,
}

/// Filters of [`Client::list_pronunciations`](crate::Client::list_pronunciations). They
/// combine, and an unset one is not sent.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct ListPronunciationsQuery {
    /// Number of dictionaries to return, at most. The server defaults to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Number of dictionaries to skip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub language: Option<LanguageCode>,
}

#[derive(Debug, bon::Builder, serde::Deserialize)]
pub(crate) struct PronunciationDictionaryListResponse {
    #[builder(with = FromIterator::from_iter)]
    pub dictionaries: Vec<PronunciationDictionaryResponse>,
}

/// Pronunciation dictionaries.
impl Client {
    /// Creates a pronunciation dictionary. Its `uid` goes to the
    /// `pronunciation_id` of a [`TtsSetup`](super::TtsSetup).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{
    ///     Client,
    ///     api::{PronunciationDictionaryCreate, PronunciationRuleCreate, TtsSetup},
    /// };
    ///
    /// # async fn example() -> anyhow::Result<()> {
    /// let client = Client::from_env(None, None)?;
    /// let dictionary = PronunciationDictionaryCreate::builder()
    ///     .name("Acronyms")
    ///     .language("en")
    ///     .rules([PronunciationRuleCreate::builder().original("SQL").rewrite("sequel").build()])
    ///     .build();
    /// let dictionary = client.create_pronunciation(&dictionary).await?;
    /// let setup = TtsSetup::builder()
    ///     .voice_id("Bla6SbVMczYnOhfK")
    ///     .pronunciation_id(dictionary.uid)
    ///     .build();
    /// let result = client.tts(setup, "I like SQL.").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn create_pronunciation(
        &self,
        dictionary: &PronunciationDictionaryCreate,
    ) -> Result<PronunciationDictionaryResponse> {
        self.send_json(Method::POST, "pronunciations/", dictionary).await
    }

    /// Lists the pronunciation dictionaries of your organization.
    pub async fn list_pronunciations(
        &self,
        query: &ListPronunciationsQuery,
    ) -> Result<Vec<PronunciationDictionaryResponse>> {
        let list: PronunciationDictionaryListResponse = self.get("pronunciations/", query).await?;
        Ok(list.dictionaries)
    }

    /// Gets a pronunciation dictionary.
    pub async fn get_pronunciation(
        &self,
        pronunciation_id: impl Into<PronunciationId>,
    ) -> Result<PronunciationDictionaryResponse> {
        self.get(&pronunciation_endpoint(&pronunciation_id.into())?, &()).await
    }

    /// Changes a pronunciation dictionary, and returns it.
    pub async fn update_pronunciation(
        &self,
        pronunciation_id: impl Into<PronunciationId>,
        changes: &PronunciationDictionaryUpdate,
    ) -> Result<PronunciationDictionaryResponse> {
        let endpoint = pronunciation_endpoint(&pronunciation_id.into())?;
        self.send_json(Method::PUT, &endpoint, changes).await
    }

    /// Deletes a pronunciation dictionary. This cannot be undone.
    pub async fn delete_pronunciation(
        &self,
        pronunciation_id: impl Into<PronunciationId>,
    ) -> Result<()> {
        self.delete(&pronunciation_endpoint(&pronunciation_id.into())?).await
    }
}

fn pronunciation_endpoint(pronunciation_id: &PronunciationId) -> Result<String> {
    Ok(format!("pronunciations/{}", path_segment(pronunciation_id.as_str())?))
}
