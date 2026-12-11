#![doc = include_str!("../README.md")]
pub mod client;
pub mod protocol;
pub mod stt;
pub mod tts;

pub use client::Client;
pub use stt::{SttMultiplexStream, SttResult, SttStream, stt, stt_stream};
pub use tts::{TtsMultiplexStream, TtsResult, TtsStream, tts, tts_stream};

/// An error the server reported for a session, which ends it.
///
/// Returned inside the [`anyhow::Error`] of a TTS or STT call: recover it with
/// `error.downcast_ref::<gradium::ServerError>()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerError {
    /// The close code the server gave, such as 1011.
    pub code: Option<i64>,
    /// The reason, meant for the user.
    pub message: String,
    /// Set when the request itself caused the error, such as
    /// `invalid_request` or `unknown_model`: sending it again as is fails the
    /// same way. `None` for a server-side failure.
    pub error_class: Option<String>,
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.code {
            Some(code) => write!(f, "error from server {code}: {}", self.message),
            None => write!(f, "error from server: {}", self.message),
        }
    }
}

impl std::error::Error for ServerError {}

/// Represents text with associated timing information.
///
/// This structure is returned as part of TTS and STT results to provide timing data
/// for the generated audio segments.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TextWithTimestamps {
    /// The text content.
    pub text: String,
    /// Start time in seconds.
    pub start_s: f64,
    /// Stop time in seconds.
    pub stop_s: f64,
}

/// Retrieves the Gradium API key from the `GRADIUM_API_KEY` environment variable.
///
/// # Returns
///
/// `Some(String)` if the environment variable is set, `None` otherwise.
///
/// # Example
///
/// ```no_run
/// let api_key = gradium::api_key_from_env().expect("GRADIUM_API_KEY not set");
/// ```
pub fn api_key_from_env() -> Option<String> {
    std::env::var("GRADIUM_API_KEY").ok()
}

/// Retrieves the Gradium base URL from the `GRADIUM_BASE_URL` environment variable.
///
/// # Returns
///
/// `Some(String)` if the environment variable is set, `None` otherwise.
///
/// # Example
///
/// ```no_run
/// let base_url = gradium::base_url_from_env();
/// ```
pub fn base_url_from_env() -> Option<String> {
    std::env::var("GRADIUM_BASE_URL").ok()
}

/// Writes a server `log` message to `tracing`, at the level the server gave it.
/// A level this crate does not know is logged as a warning.
pub(crate) fn log_server_message(level: &str, message: &str) {
    match level {
        "debug" => tracing::debug!("server log: {message}"),
        "info" => tracing::info!("server log: {message}"),
        "error" => tracing::error!("server log: {message}"),
        _ => tracing::warn!("server log: {message}"),
    }
}
