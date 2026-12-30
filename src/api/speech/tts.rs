//! `/speech/tts`: text to speech.

mod realtime;

pub use realtime::*;

use super::{
    AudioChunk, AudioResponse, ClientReqId, EndOfStreamRequest, EndOfStreamResponse, ErrorResponse,
    Hertz, JsonEncoded, LogLevel, LogResponse, ModelExt, ModelName, RequestId, Residency, Samples,
    SpokenTextResponse, StreamId, StreamName, TextWithTimestamps, VoiceEmbedding, VoiceName, one,
};
use crate::Client;
use crate::api::speech::exchange::Exchange;
use crate::api::speech::websocket::{Event, ServerMessage, connect};
use crate::api::{AudioFormat, PronunciationId, Seconds, VoiceId};
use anyhow::Result;
use futures_util::{Stream, StreamExt, stream, stream::BoxStream};
use std::collections::BTreeMap;

number! {
    /// The index of a speaker of a `full-duplex-tts` request.
    SpeakerIndex(u32);
}

pub(crate) const ENDPOINT: &str = "speech/tts";

/// Configuration for initializing a TTS session.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct TtsSetup {
    /// The name of the TTS model to use (e.g., "default")
    #[builder(default = "default", into)]
    pub model_name: ModelName,
    /// Optional voice name to use
    #[builder(into)]
    pub voice: Option<VoiceName>,
    /// Optional voice ID for custom voices
    #[builder(into)]
    pub voice_id: Option<VoiceId>,
    /// Base64-encoded custom voice embedding, injected without voice lookup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub voice_emb: Option<VoiceEmbedding>,
    /// Voice IDs of the second and third speakers, for the `full-duplex-tts`
    /// model. Single-voice models reject them. Tag each text with its speaker using
    /// [`TtsRealtime::send_speaker_text`](crate::api::TtsRealtime::send_speaker_text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[builder(
        default,
        with = |ids: impl IntoIterator<Item = impl Into<VoiceId>>| {
            ids.into_iter().map(Into::into).collect()
        }
    )]
    pub additional_voice_ids: Vec<VoiceId>,
    /// Base64-encoded embeddings for additional audio streams.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[builder(
        default,
        with = |embs: impl IntoIterator<Item = impl Into<VoiceEmbedding>>| {
            embs.into_iter().map(Into::into).collect()
        }
    )]
    pub additional_voice_embs: Vec<VoiceEmbedding>,
    /// Time the server may spend retrying dispatch before setup fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub retry_for_s: Option<Seconds>,
    /// The desired audio output format
    #[builder(default = AudioFormat::Pcm, into)]
    pub output_format: AudioFormat,
    /// Optional pronunciation dictionary ID to customize word pronunciation
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub pronunciation_id: Option<PronunciationId>,
    /// Custom config for the TTS model in JSON format
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub json_config: Option<JsonEncoded>,
    /// Optional client request ID for multiplexing multiple requests over a single WebSocket
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
    /// When set to `false`, the server will NOT close the WebSocket after EndOfStream,
    /// allowing additional requests on the same connection (multiplexing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_ws_on_eos: Option<bool>,
    /// Opt-in to server `log` messages (e.g. setup warnings): the lowest level
    /// wanted. Unset, the server sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub log_level: Option<LogLevel>,
}

/// Text to be synthesized into speech.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub(crate) struct TtsTextRequest {
    /// The text content to synthesize
    #[builder(into)]
    pub text: String,
    /// The speaker of this text, for the `full-duplex-tts` model: `0` for the
    /// setup's `voice_id`, then its `additional_voice_ids` in order. Unset, the
    /// server uses speaker `0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub speaker_id: Option<SpeakerIndex>,
    /// Optional client request ID for multiplexing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// What the client sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant, reason = "Sent once, then dropped")]
pub(crate) enum TtsRequest {
    /// Initialize the TTS session with configuration
    Setup(TtsSetup),
    /// Send text to be synthesized
    Text(TtsTextRequest),
    /// Signal end of input stream
    EndOfStream(EndOfStreamRequest),
}

/// Server response indicating the session is ready.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct TtsReadyResponse {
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

