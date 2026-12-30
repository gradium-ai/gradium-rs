//! Responses that stream one JSON document per line.

use crate::{Error, Result};

/// The body of a response, line by line.
#[derive(Debug)]
pub(crate) struct JsonLines {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl JsonLines {
    pub fn new(response: reqwest::Response) -> Self {
        Self { response, buffer: Vec::new() }
    }

    /// The next line that is not blank, or `None` at the end of the body.
    ///
    /// Cancelling it loses no line.
    pub async fn next_line(&mut self) -> Result<Option<String>> {
        loop {
            let line = if let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                self.buffer.drain(..=end).collect()
            } else if let Some(chunk) = self.response.chunk().await.map_err(Error::other)? {
                self.buffer.extend_from_slice(&chunk);
                continue;
            } else if self.buffer.is_empty() {
                return Ok(None);
            } else {
                std::mem::take(&mut self.buffer)
            };
            let line = String::from_utf8(line).map_err(Error::other)?;
            if !line.trim().is_empty() {
                return Ok(Some(line));
            }
        }
    }
}
