//! What the methods of this crate fail with.

use crate::api::CloseCode;
use reqwest::StatusCode;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a method of this crate failed.
///
/// # Example
///
/// ```no_run
/// use gradium::{Client, Error};
///
/// # async fn example(client: Client) -> anyhow::Result<()> {
/// match client.get_voice("voice-id").await {
///     Ok(voice) => println!("{}", voice.name),
///     Err(Error::Http { status, .. }) if status == 404 => println!("no such voice"),
///     Err(error) => return Err(error.into()),
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The server refused an HTTP request, or to open a WebSocket.
    Http {
        status: StatusCode,
        /// The reason, when the server gave one.
        detail: Option<String>,
    },
    /// The server accepted a request, then ended it with an error message.
    Server { code: Option<CloseCode>, message: String },
    /// Anything else, such as a failed connection, an invalid response or an input that
    /// cannot be read.
    Other(anyhow::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http { status, detail: Some(detail) } => {
                write!(f, "error from server {status}: {detail}")
            }
            Self::Http { status, detail: None } => write!(f, "error from server {status}"),
            Self::Server { code: Some(code), message } => {
                write!(f, "error from server {code}: {message}")
            }
            Self::Server { code: None, message } => write!(f, "error from server: {message}"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // The error itself is what `Display` shows.
            Self::Other(error) => error.source(),
            Self::Http { .. } | Self::Server { .. } => None,
        }
    }
}

impl Error {
    pub(crate) fn other(error: impl Into<anyhow::Error>) -> Self {
        Self::Other(error.into())
    }
}

impl From<anyhow::Error> for Error {
    fn from(error: anyhow::Error) -> Self {
        // An `Error` under a context is the cause of another failure, not this one.
        if error.chain().next().is_some_and(|error| error.is::<Self>()) {
            error.downcast().unwrap_or_else(Self::Other)
        } else {
            Self::Other(error)
        }
    }
}

/// Returns an [`Error::Other`] with a message.
macro_rules! bail {
    ($($message:tt)*) => {
        return Err($crate::Error::Other(anyhow::anyhow!($($message)*)))
    };
}

#[cfg(test)]
mod tests {
    use super::Error;
    use anyhow::Context;

    fn server_error() -> Error {
        Error::Server { code: None, message: "no".to_string() }
    }

    #[test]
    fn an_error_keeps_its_kind_through_anyhow() {
        let error = Error::from(anyhow::Error::from(server_error()));
        assert!(matches!(error, Error::Server { .. }), "{error:?}");
    }

    #[test]
    fn the_cause_of_another_failure_is_not_that_failure() {
        let failure = Err::<(), _>(server_error()).context("cannot read the input").unwrap_err();
        let error = Error::from(failure);
        assert!(matches!(error, Error::Other(_)), "{error:?}");
        assert_eq!(
            format!("{:#}", anyhow::Error::from(error)),
            "cannot read the input: error from server: no"
        );
    }
}
