//! `/speech/asr`: speech to text.

mod realtime;

pub use realtime::*;

use super::{
    AudioInput, AudioRequest, ClientReqId, EndOfStreamRequest, EndOfStreamResponse, ErrorResponse,
    Hertz, JsonEncoded, LogLevel, LogResponse, ModelName, RequestId, Residency, Samples, StreamId,
    StreamName, TextWithTimestamps, joined,
};
use crate::Client;
use crate::api::speech::exchange::Exchange;
use crate::api::speech::websocket::{Event, ServerMessage, connect};
use crate::api::{AudioFormat, Seconds};
use anyhow::Result;

text! {
    /// The ID of a stored keyword boost set.
    KeywordBoostId;
}

number! {
    /// Your ID of a flush, which the server repeats once it is done.
    #[derive(Eq)]
    FlushId(i64);
    StepIndex(u64);
    /// A number of model frames, of 80 ms each.
    Frames(f64);
    /// From 0 to 1.
    Probability(f64);
}

pub(crate) const ENDPOINT: &str = "speech/asr";

/// Configuration for initializing an STT session.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct SttSetup {
    /// The name of the STT model to use (e.g., "default")
    #[builder(default = "default", into)]
    pub model_name: ModelName,
    /// The desired audio input format (how the client will send audio)
    #[builder(default = AudioFormat::Pcm, into)]
    pub input_format: AudioFormat,
    /// Custom config for the STT model in JSON format
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub json_config: Option<JsonEncoded>,
    /// Stored keyword boost set to apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub keyword_boost_id: Option<KeywordBoostId>,
    /// Client identifier forwarded with audio, flush and EOS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
    /// Server dispatch retry window in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub retry_for_s: Option<Seconds>,
    /// Whether the server closes the socket after EOS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_ws_on_eos: Option<bool>,
    /// Opt-in to server `log` messages (e.g. setup warnings): the lowest level
    /// wanted. Unset, the server sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub log_level: Option<LogLevel>,
}

/// Server response indicating the STT session is ready.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct SttReadyResponse {
    /// The model name being used
    #[builder(into)]
    pub model_name: ModelName,
    /// Audio sample rate in Hz (expected input rate)
    #[builder(into)]
    pub sample_rate: Hertz,
    /// Audio frame size in samples (recommended chunk size)
    #[builder(into)]
    pub frame_size: Samples,
    /// Delay in frames before transcription begins
    #[builder(into)]
    pub delay_in_frames: Frames,
    /// Names of available text streams
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(
        default,
        with = |names: impl IntoIterator<Item = impl Into<StreamName>>| {
            names.into_iter().map(Into::into).collect()
        }
    )]
    pub text_stream_names: Vec<StreamName>,
    /// SttRequest ID for tracking this session
    #[builder(into)]
    pub request_id: RequestId,
    /// Data residency the session got, such as `pinned; zone=eu`,
    /// `best-effort; zone=us` or `none`, when the server tells
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub residency: Option<Residency>,
    /// Identifies the logical request on a multiplexed connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// Asks the server to transcribe the audio it has buffered.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub(crate) struct FlushRequest {
    #[builder(into)]
    pub flush_id: FlushId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// What the client sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum SttRequest {
    /// Initialize the STT session with configuration
    Setup(SttSetup),
    /// Send audio data for transcription
    Audio(AudioRequest),
    /// Finalize pending transcription without ending the stream.
    Flush(FlushRequest),
    /// Signal end of audio input stream
    EndOfStream(EndOfStreamRequest),
}

#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct VadPrediction {
    #[builder(into)]
    pub horizon_s: Seconds,
    #[builder(into)]
    pub inactivity_prob: Probability,
}

/// Voice Activity Detection information.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct StepResponse {
    /// Current step index
    #[builder(into)]
    pub step_idx: StepIndex,
    /// Duration of this step in seconds
    #[builder(into)]
    pub step_duration_s: Seconds,
    /// Total duration processed in seconds
    #[builder(into)]
    pub total_duration_s: Seconds,
    #[builder(with = FromIterator::from_iter)]
    pub vad: Vec<VadPrediction>,
    /// Identifies the logical request on a multiplexed connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// Transcribed text with timing information.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct SttTextResponse {
    /// The transcribed text content
    #[builder(into)]
    pub text: String,
    /// Start time of this text segment in seconds
    #[builder(into)]
    pub start_s: Seconds,
    /// Stream identifier, `0` when the server does not name one
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, into)]
    pub stream_id: StreamId,
    /// Identifies the logical request on a multiplexed connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// Marks the end of a text segment with final timing.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct EndTextResponse {
    /// End time of the text segment in seconds
    #[builder(into)]
    pub stop_s: Seconds,
    /// Stream identifier, `0` when the server does not name one
    #[serde(default, deserialize_with = "crate::api::null_as_default")]
    #[builder(default, into)]
    pub stream_id: StreamId,
    /// Identifies the logical request on a multiplexed connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// The audio before the flush of the same ID is transcribed.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Serialize, serde::Deserialize)]
