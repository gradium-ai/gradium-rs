//! Protocol definitions for Gradium API communication.
//!
//! This module contains the types and structures used for communicating with the
//! Gradium API via WebSocket connections.

/// Lowest level of server `log` messages a session asks for in its setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

/// Audio output format for TTS generation.
#[derive(Debug, Clone)]
pub enum AudioFormat {
    /// Raw PCM audio data
    Pcm,
    /// WAV file format
    Wav,
    /// Opus compressed audio
    Opus,
    Other(String),
}

impl<'de> serde::Deserialize<'de> for AudioFormat {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        let format = match s.as_str() {
            "pcm" => AudioFormat::Pcm,
            "wav" => AudioFormat::Wav,
            "opus" => AudioFormat::Opus,
            other => AudioFormat::Other(other.to_string()),
        };
        Ok(format)
    }
}

impl serde::Serialize for AudioFormat {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let s = match self {
            AudioFormat::Pcm => "pcm".to_string(),
            AudioFormat::Wav => "wav".to_string(),
            AudioFormat::Opus => "opus".to_string(),
            AudioFormat::Other(other) => other.clone(),
        };
        serializer.serialize_str(&s)
    }
}

/// Text-to-speech protocol types.
///
/// This module contains request and response types for the TTS WebSocket API.
pub mod tts {
    /// Configuration for initializing a TTS session.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Setup {
        /// The name of the TTS model to use (e.g., "default")
        pub model_name: String,
        /// Optional voice name to use
        pub voice: Option<String>,
        /// Optional voice ID for custom voices
        pub voice_id: Option<String>,
        /// Base64-encoded custom voice embedding, injected without voice lookup.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub voice_emb: Option<String>,
        /// Voice IDs for additional audio streams.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub additional_voice_ids: Vec<String>,
        /// Base64-encoded embeddings for additional audio streams.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub additional_voice_embs: Vec<String>,
        /// Time the server may spend retrying dispatch before setup fails.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub retry_for_s: Option<f64>,
        /// The desired audio output format
        pub output_format: super::AudioFormat,
        /// Optional pronunciation dictionary ID to customize word pronunciation
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pronunciation_id: Option<String>,
        /// Custom config for the TTS model in JSON format
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub json_config: Option<String>,
        /// Optional client request ID for multiplexing multiple requests over a single WebSocket
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
        /// When set to `false`, the server will NOT close the WebSocket after EndOfStream,
        /// allowing additional requests on the same connection (multiplexing).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub close_ws_on_eos: Option<bool>,
        /// Opt-in to server `log` messages (e.g. setup warnings): the lowest level
        /// wanted. Unset, the server sends none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub log_level: Option<super::LogLevel>,
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                model_name: "default".to_string(),
                voice: None,
                voice_id: None,
                voice_emb: None,
                additional_voice_ids: Vec::new(),
                additional_voice_embs: Vec::new(),
                retry_for_s: None,
                output_format: super::AudioFormat::Pcm,
                pronunciation_id: None,
                json_config: None,
                client_req_id: None,
                close_ws_on_eos: None,
                log_level: None,
            }
        }
    }

    impl Setup {
        /// Creates a new `Setup` instance with default values.
        pub fn new(voice_id: &str) -> Self {
            Self::default().with_voice_id(voice_id)
        }

        pub fn with_model_name(mut self, model_name: &str) -> Self {
            self.model_name = model_name.to_string();
            self
        }

        pub fn with_voice_id(mut self, voice_id: &str) -> Self {
            self.voice_id = Some(voice_id.to_string());
            self
        }

        /// Use a base64-encoded custom voice embedding.
        pub fn with_voice_emb(mut self, voice_emb: &str) -> Self {
            self.voice_emb = Some(voice_emb.to_owned());
            self
        }

        /// Add voice IDs for additional audio streams.
        pub fn with_additional_voice_ids(mut self, voice_ids: Vec<String>) -> Self {
            self.additional_voice_ids = voice_ids;
            self
        }

        /// Add base64-encoded embeddings for additional audio streams.
        pub fn with_additional_voice_embs(mut self, voice_embs: Vec<String>) -> Self {
            self.additional_voice_embs = voice_embs;
            self
        }

        /// Set the server's setup dispatch retry duration.
        pub fn with_retry_for_s(mut self, retry_for_s: f64) -> Self {
            self.retry_for_s = Some(retry_for_s);
            self
        }

        /// Set the desired audio output format.
        pub fn with_output_format(mut self, output_format: super::AudioFormat) -> Self {
            self.output_format = output_format;
            self
        }

        pub fn with_pronunciation_id(mut self, pronunciation_id: &str) -> Self {
            self.pronunciation_id = Some(pronunciation_id.to_string());
            self
        }

        pub fn with_json_config(mut self, json_config: &serde_json::Value) -> Self {
            self.json_config = Some(json_config.to_string());
            self
        }

        /// Sets the client request ID for multiplexing.
        pub fn with_client_req_id(mut self, client_req_id: &str) -> Self {
            self.client_req_id = Some(client_req_id.to_string());
            self
        }

        /// Sets close_ws_on_eos. When `false`, the server keeps the WebSocket open
        /// after EndOfStream, enabling multiplexing.
        pub fn with_close_ws_on_eos(mut self, close: bool) -> Self {
            self.close_ws_on_eos = Some(close);
            self
        }

        /// Asks the server for its `log` messages at `log_level` and above.
        pub fn with_log_level(mut self, log_level: super::LogLevel) -> Self {
            self.log_level = Some(log_level);
            self
        }
    }

    /// Text to be synthesized into speech.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Text {
        /// The text content to synthesize
        pub text: String,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Client-to-server request messages.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    #[allow(clippy::large_enum_variant, reason = "Preserve the public setup request constructor")]
    pub enum Request {
        /// Initialize the TTS session with configuration
        Setup(Setup),
        /// Send text to be synthesized
        Text(Text),
        /// Signal end of input stream
        EndOfStream {
            /// Optional client request ID for multiplexing
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
    }

    /// Server response indicating the session is ready.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Ready {
        /// The model name being used
        pub model_name: String,
        /// Audio sample rate in Hz
        pub sample_rate: u32,
        /// Audio frame size in samples
        pub frame_size: u32,
        /// Names of available audio streams
        pub audio_stream_names: Vec<String>,
        /// Names of available text streams
        pub text_stream_names: Vec<String>,
        /// Optional request ID for tracking
        pub request_id: String,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Audio data response from the server.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Audio {
        /// Base64-encoded audio data
        pub audio: String,
        /// Start time of this audio segment in seconds
        pub start_s: f64,
        /// End time of this audio segment in seconds
        pub stop_s: f64,
        /// Stream identifier
        pub stream_id: u32,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    impl Audio {
        /// Decodes the base64-encoded audio data into raw bytes.
        ///
        /// # Returns
        ///
        /// The decoded audio data as a `Vec<u8>`
        ///
        /// # Errors
        ///
        /// Returns an error if the base64 decoding fails
        pub fn raw_audio(&self) -> anyhow::Result<Vec<u8>> {
            use base64::prelude::*;

            Ok(base64::engine::general_purpose::STANDARD.decode(&self.audio)?)
        }
    }

    /// Text response with timing information.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct TextResponse {
        /// The text content
        pub text: String,
        /// Start time in seconds
        pub start_s: f64,
        /// End time in seconds
        pub stop_s: f64,
        /// Stream identifier
        pub stream_id: u32,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// A server log line meant for the user, e.g. a warning about the setup.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Log {
        /// "debug", "info", "warning" or "error".
        pub level: String,
        /// The message.
        pub message: String,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Server-to-client response messages.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Response {
        /// Session is ready for text input
        Ready(Ready),
        /// A server log line meant for the user, e.g. a setup warning
        Log(Log),
        /// Audio data chunk
        Audio(Audio),
        /// Text with timing information
        Text(TextResponse),
        /// Error occurred during processing
        Error {
            /// Error code
            code: Option<i64>,
            /// Error message
            message: String,
            /// Set when the request caused the error; see [`crate::ServerError`]
            #[serde(default, skip_serializing_if = "Option::is_none")]
            error_class: Option<String>,
            /// Optional client request ID for multiplexing
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// End of output stream
        EndOfStream {
            /// Optional client request ID for multiplexing
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// Audio generated before a flush boundary has been emitted.
        Flushed {
            /// Optional client request ID for multiplexing.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        NeedMoreText {
            /// Optional client request ID for multiplexing
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// A response type unsupported by this SDK version.
        #[serde(other)]
        Unknown,
    }
}

/// Speech-to-text protocol types.
///
/// This module contains request and response types for the STT (ASR) WebSocket API.
pub mod stt {
    /// Configuration for initializing an STT session.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Setup {
        /// The name of the STT model to use (e.g., "default")
        pub model_name: String,
        /// The desired audio input format (how the client will send audio)
        pub input_format: super::AudioFormat,
        /// Custom config for the STT model in JSON format
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub json_config: Option<String>,
        /// Stored keyword boost set to apply.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub keyword_boost_id: Option<String>,
        /// Client identifier forwarded with audio, flush and EOS.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
        /// Server dispatch retry window in seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub retry_for_s: Option<f64>,
        /// Whether the server closes the socket after EOS.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub close_ws_on_eos: Option<bool>,
        /// Opt-in to server `log` messages (e.g. setup warnings): the lowest level
        /// wanted. Unset, the server sends none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub log_level: Option<super::LogLevel>,
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                model_name: "default".to_string(),
                input_format: super::AudioFormat::Pcm,
                json_config: None,
                keyword_boost_id: None,
                client_req_id: None,
                retry_for_s: None,
                close_ws_on_eos: None,
                log_level: None,
            }
        }
    }

    impl Setup {
        /// Creates a new `Setup` instance with default values.
        pub fn new() -> Self {
            Self::default()
        }

        pub fn with_model_name(mut self, model_name: &str) -> Self {
            self.model_name = model_name.to_string();
            self
        }

        pub fn with_input_format(mut self, input_format: super::AudioFormat) -> Self {
            self.input_format = input_format;
            self
        }

        pub fn with_json_config(mut self, json_config: &serde_json::Value) -> Self {
            self.json_config = Some(json_config.to_string());
            self
        }
        /// Stored keyword boost set to apply.
        pub fn with_keyword_boost_id(mut self, keyword_boost_id: &str) -> Self {
            self.keyword_boost_id = Some(keyword_boost_id.to_string());
            self
        }

        /// Client identifier forwarded with audio, flush and EOS.
        pub fn with_client_req_id(mut self, client_req_id: &str) -> Self {
            self.client_req_id = Some(client_req_id.to_string());
            self
        }

        /// Server dispatch retry window in seconds.
        pub fn with_retry_for_s(mut self, retry_for_s: f64) -> Self {
            self.retry_for_s = Some(retry_for_s);
            self
        }

        /// Whether the server closes the socket after EOS.
        pub fn with_close_ws_on_eos(mut self, close_ws_on_eos: bool) -> Self {
            self.close_ws_on_eos = Some(close_ws_on_eos);
            self
        }

        /// Asks the server for its `log` messages at `log_level` and above.
        pub fn with_log_level(mut self, log_level: super::LogLevel) -> Self {
            self.log_level = Some(log_level);
            self
        }
    }

    /// Server response indicating the STT session is ready.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Ready {
        /// The model name being used
        pub model_name: String,
        /// Audio sample rate in Hz (expected input rate)
        pub sample_rate: u32,
        /// Audio frame size in samples (recommended chunk size)
        pub frame_size: u32,
        /// Delay in frames before transcription begins
        pub delay_in_frames: f64,
        /// Names of available text streams
        pub text_stream_names: Vec<String>,
        /// Request ID for tracking this session
        pub request_id: String,
        /// Identifies the logical request on a multiplexed connection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Audio data sent from client to server for transcription.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Audio {
        /// Raw audio data bytes, base64 encoded.
        pub audio: String,
        /// Client-supplied request identifier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Client-to-server request messages.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Request {
        /// Initialize the STT session with configuration
        Setup(Setup),
        /// Send audio data for transcription
        Audio(Audio),
        /// Finalize pending transcription without ending the stream.
        Flush {
            /// Identifier echoed by the flush acknowledgment.
            flush_id: i64,
            /// Client-supplied request identifier.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// Signal end of audio input stream
        EndOfStream {
            /// Client-supplied request identifier.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
    }

    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct VadPrediction {
        pub horizon_s: f64,
        pub inactivity_prob: f64,
    }

    /// Voice Activity Detection information.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Vad {
        /// Current step index
        pub step_idx: u64,
        /// Duration of this step in seconds
        pub step_duration_s: f64,
        /// Total duration processed in seconds
        pub total_duration_s: f64,
        pub vad: Vec<VadPrediction>,
        /// Identifies the logical request on a multiplexed connection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Transcribed text with timing information.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Text {
        /// The transcribed text content
        pub text: String,
        /// Start time of this text segment in seconds
        pub start_s: f64,
        /// Stream identifier
        pub stream_id: u32,
        /// Identifies the logical request on a multiplexed connection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Marks the end of a text segment with final timing.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct EndText {
        /// End time of the text segment in seconds
        pub stop_s: f64,
        /// Stream identifier
        pub stream_id: u32,
        /// Identifies the logical request on a multiplexed connection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// A server log line meant for the user, e.g. a warning about the setup.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    pub struct Log {
        /// "debug", "info", "warning" or "error".
        pub level: String,
        /// The message.
        pub message: String,
        /// Optional client request ID for multiplexing
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_req_id: Option<String>,
    }

    /// Server-to-client response messages.
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Response {
        /// Session is ready for audio input
        Ready(Ready),
        /// A server log line meant for the user, e.g. a setup warning
        Log(Log),
        /// Voice activity detection update
        #[serde(rename = "step")]
        Vad(Vad),
        /// Transcribed text segment
        Text(Text),
        /// End of a text segment with final timing
        EndText(EndText),
        /// Error occurred during processing
        Error {
            /// Error code
            code: i64,
            /// Error message
            message: String,
            /// Set when the request caused the error; see [`crate::ServerError`]
            #[serde(default, skip_serializing_if = "Option::is_none")]
            error_class: Option<String>,
            /// Identifies the logical request on a multiplexed connection.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// Pending transcription has been emitted.
        Flushed {
            /// Identifier from the flush request.
            flush_id: i64,
            /// Identifies the logical request on a multiplexed connection.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// End of output stream
        EndOfStream {
            /// Identifies the logical request on a multiplexed connection.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            client_req_id: Option<String>,
        },
        /// A response type unsupported by this SDK version.
        #[serde(other)]
        Unknown,
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CreditsResponse {
    pub remaining_credits: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UsageResponse {
    pub consumed_credits: i64,
    pub egress_audio_duration: f64,
    pub egress_messages: i64,
    pub egress_text_size: i64,
    pub ingress_audio_duration: f64,
    pub ingress_messages: i64,
    pub ingress_text_size: i64,
    pub sessions: i64,
}
