//! `/speech/s2s`: speech to speech, for live translation.
//!
//! It pairs the input side of speech-to-text with the output side of text-to-speech.

mod realtime;

pub use realtime::*;

use super::{
    AudioChunk, AudioInput, AudioRequest, AudioResponse, ClientReqId, EndOfStreamRequest,
    EndOfStreamResponse, ErrorResponse, Hertz, JsonEncoded, LogLevel, LogResponse, ModelExt,
    ModelName, RequestId, Residency, Samples, SpokenTextResponse, StreamName, TextWithTimestamps,
    VoiceEmbedding, VoiceName, joined,
};
use crate::Client;
use crate::api::speech::exchange::Exchange;
use crate::api::speech::websocket::{Event, ServerMessage, connect};
use crate::api::{AudioFormat, Seconds, VoiceId};
use anyhow::Result;

pub(crate) const ENDPOINT: &str = "speech/s2s";

/// Settings of a speech-to-speech request.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct S2sSetup {
    /// The speech-to-speech model. `s2s-translate` by default, for live translation.
    #[builder(default = "s2s-translate", into)]
    pub model_name: ModelName,
    /// The model that transcribes the input. `stt-translate` by default.
    #[builder(default = "stt-translate", into)]
    pub stt_model_name: ModelName,
    /// The model that synthesizes the output. `default` by default.
    #[builder(default = "default", into)]
    pub tts_model_name: ModelName,
    /// The format of the audio you send.
    #[builder(default = AudioFormat::Pcm, into)]
    pub input_format: AudioFormat,
    /// The format of the audio you receive.
    #[builder(default = AudioFormat::Pcm, into)]
    pub output_format: AudioFormat,
    /// The voice of the output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice_id: Option<VoiceId>,
    /// The name of a predefined voice, used without a `voice_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice: Option<VoiceName>,
    /// A voice embedding to speak with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice_emb: Option<VoiceEmbedding>,
    /// Model options. `target_language` is required for live translation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub json_config: Option<JsonEncoded>,
    /// Your ID of the request, for a multiplexed connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
    /// How long the server may retry to dispatch the request before it fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub retry_for_s: Option<Seconds>,
    /// Whether the server closes the connection once the request is complete. It does by
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_ws_on_eos: Option<bool>,
    /// The lowest level of the server `log` messages to receive. Unset, the server sends
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub log_level: Option<LogLevel>,
}

/// What the client sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant, reason = "Sent once, then dropped")]
pub(crate) enum S2sRequest {
    Setup(S2sSetup),
    Audio(AudioRequest),
    EndOfStream(EndOfStreamRequest),
}

/// Server response indicating the session is ready.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct S2sReadyResponse {
    /// The model name being used
    #[builder(into)]
    pub model_name: ModelName,
    /// The model that `model_name` resolved to, when the server tells
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub model_ext: Option<ModelExt>,
    /// Audio sample rate in Hz
    #[builder(into)]
    pub sample_rate: Hertz,
    /// Audio frame size in samples
    #[builder(into)]
    pub frame_size: Samples,
    /// Names of available audio streams
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(
        default,
        with = |names: impl IntoIterator<Item = impl Into<StreamName>>| {
            names.into_iter().map(Into::into).collect()
        }
    )]
    pub audio_stream_names: Vec<StreamName>,
    /// Names of available text streams
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(
        default,
        with = |names: impl IntoIterator<Item = impl Into<StreamName>>| {
            names.into_iter().map(Into::into).collect()
        }
    )]
    pub text_stream_names: Vec<StreamName>,
    /// Optional request ID for tracking
    #[builder(into)]
    pub request_id: RequestId,
    /// Data residency the session got, such as `pinned; zone=eu`,
    /// `best-effort; zone=us` or `none`, when the server tells
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub residency: Option<Residency>,
    /// Optional client request ID for multiplexing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// What the server sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum S2sResponse {
    /// The server accepted the setup.
    Ready(S2sReadyResponse),
    /// A server log line meant for the user, e.g. a setup warning
    Log(LogResponse),
    /// A chunk of the output audio.
    Audio(AudioResponse),
    /// A piece of the text spoken.
    Text(SpokenTextResponse),
    /// The request failed.
    Error(ErrorResponse),
    /// The request is complete.
    EndOfStream(EndOfStreamResponse),
    /// A response type unsupported by this SDK version.
    #[serde(other)]
    Unknown,
}

impl ServerMessage for S2sResponse {
    type Ready = S2sReadyResponse;

    fn event(&self) -> Event<'_, S2sReadyResponse> {
        match self {
            Self::Ready(ready) => Event::Ready(ready),
            Self::Log(log) => Event::Log(log),
            Self::Error(error) => Event::Error(error),
            Self::EndOfStream(_) => Event::EndOfStream,
            Self::Unknown => Event::Unknown,
            _ => Event::Output,
        }
    }
}

/// The output of a speech-to-speech request, as it arrives.
///
/// The audio is sent in the background. Dropping the stream abandons the request.
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, api::{AudioInput, S2sSetup}};
///
/// # async fn example(microphone: AudioInput) -> anyhow::Result<()> {
/// let client = Client::from_env(None, None)?;
/// let setup = S2sSetup::builder()
///     .voice_id("Bla6SbVMczYnOhfK")
///     .json_config(&serde_json::json!({"target_language": "en"}))
///     .build();
/// let mut stream = client.s2s_stream(setup, microphone).await?;
/// while let Some(chunk) = stream.next_audio().await? {
///     println!("{} bytes at {} s", chunk.audio.len(), chunk.start_s);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct S2sStream {
    exchange: Exchange<S2sRequest, S2sResponse>,
    ready: S2sReadyResponse,
    text_with_timestamps: Vec<TextWithTimestamps>,
}