pub struct SttFlushedResponse {
    #[builder(into)]
    pub flush_id: FlushId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[builder(into)]
    pub client_req_id: Option<ClientReqId>,
}

/// What the server sends.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SttResponse {
    /// Session is ready for audio input
    Ready(SttReadyResponse),
    /// A server log line meant for the user, e.g. a setup warning
    Log(LogResponse),
    /// Voice activity detection update
    #[serde(alias = "vad")]
    Step(StepResponse),
    /// Transcribed text segment
    Text(SttTextResponse),
    /// End of a text segment with final timing
    EndText(EndTextResponse),
    /// Error occurred during processing
    Error(ErrorResponse),
    /// Pending transcription has been emitted.
    Flushed(SttFlushedResponse),
    /// End of output stream
    EndOfStream(EndOfStreamResponse),
    /// A response type unsupported by this SDK version.
    #[serde(other)]
    Unknown,
}

impl ServerMessage for SttResponse {
    type Ready = SttReadyResponse;

    fn event(&self) -> Event<'_, SttReadyResponse> {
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

/// The output of a speech-to-text request, as it arrives.
///
/// The audio is sent in the background. Dropping the stream abandons the request.
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, api::{AudioInput, SttSetup}};
///
/// # async fn example(microphone: AudioInput) -> anyhow::Result<()> {
/// let client = Client::from_env(None, None)?;
/// let setup = SttSetup::builder().build();
/// let mut stream = client.stt_stream(setup, microphone).await?;
/// while let Some(piece) = stream.next_text().await? {
///     println!("[{:.2} s] {}", piece.start_s, piece.text);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct SttStream {
    exchange: Exchange<SttRequest, SttResponse>,
    ready: SttReadyResponse,
    text_with_timestamps: Vec<TextWithTimestamps>,
}

impl SttStream {
    async fn start(client: &Client, setup: SttSetup, audio: AudioInput) -> Result<Self> {
        let connection = connect(client, ENDPOINT).await?;
        let client_req_id = setup.client_req_id.clone();
        let requests = audio.into_requests(
            SttRequest::Setup(setup),
            client_req_id,
            SttRequest::Audio,
            SttRequest::EndOfStream,
        );
        let (exchange, ready) = Exchange::start(connection, requests).await?;
        Ok(Self { exchange, ready, text_with_timestamps: Vec::new() })
    }

    /// Waits for the next message: text, the end of a piece of text, a voice activity step,
    /// or another one. Returns `None` after the last one.
    ///
    /// The server's `log` messages go to `tracing`.
    ///
    /// # Errors
    ///
    /// Fails if the server ends the request with an error, if the connection drops before
    /// the end, or if the input fails.
    pub async fn next_message(&mut self) -> Result<Option<SttResponse>> {
        let message = self.exchange.next_message().await?;
        match &message {
            Some(SttResponse::Text(text)) => self.text_with_timestamps.push(TextWithTimestamps {
                text: text.text.clone(),
                start_s: text.start_s,
                stop_s: None,
                stream_id: text.stream_id,
            }),
            Some(SttResponse::EndText(end)) => {
                let mut pieces = self.text_with_timestamps.iter_mut().rev();
                if let Some(piece) = pieces.find(|piece| piece.stream_id == end.stream_id) {
                    piece.stop_s.get_or_insert(end.stop_s);
                }
            }
            _ => {}
        }
        Ok(message)
    }

    /// Waits for the next piece of transcript. Returns `None` after the last one.
    ///
    /// A piece comes as soon as it is known, before its end is: its `stop_s` is `None`. The
    /// pieces in [`text_with_timestamps`](Self::text_with_timestamps) get theirs. It fails
    /// like [`next_message`](Self::next_message).
    pub async fn next_text(&mut self) -> Result<Option<TextWithTimestamps>> {
        while let Some(message) = self.next_message().await? {
            if matches!(message, SttResponse::Text(_)) {
                return Ok(self.text_with_timestamps.last().cloned());
            }
        }
        Ok(None)
    }

