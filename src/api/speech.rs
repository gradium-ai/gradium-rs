//! `/speech`: text to speech, speech to text and speech to speech.
//!
//! Each of them comes in four forms on [`Client`](crate::Client):
//!
//! - `tts`, `stt` and `s2s` return once the server is done.
//! - `tts_stream`, `stt_stream` and `s2s_stream` hand over the output as it arrives.
//! - `tts_realtime`, `stt_realtime` and `s2s_realtime` leave both directions to you: send text
//!   or audio whenever it is available, and read what comes back. `split()` gives the two
//!   halves to different tasks.
//! - `tts_multiplex`, `stt_multiplex` and `s2s_multiplex` carry several requests, each with its
//!   own `client_req_id`.
//!
//! # Example
//!
//! ```no_run
//! use gradium::{Client, api::{TtsResponse, TtsSetup}};
//!
//! # async fn example() -> anyhow::Result<()> {
//! let client = Client::from_env(None, None)?;
//! let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
//! let connection = client.tts_realtime(setup).await?;
//! let (mut sender, mut receiver) = connection.split();
//! let send = async {
//!     sender.send_text("Hello,").await?;
//!     sender.send_text("world!").await?;
//!     sender.send_eos().await?;
//!     anyhow::Ok(())
//! };
//! let receive = async {
//!     while let Some(message) = receiver.next_message().await? {
//!         if let TtsResponse::Audio(audio) = message {
//!             println!("{} bytes", audio.raw_audio()?.len());
//!         }
//!     }
//!     anyhow::Ok(())
//! };
//! tokio::try_join!(send, receive)?;
//! # Ok(())
//! # }
//! ```

pub mod asr;
mod exchange;
pub mod s2s;
pub mod tts;
mod websocket;

pub use asr::*;
pub use s2s::*;
pub use tts::*;

use super::Seconds;
use crate::{Error, Result};
use futures_util::{Stream, StreamExt, stream, stream::BoxStream};

text! {
    /// The name of a predefined voice.
    VoiceName;
    /// A base64-encoded voice embedding.
    VoiceEmbedding;
    /// The server's ID of a speech request, for logs and support.
    RequestId;
    /// Your ID of a speech request. It tells apart the messages of the requests that share a
    /// connection.
    ClientReqId;
    /// The name of a model, such as `default`.
    ModelName;
    /// The model that a [`ModelName`] resolved to.
    ModelExt;
    StreamName;
    /// The data residency a session got, such as `pinned; zone=eu`, `best-effort; zone=us` or
    /// `none`.
    Residency;
    /// A JSON document, serialized.
    JsonEncoded;
    /// Base64-encoded audio.
    Base64Audio;
}

number! {
    Hertz(u32);
    /// A number of audio samples.
    Samples(u32);
    /// A number of model frames, of 80 ms each.
    Frames(f64);
    /// The index of an audio or text stream within a request.
    #[derive(Eq, Ord, Hash)]
    StreamId(u32);
    /// The code a WebSocket is closed with.
    #[derive(Eq)]
    CloseCode(i64);
}

coded! {
    /// The level of a server `log` message.
    LogLevel {
        Debug = "debug",
        Info = "info",
        Warning = "warning",
        Error = "error",
    }

    /// The code of a session notice.
    NoticeCode {
        LowCredits = "low_credits",
    }
}

/// A session notice.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct Notice {
    #[builder(into)]
    pub code: NoticeCode,
    #[builder(into)]
    pub message: String,
}

