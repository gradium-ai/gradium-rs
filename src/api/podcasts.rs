//! `/podcasts`: the script of a conversation between several voices.
//!
//! **Experimental**: it may change, or go away, in any release.

use super::{Filename, SpeakerIndex, VoiceId};
use crate::Client;
use crate::client::JsonLines;
use crate::{Error, Result};
use reqwest::multipart::{Form, Part};

/// A document to base a script on. **Experimental**.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct PodcastSource {
    #[builder(into)]
    pub filename: Filename,
    /// The bytes of the file.
    #[builder(into)]
    pub content: Vec<u8>,
}

/// What a script is about, and who speaks it. **Experimental**.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct PodcastScriptRequest {
    /// The voice of each speaker, from speaker `0` on: two or more. The server refuses more
    /// speakers than it supports.
    #[builder(
        with = |voices: impl IntoIterator<Item = impl Into<VoiceId>>| {
            voices.into_iter().map(Into::into).collect()
        }
    )]
    pub voices: Vec<VoiceId>,
    pub file: Option<PodcastSource>,
    /// What to talk about, and how.
    #[builder(into)]
    pub instructions: Option<String>,
}

/// What one speaker says before another one answers. **Experimental**.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct PodcastLine {
    #[builder(into)]
    pub speaker_id: SpeakerIndex,
    #[builder(into)]
    pub text: String,
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ScriptEvent {
    Line(PodcastLine),
    Done,
    Error {
        message: String,
    },
    /// How the writing goes, or an event this SDK version does not know.
    #[serde(other)]
    Other,
}

/// The lines of a script, as they are written. **Experimental**.
///
/// Dropping it abandons the request.
#[derive(Debug)]
pub struct PodcastScriptStream {
    lines: JsonLines,
    ended: bool,
}

impl PodcastScriptStream {
    /// Waits for the next line of the script. Returns `None` after the last one.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot write the script, or if the response stops before its end.
    pub async fn next_line(&mut self) -> Result<Option<PodcastLine>> {
        if self.ended {
            return Ok(None);
        }
        let line = self.receive().await;
        self.ended = !matches!(line, Ok(Some(_)));
        line
    }

    async fn receive(&mut self) -> Result<Option<PodcastLine>> {
        loop {
            let Some(event) = self.lines.next_line().await? else {
                bail!("the response stopped before the end of the script");
            };
            match serde_json::from_str(&event).map_err(Error::other)? {
                ScriptEvent::Line(line) => return Ok(Some(line)),
                ScriptEvent::Done => return Ok(None),
                ScriptEvent::Error { message } => {
                    return Err(Error::Server { code: None, message });
                }
                ScriptEvent::Other => {}
            }
        }
    }
}

/// Podcasts (experimental).
impl Client {
    /// Writes the script of a conversation between two voices or more. Speak its lines with
    /// [`TtsRealtime::send_speaker_text`](crate::api::TtsRealtime::send_speaker_text).
    ///
    /// **Experimental**: it may change, or go away, in any release. Only the organizations
    /// that Gradium gave access to can use it.
    ///
    /// # Errors
    ///
    /// Fails if the server refuses the request: see [`Error::Http`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::PodcastScriptRequest};
    ///
    /// # async fn example(client: Client) -> anyhow::Result<()> {
    /// let request = PodcastScriptRequest::builder()
    ///     .voices(["first-voice-id", "second-voice-id"])
    ///     .instructions("Why the sky is blue")
    ///     .build();
    /// let mut script = client.podcast_script(request).await?;
    /// while let Some(line) = script.next_line().await? {
    ///     println!("{}: {}", line.speaker_id, line.text);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn podcast_script(
        &self,
        request: PodcastScriptRequest,
    ) -> Result<PodcastScriptStream> {
        let mut form = Form::new();
        for voice in request.voices {
            form = form.text("voices", String::from(voice));
        }
        if let Some(PodcastSource { filename, content }) = request.file {
            form = form.part("file", Part::bytes(content).file_name(String::from(filename)));
        }
        if let Some(instructions) = request.instructions {
            form = form.text("instructions", instructions);
        }
        let lines = self.post_form_for_lines("podcasts/script", form).await?;
        Ok(PodcastScriptStream { lines, ended: false })
    }
}