impl S2sStream {
    async fn start(client: &Client, setup: S2sSetup, audio: AudioInput) -> Result<Self> {
        let connection = connect(client, ENDPOINT).await?;
        let client_req_id = setup.client_req_id.clone();
        let requests = audio.into_requests(
            S2sRequest::Setup(setup),
            client_req_id,
            S2sRequest::Audio,
            S2sRequest::EndOfStream,
        );
        let (exchange, ready) = Exchange::start(connection, requests).await?;
        Ok(Self { exchange, ready, text_with_timestamps: Vec::new() })
    }

    /// Waits for the next message: audio, text, or another one. Returns `None` after the
    /// last one.
    ///
    /// The server's `log` messages go to `tracing`.
    ///
    /// # Errors
    ///
    /// Fails if the server ends the request with an error, if the connection drops before
    /// the end, or if the input fails.
    pub async fn next_message(&mut self) -> Result<Option<S2sResponse>> {
        let message = self.exchange.next_message().await?;
        if let Some(S2sResponse::Text(text)) = &message {
            self.text_with_timestamps.push(text.into());
        }
        Ok(message)
    }

    /// Waits for the next chunk of audio. Returns `None` after the last one.
    ///
    /// The text that comes along is collected in
    /// [`text_with_timestamps`](Self::text_with_timestamps). It fails like
    /// [`next_message`](Self::next_message).
    pub async fn next_audio(&mut self) -> Result<Option<AudioChunk>> {
        while let Some(message) = self.next_message().await? {
            if let S2sResponse::Audio(chunk) = message {
                return Ok(Some(chunk.try_into()?));
            }
        }
        Ok(None)
    }

    /// The pieces of text spoken so far, with their place in the output audio.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }

    /// The sample rate of the output audio.
    pub fn sample_rate(&self) -> Hertz {
        self.ready.sample_rate
    }

    /// The size of an output frame.
    pub fn frame_size(&self) -> Samples {
        self.ready.frame_size
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.ready.request_id
    }

    /// The data residency the request got, when the server tells.
    pub fn residency(&self) -> Option<&Residency> {
        self.ready.residency.as_ref()
    }

    /// The model that the setup's `model_name` resolved to, when the server tells.
    pub fn model_ext(&self) -> Option<&ModelExt> {
        self.ready.model_ext.as_ref()
    }

    /// Reads the stream to its end.
    async fn collect(mut self) -> Result<S2sResult> {
        let mut raw_data = Vec::new();
        while let Some(chunk) = self.next_audio().await? {
            raw_data.extend(chunk.audio);
        }
        Ok(S2sResult {
            raw_data,
            request_id: self.ready.request_id,
            sample_rate: self.ready.sample_rate,
            text_with_timestamps: self.text_with_timestamps,
        })
    }
}

/// The whole output of a speech-to-speech request.
#[derive(Debug, Clone, bon::Builder)]
pub struct S2sResult {
    #[builder(into)]
    raw_data: Vec<u8>,
    #[builder(into)]
    request_id: RequestId,
    #[builder(into)]
    sample_rate: Hertz,
    #[builder(with = FromIterator::from_iter)]
    text_with_timestamps: Vec<TextWithTimestamps>,
}

impl S2sResult {
    /// The audio, in the output format of the request.
    pub fn raw_data(&self) -> &[u8] {
        &self.raw_data
    }

    /// The text spoken, its pieces joined by spaces.
    pub fn text(&self) -> String {
        joined(&self.text_with_timestamps)
    }

    /// The pieces of text spoken, with their place in the output audio.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    /// The sample rate of the output audio.
    pub fn sample_rate(&self) -> Hertz {
        self.sample_rate
    }
}

/// Speech to speech: live translation.
impl Client {
    /// Translates a speech, and returns once the output is complete.
    ///
    /// # Arguments
    ///
    /// * `setup` - The voice, the formats and, in `json_config`, the `target_language`
    /// * `audio` - The bytes of a recording, or another [`AudioInput`]
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, api::{AudioFormat, S2sSetup}};
    ///
    /// # async fn example() -> anyhow::Result<()> {
    /// let client = Client::from_env(None, None)?;
    /// let setup = S2sSetup::builder()
    ///     .voice_id("Bla6SbVMczYnOhfK")
    ///     .input_format(AudioFormat::Wav)
    ///     .output_format(AudioFormat::Wav)
    ///     .json_config(&serde_json::json!({"target_language": "en"}))
    ///     .build();
    /// let result = client.s2s(setup, tokio::fs::read("french.wav").await?).await?;
    /// println!("{}", result.text());
    /// tokio::fs::write("english.wav", result.raw_data()).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn s2s(&self, setup: S2sSetup, audio: impl Into<AudioInput>) -> Result<S2sResult> {
        self.s2s_stream(setup, audio).await?.collect().await
    }

    /// Translates a speech, and hands over the output as it arrives.
    ///
    /// # Arguments
    ///
    /// * `setup` - The voice, the formats and, in `json_config`, the `target_language`
    /// * `audio` - The bytes of a recording, or another [`AudioInput`], such as the chunks of
    ///   a microphone as they come
    pub async fn s2s_stream(
        &self,
        setup: S2sSetup,
        audio: impl Into<AudioInput>,
    ) -> Result<S2sStream> {
        S2sStream::start(self, setup, audio.into()).await
    }

    /// Opens a speech-to-speech connection for one request, that you feed yourself.
    pub async fn s2s_realtime(&self, setup: S2sSetup) -> Result<S2sRealtime> {
        S2sRealtime::start(self, setup).await
    }

    /// Opens a speech-to-speech connection for several requests.
    pub async fn s2s_multiplex(&self) -> Result<S2sMultiplexStream> {
        S2sMultiplexStream::connect(self).await
    }
}