/// The answer to the setup of a speech request, on every endpoint.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct ReadyResponse {
    /// The model name being used
    #[builder(into)]
    pub model_name: ModelName,
    /// The model that `model_name` resolved to, when the server tells
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub model_ext: Option<ModelExt>,
    /// The sample rate of the output audio or, for speech-to-text, of the model
    #[builder(into)]
    pub sample_rate: Hertz,
    /// Audio frame size in samples
    #[builder(into)]
    pub frame_size: Samples,
    /// The delay of the model, for speech-to-text
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub delay_in_frames: Option<Frames>,
    /// Names of available audio streams
    #[serde(
        default,
        deserialize_with = "crate::api::null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[builder(
        default,
        with = |names: impl IntoIterator<Item = impl Into<StreamName>>| {
            names.into_iter().map(Into::into).collect()
        }
    )]
    pub audio_stream_names: Vec<StreamName>,
    /// Names of available text streams
    #[serde(
        default,
        deserialize_with = "crate::api::null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[builder(
        default,
        with = |names: impl IntoIterator<Item = impl Into<StreamName>>| {
            names.into_iter().map(Into::into).collect()
        }
    )]
    pub text_stream_names: Vec<StreamName>,
    /// The server's ID of the request
    #[builder(into)]
    pub request_id: RequestId,
    /// Data residency the session got, such as `pinned; zone=eu`,
    /// `best-effort; zone=us` or `none`, when the server tells
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub residency: Option<Residency>,
    /// Session notices
    #[serde(
        default,
        deserialize_with = "crate::api::null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[builder(default, with = FromIterator::from_iter)]
    pub notices: Vec<Notice>,
    /// Identifies the request on a multiplexed connection
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

impl Base64Audio {
    pub fn encode(audio: impl AsRef<[u8]>) -> Self {
        use base64::prelude::*;

        Self(BASE64_STANDARD.encode(audio))
    }

    /// Fails if the content is not valid base64.
    pub fn decode(&self) -> Result<Vec<u8>> {
        use base64::prelude::*;

        BASE64_STANDARD.decode(&self.0).map_err(Error::other)
    }
}

impl From<&serde_json::Value> for JsonEncoded {
    fn from(value: &serde_json::Value) -> Self {
        Self(value.to_string())
    }
}

/// Audio data sent from client to server for transcription.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub(crate) struct AudioRequest {
    /// Raw audio data bytes, base64 encoded.
    #[builder(into)]
    pub audio: Base64Audio,
    /// Client-supplied request identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// The request has no more input.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub(crate) struct EndOfStreamRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// Audio data response from the server.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct AudioResponse {
    /// Base64-encoded audio data
    #[builder(into)]
    pub audio: Base64Audio,
    /// Start time of this audio segment in seconds
    #[builder(into)]
    pub start_s: Seconds,
    /// End time of this audio segment in seconds
    #[builder(into)]
    pub stop_s: Seconds,
    /// Stream identifier, `0` when the server does not name one. In a
    /// `full-duplex-tts` session with `separate_output_streams`, the speaker.
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, into)]
    pub stream_id: StreamId,
    /// Optional client request ID for multiplexing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

impl AudioResponse {
    /// Decodes the base64-encoded audio data into raw bytes.
    ///
    /// # Returns
    ///
    /// The decoded audio data as a `Vec<u8>`
    ///
    /// # Errors
    ///
    /// Returns an error if the base64 decoding fails
    pub fn raw_audio(&self) -> Result<Vec<u8>> {
        self.audio.decode()
    }
}

/// A piece of text and where it sits in the synthesized audio.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct SpokenTextResponse {
    /// The text content
    #[builder(into)]
    pub text: String,
    /// Start time in seconds
    #[builder(into)]
    pub start_s: Seconds,
    /// End time in seconds
    #[builder(into)]
    pub stop_s: Seconds,
    /// Stream identifier, `0` when the server does not name one. In a
    /// `full-duplex-tts` session, the speaker.
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, into)]
    pub stream_id: StreamId,
    /// Optional client request ID for multiplexing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// A server log line meant for the user, such as a warning about the setup.
///
/// The server sends them if the setup asks for it with `log_level`.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct LogResponse {
    #[builder(into)]
    pub level: LogLevel,
    #[builder(into)]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// The request failed.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct ErrorResponse {
    #[builder(into)]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub code: Option<CloseCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// The request is complete.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct EndOfStreamResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// How many bytes of a recording go in one message.
const CHUNK_SIZE: usize = 1920;