/// The audio before a `<flush>` tag has all been sent.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct TtsFlushedResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// The server waits for more text before it can go on.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct NeedMoreTextResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// What the server sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TtsResponse {
    /// Session is ready for text input
    Ready(TtsReadyResponse),
    /// A server log line meant for the user, e.g. a setup warning
    Log(LogResponse),
    /// Audio data chunk
    Audio(AudioResponse),
    /// Text with timing information
    Text(SpokenTextResponse),
    /// Error occurred during processing
    Error(ErrorResponse),
    /// End of output stream
    EndOfStream(EndOfStreamResponse),
    /// Audio generated before a flush boundary has been emitted.
    Flushed(TtsFlushedResponse),
    /// The server waits for more text before it can go on.
    NeedMoreText(NeedMoreTextResponse),
    /// A response type unsupported by this SDK version.
    #[serde(other)]
    Unknown,
}

impl ServerMessage for TtsResponse {
    type Ready = TtsReadyResponse;

    fn event(&self) -> Event<'_, TtsReadyResponse> {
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

/// Text to synthesize: a string, or the pieces of a text as they come.
///
/// The server joins consecutive pieces with a space: split a text on whitespace, never
/// inside a word.
///
/// # Example
///
/// ```
/// use futures_util::StreamExt;
/// use gradium::api::TextInput;
///
/// let whole = TextInput::from("Hello, world!");
/// let pieces: TextInput = ["Hello,", "world!"].into_iter().collect();
/// // Such as the answer of a language model.
/// let answer = futures_util::stream::iter(["Hello,", "world!"]);
/// let live = TextInput::from_stream(answer.map(Ok));
/// ```
pub struct TextInput(BoxStream<'static, Result<String>>);

impl TextInput {
    /// Takes the pieces of a text as they come. An error ends the request with that error.
    pub fn from_stream<T: Into<String>>(
        pieces: impl Stream<Item = Result<T>> + Send + 'static,
    ) -> Self {
        Self(pieces.map(|piece| piece.map(Into::into)).boxed())
    }

    fn into_requests(self, setup: TtsSetup) -> impl Stream<Item = Result<TtsRequest>> + Send {
        let client_req_id = setup.client_req_id.clone();
        let end = TtsRequest::EndOfStream(
            EndOfStreamRequest::builder().maybe_client_req_id(client_req_id.clone()).build(),
        );
        let texts = self.0.map(move |text| {
            let client_req_id = client_req_id.clone();
            text.map(|text| {
                TtsRequest::Text(
                    TtsTextRequest::builder().text(text).maybe_client_req_id(client_req_id).build(),
                )
            })
        });
        one(TtsRequest::Setup(setup)).chain(texts).chain(one(end))
    }
}

impl From<String> for TextInput {
    fn from(text: String) -> Self {
        Self(one(text).boxed())
    }
}

impl From<&String> for TextInput {
    fn from(text: &String) -> Self {
        text.clone().into()
    }
}

impl From<&str> for TextInput {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl<T: Into<String>> FromIterator<T> for TextInput {
    fn from_iter<I: IntoIterator<Item = T>>(pieces: I) -> Self {
        let pieces: Vec<String> = pieces.into_iter().map(Into::into).collect();
        Self(stream::iter(pieces.into_iter().map(Ok)).boxed())
    }
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextInput").finish_non_exhaustive()
    }
}

/// The output of a text-to-speech request, as it arrives.
///
/// The text is sent in the background. Dropping the stream abandons the request.
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, api::TtsSetup};
///
/// # async fn example() -> anyhow::Result<()> {
/// let client = Client::from_env(None, None)?;
/// let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
/// let mut stream = client.tts_stream(setup, "Hello!").await?;
/// while let Some(chunk) = stream.next_audio().await? {
///     println!("{} bytes at {} s", chunk.audio.len(), chunk.start_s);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct TtsStream {
    exchange: Exchange<TtsRequest, TtsResponse>,
    ready: TtsReadyResponse,
    text_with_timestamps: Vec<TextWithTimestamps>,
}

impl TtsStream {
    async fn start(client: &Client, setup: TtsSetup, text: TextInput) -> Result<Self> {
        let connection = connect(client, ENDPOINT).await?;
        let (exchange, ready) = Exchange::start(connection, text.into_requests(setup)).await?;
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
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        let message = self.exchange.next_message().await?;
        if let Some(TtsResponse::Text(text)) = &message {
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
            if let TtsResponse::Audio(chunk) = message {
                return Ok(Some(chunk.try_into()?));
            }
        }
        Ok(None)
    }

