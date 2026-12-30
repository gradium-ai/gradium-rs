//! `POST /speech/tts`: a whole text in one HTTP request.

use super::{ENDPOINT, TtsResponse};
use crate::Client;
use crate::Result;
use crate::api::speech::websocket::{
    Event, ServerMessage, decode, log_server_message, server_error,
};
use crate::api::{AudioFormat, JsonEncoded, ModelName, VoiceId, VoiceName};
use crate::client::JsonLines;

/// A text to synthesize with [`Client::tts_post`](crate::Client::tts_post).
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize)]
pub struct TtsPostRequest {
    #[builder(into)]
    pub text: String,
    /// The name of the TTS model. The server defaults to `default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub model_name: Option<ModelName>,
    /// The name of a predefined voice. Set either `voice` or `voice_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice: Option<VoiceName>,
    /// The ID of a voice, or of a candidate of
    /// [`Client::generate_voice`](crate::Client::generate_voice).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice_id: Option<VoiceId>,
    /// The format of the audio. The server defaults to `wav`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub output_format: Option<AudioFormat>,
    /// Custom config for the TTS model in JSON format.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub json_config: Option<JsonEncoded>,
}

/// The output of [`Client::tts_post`](crate::Client::tts_post), as it arrives.
///
/// Dropping it abandons the request.
#[derive(Debug)]
pub struct TtsPostStream {
    lines: JsonLines,
    ended: bool,
}

impl TtsPostStream {
    /// Waits for the next message: audio, text, or another one. Returns `None` after the
    /// last one.
    ///
    /// The server's `log` messages go to `tracing`.
    ///
    /// # Errors
    ///
    /// Fails if the server ends the request with an error, or if the response stops before
    /// the server's `end_of_stream`.
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        if self.ended {
            return Ok(None);
        }
        let message = self.receive().await;
        self.ended = !matches!(message, Ok(Some(_)));
        message
    }

    async fn receive(&mut self) -> Result<Option<TtsResponse>> {
        loop {
            let Some(line) = self.lines.next_line().await? else {
                bail!("the response stopped before the end of the output");
            };
            let message: TtsResponse = decode(&line)?;
            match message.event() {
                Event::EndOfStream => return Ok(None),
                Event::Error(error) => return Err(server_error(error)),
                Event::Log(log) => log_server_message(log),
                Event::Ready(_) | Event::Unknown | Event::Output => return Ok(Some(message)),
            }
        }
    }
}

/// Text to speech in one HTTP request.
impl Client {
    /// Synthesizes a whole text with one HTTP request, and hands over the output as it
    /// arrives.
    ///
    /// Use [`tts_stream`](Self::tts_stream) for a text that comes in pieces.
    ///
    /// # Errors
    ///
    /// Fails if the server refuses the request: see [`Error::Http`](crate::Error::Http).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::{TtsPostRequest, TtsResponse}};
    ///
    /// # async fn example(client: Client) -> anyhow::Result<()> {
    /// let request = TtsPostRequest::builder().text("Hello!").voice_id("Bla6SbVMczYnOhfK").build();
    /// let mut stream = client.tts_post(&request).await?;
    /// while let Some(message) = stream.next_message().await? {
    ///     if let TtsResponse::Audio(audio) = message {
    ///         println!("{} bytes", audio.raw_audio()?.len());
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn tts_post(&self, request: &TtsPostRequest) -> Result<TtsPostStream> {
        let lines = self.post_json_for_lines(ENDPOINT, request).await?;
        Ok(TtsPostStream { lines, ended: false })
    }
}
