//! One speech request on its own WebSocket.
//!
//! A background task sends the input while the caller reads the output, so that the server
//! can answer while it is still being fed.

use super::ReadyResponse;
use super::websocket::{
    self, Event, NORMAL_CLOSURE, ServerMessage, WebSocketReceiver, WebSocketSender, as_ready,
    log_server_message, server_error,
};
use anyhow::{Context, Result};
use futures_util::{Stream, StreamExt};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::Mutex,
    task::{JoinError, JoinHandle},
};

/// Why the input stopped before its end.
#[derive(Debug)]
enum SendError {
    /// The input itself failed. The server would wait for the rest forever.
    Input(anyhow::Error),
    /// The connection refused a message. The server usually says why before it closes, in
    /// an `error` message that is still to be read.
    Connection(anyhow::Error),
}

/// The task that sends the input. Dropping it stops the task.
#[derive(Debug)]
struct Sending(JoinHandle<Result<(), SendError>>);

impl Drop for Sending {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug)]
enum Input {
    Sending(Sending),
    Sent,
    Refused(anyhow::Error),
}

impl Input {
    /// The state after the task that sends the input has stopped.
    ///
    /// # Errors
    ///
    /// Fails if the input did.
    fn after(outcome: Result<Result<(), SendError>, JoinError>) -> Result<Self> {
        match outcome.context("the task that sends the input failed")? {
            Ok(()) => Ok(Self::Sent),
            Err(SendError::Connection(error)) => Ok(Self::Refused(error)),
            Err(SendError::Input(error)) => Err(error.context("cannot read the input")),
        }
    }
}

/// A request in progress: its connection and the task that feeds it.
#[derive(Debug)]
pub(crate) struct Exchange<S, R> {
    sender: Arc<Mutex<WebSocketSender<S>>>,
    receiver: WebSocketReceiver<R>,
    input: Input,
    /// Whether the output has ended, one way or another.
    ended: bool,
}

impl<S, R> Exchange<S, R>
where
    S: serde::Serialize + Send + Sync + 'static,
    R: ServerMessage,
{
    /// Starts to send `requests`, the setup first, and waits for the answer to the setup.
    pub async fn start(
        (sender, receiver): (WebSocketSender<S>, WebSocketReceiver<R>),
        requests: impl Stream<Item = Result<S>> + Send + 'static,
    ) -> Result<(Self, ReadyResponse)> {
        let sender = Arc::new(Mutex::new(sender));
        let task = tokio::spawn(send_all(sender.clone(), requests));
        let input = Input::Sending(Sending(task));
        let mut exchange = Self { sender, receiver, input, ended: false };
        loop {
            let message = exchange.receive().await?.ok_or_else(|| exchange.closed_early())?;
            if let Some(ready) = as_ready(&message)? {
                return Ok((exchange, ready));
            }
        }
    }

    /// The next message, or `None` after the last one. Server logs go to `tracing`.
    pub async fn next_message(&mut self) -> Result<Option<R>> {
        while !self.ended {
            let message = match self.receive().await {
                Ok(message) => message,
                Err(error) => {
                    self.abandon();
                    return Err(error);
                }
            };
            let Some(message) = message else {
                // A server that took the whole input and closes cleanly has said all it had
                // to say. Otherwise the output is cut short.
                let normal = self.receiver.close_code() == Some(NORMAL_CLOSURE);
                let result = match self.has_sent_everything().await {
                    Ok(sent) if sent && normal => Ok(None),
                    Ok(_) => Err(self.closed_early()),
                    Err(error) => Err(error),
                };
                self.abandon();
                return result;
            };
            match message.event() {
                Event::Log(log) => log_server_message(log),
                Event::Error(error) => {
                    let error = server_error(error);
                    self.abandon();
                    return Err(error);
                }
                Event::EndOfStream => {
                    let error = match self.has_sent_everything().await {
                        Ok(true) => None,
                        Ok(false) => Some(self.ended_early()),
                        Err(error) => Some(error),
                    };
                    self.abandon();
                    if let Some(error) = error {
                        return Err(error);
                    }
                    websocket::close(&mut *self.sender.lock().await, &mut self.receiver).await;
                }
                Event::Ready(_) | Event::Unknown | Event::Output => return Ok(Some(message)),
            }
        }
        Ok(None)
    }

    /// The next message of any kind, or `None` once the connection is closed.
    async fn receive(&mut self) -> Result<Option<R>> {
        loop {
            let Input::Sending(task) = &mut self.input else {
                return self.receiver.receive().await;
            };
            let outcome = tokio::select! {
                biased;
                message = self.receiver.receive() => return message,
                outcome = &mut task.0 => outcome,
            };
            self.input = Input::after(outcome)?;
        }
    }

    /// # Errors
    ///
    /// Fails if the input did.
    async fn has_sent_everything(&mut self) -> Result<bool> {
        if let Input::Sending(task) = &mut self.input {
            // The server may have answered the last message before the task got to its end.
            let end = tokio::time::timeout(Duration::from_millis(100), &mut task.0).await;
            if let Ok(outcome) = end {
                self.input = Input::after(outcome)?;
            }
        }
        Ok(matches!(self.input, Input::Sent))
    }

    fn closed_early(&mut self) -> anyhow::Error {
        let reason = match self.receiver.close_code() {
            Some(code) => format!("connection closed by server before the end, with code {code}"),
            None => "connection closed by server before the end".to_string(),
        };
        self.cut_short(reason)
    }

    fn ended_early(&mut self) -> anyhow::Error {
        self.cut_short("the server ended the output before it got the whole input".to_string())
    }

    /// An error for `reason`, with why the connection refused the input if it did.
    fn cut_short(&mut self, reason: String) -> anyhow::Error {
        match std::mem::replace(&mut self.input, Input::Sent) {
            Input::Refused(error) => error.context(reason),
            Input::Sending(_) | Input::Sent => anyhow::anyhow!(reason),
        }
    }

    /// Reads no more, and stops sending.
    fn abandon(&mut self) {
        self.ended = true;
        self.input = Input::Sent;
    }
}

async fn send_all<S: serde::Serialize>(
    sender: Arc<Mutex<WebSocketSender<S>>>,
    requests: impl Stream<Item = Result<S>>,
) -> Result<(), SendError> {
    let mut requests = std::pin::pin!(requests);
    while let Some(request) = requests.next().await {
        let request = request.map_err(SendError::Input)?;
        sender.lock().await.send(&request).await.map_err(SendError::Connection)?;
    }
    Ok(())
}