    /// The pieces of text synthesized so far, with their place in the audio.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }

    /// The sample rate of the output audio.
    pub fn sample_rate(&self) -> Hertz {
        self.ready.sample_rate
    }

    /// The size of an audio frame.
    pub fn frame_size(&self) -> Samples {
        self.ready.frame_size
    }

    pub fn audio_stream_names(&self) -> &[StreamName] {
        &self.ready.audio_stream_names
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
    async fn collect(mut self) -> Result<TtsResult> {
        let mut audio = BTreeMap::<StreamId, Vec<u8>>::new();
        while let Some(chunk) = self.next_audio().await? {
            audio.entry(chunk.stream_id).or_default().extend(chunk.audio);
        }
        let names = &self.ready.audio_stream_names;
        let audio_streams = audio
            .into_iter()
            .map(|(stream_id, data)| TtsAudioStream {
                stream_id,
                name: names.get(stream_id.0 as usize).cloned(),
                data,
            })
            .collect();
        Ok(TtsResult {
            audio_streams,
            request_id: self.ready.request_id,
            sample_rate: self.ready.sample_rate,
            text_with_timestamps: self.text_with_timestamps,
        })
    }
}

/// The whole output of a text-to-speech request.
#[derive(Debug, Clone, bon::Builder)]
pub struct TtsResult {
    #[builder(with = FromIterator::from_iter)]
    audio_streams: Vec<TtsAudioStream>,
    #[builder(into)]
    request_id: RequestId,
    #[builder(into)]
    sample_rate: Hertz,
    #[builder(with = FromIterator::from_iter)]
    text_with_timestamps: Vec<TextWithTimestamps>,
}

/// The audio of one stream of a request.
#[derive(Debug, Clone, PartialEq, bon::Builder)]
pub struct TtsAudioStream {
    #[builder(into)]
    pub stream_id: StreamId,
    /// The name that the server gave the stream, if it did.
    #[builder(into)]
    pub name: Option<StreamName>,
    /// The audio bytes of this stream only, in the output format of the request.
    #[builder(into)]
    pub data: Vec<u8>,
}

impl TtsResult {
    /// The audio, in the output format of the request.
    ///
    /// If there are several streams, it is the first one: see
    /// [`audio_streams`](Self::audio_streams).
    pub fn raw_data(&self) -> &[u8] {
        self.audio_streams.first().map_or(&[], |stream| stream.data.as_slice())
    }

    /// The audio of each stream, in the order of their IDs.
    pub fn audio_streams(&self) -> &[TtsAudioStream] {
        &self.audio_streams
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn sample_rate(&self) -> Hertz {
        self.sample_rate
    }

    /// The pieces of text synthesized, with their place in the audio.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }
}

/// Text to speech.
impl Client {
    /// Synthesizes a text, and returns once the audio is complete.
    ///
    /// # Arguments
    ///
    /// * `setup` - The voice, the model and the output format
    /// * `text` - A string, or another [`TextInput`]
    pub async fn tts(&self, setup: TtsSetup, text: impl Into<TextInput>) -> Result<TtsResult> {
        self.tts_stream(setup, text).await?.collect().await
    }

    /// Synthesizes a text, and hands over the audio as it arrives.
    ///
    /// # Arguments
    ///
    /// * `setup` - The voice, the model and the output format
    /// * `text` - A string, or another [`TextInput`], such as the pieces of a text as they
    ///   come
    pub async fn tts_stream(
        &self,
        setup: TtsSetup,
        text: impl Into<TextInput>,
    ) -> Result<TtsStream> {
        TtsStream::start(self, setup, text.into()).await
    }

    /// Opens a text-to-speech connection for one request, that you feed yourself.
    pub async fn tts_realtime(&self, setup: TtsSetup) -> Result<TtsRealtime> {
        TtsRealtime::start(self, setup).await
    }

    /// Opens a text-to-speech connection for several requests.
    pub async fn tts_multiplex(&self) -> Result<TtsMultiplexStream> {
        TtsMultiplexStream::connect(self).await
    }
}