/// Audio to transcribe or translate, in the input format of the setup: a whole recording, or
/// its chunks as they come.
///
/// # Example
///
/// ```
/// use futures_util::StreamExt;
/// use gradium::api::AudioInput;
///
/// let recording = AudioInput::from(vec![0u8; 48_000]);
/// // Such as a microphone.
/// let microphone = futures_util::stream::iter([vec![0u8; 3840], vec![0u8; 3840]]);
/// let live = AudioInput::from_stream(microphone.map(Ok));
/// ```
pub struct AudioInput(BoxStream<'static, anyhow::Result<Base64Audio>>);

impl AudioInput {
    /// Takes the chunks of an audio as they come. An error ends the request with that error.
    pub fn from_stream<T: AsRef<[u8]>>(
        chunks: impl Stream<Item = anyhow::Result<T>> + Send + 'static,
    ) -> Self {
        Self(chunks.map(|chunk| chunk.map(Base64Audio::encode)).boxed())
    }

    /// The messages of a request that starts with `setup`.
    fn into_requests<S: Send>(
        self,
        setup: S,
        client_req_id: Option<ClientReqId>,
        audio_request: fn(AudioRequest) -> S,
        end_request: fn(EndOfStreamRequest) -> S,
    ) -> impl Stream<Item = anyhow::Result<S>> + Send {
        let end = end_request(
            EndOfStreamRequest::builder().maybe_client_req_id(client_req_id.clone()).build(),
        );
        let chunks = self.0.map(move |audio| {
            let client_req_id = client_req_id.clone();
            audio.map(|audio| {
                audio_request(
                    AudioRequest::builder().audio(audio).maybe_client_req_id(client_req_id).build(),
                )
            })
        });
        one(setup).chain(chunks).chain(one(end))
    }
}

impl From<Vec<u8>> for AudioInput {
    fn from(audio: Vec<u8>) -> Self {
        let count = audio.len().div_ceil(CHUNK_SIZE);
        let chunk = move |index| {
            let start = index * CHUNK_SIZE;
            Ok(Base64Audio::encode(&audio[start..audio.len().min(start + CHUNK_SIZE)]))
        };
        Self(stream::iter((0..count).map(chunk)).boxed())
    }
}

impl From<&Vec<u8>> for AudioInput {
    fn from(audio: &Vec<u8>) -> Self {
        audio.clone().into()
    }
}

impl From<&[u8]> for AudioInput {
    fn from(audio: &[u8]) -> Self {
        audio.to_vec().into()
    }
}

impl<T: AsRef<[u8]>> FromIterator<T> for AudioInput {
    fn from_iter<I: IntoIterator<Item = T>>(chunks: I) -> Self {
        let chunks: Vec<_> = chunks.into_iter().map(Base64Audio::encode).map(Ok).collect();
        Self(stream::iter(chunks).boxed())
    }
}

impl std::fmt::Debug for AudioInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioInput").finish_non_exhaustive()
    }
}

fn one<T: Send>(item: T) -> impl Stream<Item = anyhow::Result<T>> + Send {
    stream::iter([Ok(item)])
}

/// A chunk of output audio, decoded.
#[derive(Debug, Clone, PartialEq, bon::Builder)]
pub struct AudioChunk {
    /// The audio bytes, in the output format of the request.
    #[builder(into)]
    pub audio: Vec<u8>,
    #[builder(into)]
    pub start_s: Seconds,
    #[builder(into)]
    pub stop_s: Seconds,
    /// The audio stream the chunk belongs to.
    #[builder(into)]
    pub stream_id: StreamId,
}

/// A piece of text and where it sits in the audio.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct TextWithTimestamps {
    #[builder(into)]
    pub text: String,
    #[builder(into)]
    pub start_s: Seconds,
    /// `None` for a piece of transcript whose end the server has not announced yet.
    #[builder(into)]
    pub stop_s: Option<Seconds>,
    /// The text stream the piece belongs to.
    #[builder(into)]
    pub stream_id: StreamId,
}

impl TryFrom<AudioResponse> for AudioChunk {
    type Error = Error;

    fn try_from(message: AudioResponse) -> Result<Self> {
        Ok(Self {
            audio: message.raw_audio()?,
            start_s: message.start_s,
            stop_s: message.stop_s,
            stream_id: message.stream_id,
        })
    }
}

impl From<&SpokenTextResponse> for TextWithTimestamps {
    fn from(message: &SpokenTextResponse) -> Self {
        Self {
            text: message.text.clone(),
            start_s: message.start_s,
            stop_s: Some(message.stop_s),
            stream_id: message.stream_id,
        }
    }
}

fn joined(pieces: &[TextWithTimestamps]) -> String {
    let texts: Vec<_> = pieces.iter().map(|piece| piece.text.as_str()).collect();
    texts.join(" ")
}