    /// The pieces of transcript received so far.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }

    /// The sample rate of the model. The input is resampled to it.
    pub fn sample_rate(&self) -> Hertz {
        self.ready.sample_rate
    }

    /// The size of a model frame.
    pub fn frame_size(&self) -> Samples {
        self.ready.frame_size
    }

    /// The delay of the model.
    pub fn delay_in_frames(&self) -> Frames {
        self.ready.delay_in_frames
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.ready.request_id
    }

    /// The data residency the request got, when the server tells.
    pub fn residency(&self) -> Option<&Residency> {
        self.ready.residency.as_ref()
    }

    /// Reads the stream to its end.
    async fn collect(mut self) -> Result<SttResult> {
        while self.next_message().await?.is_some() {}
        Ok(SttResult {
            request_id: self.ready.request_id,
            sample_rate: self.ready.sample_rate,
            text_with_timestamps: self.text_with_timestamps,
        })
    }
}

/// The whole output of a speech-to-text request.
#[derive(Debug, Clone, bon::Builder)]
pub struct SttResult {
    #[builder(into)]
    request_id: RequestId,
    #[builder(into)]
    sample_rate: Hertz,
    #[builder(with = FromIterator::from_iter)]
    text_with_timestamps: Vec<TextWithTimestamps>,
}

impl SttResult {
    /// The transcript, its pieces joined by spaces.
    pub fn text(&self) -> String {
        joined(&self.text_with_timestamps)
    }

    /// The pieces of the transcript, with their place in the audio.
    pub fn text_with_timestamps(&self) -> &[TextWithTimestamps] {
        &self.text_with_timestamps
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    /// The sample rate of the model.
    pub fn sample_rate(&self) -> Hertz {
        self.sample_rate
    }
}

/// Speech to text.
impl Client {
    /// Transcribes an audio, and returns once the transcript is complete.
    ///
    /// # Arguments
    ///
    /// * `setup` - The model, the input format and the language
    /// * `audio` - The bytes of a recording, or another [`AudioInput`]
    pub async fn stt(&self, setup: SttSetup, audio: impl Into<AudioInput>) -> Result<SttResult> {
        self.stt_stream(setup, audio).await?.collect().await
    }

    /// Transcribes an audio, and hands over the transcript as it arrives.
    ///
    /// # Arguments
    ///
    /// * `setup` - The model, the input format and the language
    /// * `audio` - The bytes of a recording, or another [`AudioInput`], such as the chunks of
    ///   a microphone as they come
    pub async fn stt_stream(
        &self,
        setup: SttSetup,
        audio: impl Into<AudioInput>,
    ) -> Result<SttStream> {
        SttStream::start(self, setup, audio.into()).await
    }

    /// Opens a speech-to-text connection for one request, that you feed yourself.
    pub async fn stt_realtime(&self, setup: SttSetup) -> Result<SttRealtime> {
        SttRealtime::start(self, setup).await
    }

    /// Opens a speech-to-text connection for several requests.
    pub async fn stt_multiplex(&self) -> Result<SttMultiplexStream> {
        SttMultiplexStream::connect(self).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_round_trip_with_optional_correlation() {
        for request in [
            json!({"type":"audio", "audio":"AQI="}),
            json!({"type":"flush", "flush_id":42}),
            json!({"type":"end_of_stream"}),
        ] {
            for client_req_id in [None, Some("request")] {
                let mut expected = request.clone();
                if let Some(client_req_id) = client_req_id {
                    expected["client_req_id"] = json!(client_req_id);
                }
                let parsed: SttRequest = serde_json::from_value(expected.clone()).unwrap();
                let actual = match &parsed {
                    SttRequest::Audio(audio) => &audio.client_req_id,
                    SttRequest::Flush(flush) => &flush.client_req_id,
                    SttRequest::EndOfStream(end) => &end.client_req_id,
                    SttRequest::Setup(_) => panic!("unexpected setup"),
                };
                assert_eq!(*actual, client_req_id.map(ClientReqId::from));
                assert_eq!(serde_json::to_value(parsed).unwrap(), expected);
            }
        }
    }
}
