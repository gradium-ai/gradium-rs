//! WebSockets that carry JSON messages.

use super::{ClientReqId, CloseCode, ErrorResponse, LogLevel, LogResponse, Notice, ReadyResponse};
use crate::Client;
use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt, stream::SplitSink, stream::SplitStream};
use std::{marker::PhantomData, time::Duration};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Error, Message, protocol::CloseFrame, protocol::frame::coding},
};

/// How long to wait for the server to complete the close handshake.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) const NORMAL_CLOSURE: CloseCode = CloseCode(1000);

type WebSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// What a server message is, whichever endpoint it comes from.
pub(crate) enum Event<'a> {
    Ready(&'a ReadyResponse),
    Log(&'a LogResponse),
    Error(&'a ErrorResponse),
    EndOfStream,
    Unknown,
    Output,
}

pub(crate) trait ServerMessage: serde::de::DeserializeOwned + std::fmt::Debug {
    fn event(&self) -> Event<'_>;
}

/// The half of a WebSocket that sends messages of type `M`.
#[derive(Debug)]
pub(crate) struct WebSocketSender<M> {
    sink: SplitSink<WebSocket, Message>,
    message: PhantomData<fn(M)>,
}

/// The half of a WebSocket that receives messages of type `M`.
#[derive(Debug)]
pub(crate) struct WebSocketReceiver<M> {
    stream: SplitStream<WebSocket>,
    close_code: Option<CloseCode>,
    message: PhantomData<fn() -> M>,
}

/// Opens a connection to a speech endpoint.
pub(crate) async fn connect<S, R>(
    client: &Client,
    endpoint: &str,
) -> Result<(WebSocketSender<S>, WebSocketReceiver<R>)> {
    Ok(split(client.open_websocket(endpoint).await?))
}

fn split<S, R>(socket: WebSocket) -> (WebSocketSender<S>, WebSocketReceiver<R>) {
    let (sink, stream) = socket.split();
    (
        WebSocketSender { sink, message: PhantomData },
        WebSocketReceiver { stream, close_code: None, message: PhantomData },
    )
}

impl<M: serde::Serialize> WebSocketSender<M> {
    pub async fn send(&mut self, message: &M) -> Result<()> {
        let message = serde_json::to_string(message)?;
        Ok(self.sink.send(Message::Text(message.into())).await?)
    }
}

impl<M: ServerMessage> WebSocketReceiver<M> {
    /// The next message, or `None` once the connection is closed without a failure.
    ///
    /// Cancelling it loses no message.
    pub async fn next_message(&mut self) -> Result<Option<M>> {
        let message = self.receive().await?;
        if message.is_none()
            && let Some(code) = self.close_code.filter(|code| *code != NORMAL_CLOSURE)
        {
            anyhow::bail!("connection closed by server with code {code}");
        }
        Ok(message)
    }

    /// The next message, or `None` once the connection is closed, whatever the reason: see
    /// [`close_code`](Self::close_code).
    ///
    /// Cancelling it loses no message.
    pub async fn receive(&mut self) -> Result<Option<M>> {
        while let Some(message) = self.stream.next().await {
            match message {
                Ok(Message::Text(text)) => return decode(&text).map(Some),
                Ok(Message::Binary(_)) => anyhow::bail!("unexpected binary message"),
                Ok(Message::Close(frame)) => {
                    self.close_code = frame.map(|frame| CloseCode(u16::from(frame.code).into()));
                    return Ok(None);
                }
                // The WebSocket library answers the pings.
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {}
                Err(error) => {
                    let context = format!("websocket error: {error}");
                    return Err(anyhow::Error::new(error).context(context));
                }
            }
        }
        Ok(None)
    }

    /// The code the server closed the connection with, once it has.
    pub fn close_code(&self) -> Option<CloseCode> {
        self.close_code
    }
}

fn decode<M: ServerMessage>(text: &str) -> Result<M> {
    let message: M = serde_json::from_str(text)?;
    match message.event() {
        Event::Unknown => {
            let value: serde_json::Value = serde_json::from_str(text)?;
            tracing::warn!(message_type = value["type"].as_str(), "Unknown response type");
        }
        Event::Ready(ready) => {
            for Notice { code, message } in &ready.notices {
                tracing::info!(code = code.as_str(), "server notice: {message}");
            }
        }
        _ => {}
    }
    Ok(message)
}

/// Closes a connection whose request is complete. What goes wrong is only logged.
pub(crate) async fn close<S, R>(
    sender: &mut WebSocketSender<S>,
    receiver: &mut WebSocketReceiver<R>,
) {
    let handshake = async {
        let frame = CloseFrame { code: coding::CloseCode::Normal, reason: Default::default() };
        sender.sink.send(Message::Close(Some(frame))).await?;
        while let Some(message) = receiver.stream.next().await {
            if matches!(message?, Message::Close(_)) {
                sender.sink.flush().await?;
                break;
            }
        }
        Ok::<(), Error>(())
    };
    match tokio::time::timeout(CLOSE_TIMEOUT, handshake).await {
        Ok(Ok(()) | Err(Error::ConnectionClosed | Error::AlreadyClosed)) => {}
        Ok(Err(error)) => {
            tracing::debug!(%error, "WebSocket cleanup after response completion failed");
        }
        Err(_) => tracing::warn!(
            "Timed out completing WebSocket close handshake after response completion"
        ),
    }
}

/// Writes a server `log` message to `tracing`, at the level the server gave it.
/// A level this crate does not know is logged as a warning.
pub(crate) fn log_server_message(log: &LogResponse) {
    let message = &log.message;
    match log.level {
        LogLevel::Debug => tracing::debug!("server log: {message}"),
        LogLevel::Info => tracing::info!("server log: {message}"),
        LogLevel::Error => tracing::error!("server log: {message}"),
        LogLevel::Warning | LogLevel::Other(_) => tracing::warn!("server log: {message}"),
    }
}

pub(crate) fn server_error(error: &ErrorResponse) -> anyhow::Error {
    let message = &error.message;
    match error.code {
        Some(code) => anyhow::anyhow!("error from server {code}: {message}"),
        None => anyhow::anyhow!("error from server: {message}"),
    }
}

/// Looks for the answer to the setup in `message`. `None` means that it is still to come.
pub(crate) fn as_ready<R: ServerMessage>(message: &R) -> Result<Option<ReadyResponse>> {
    match message.event() {
        Event::Ready(ready) => Ok(Some(ready.clone())),
        Event::Unknown => Ok(None),
        Event::Log(log) => {
            log_server_message(log);
            Ok(None)
        }
        Event::Error(error) => Err(server_error(error)),
        Event::EndOfStream | Event::Output => {
            anyhow::bail!("unexpected first message from server: {message:?}")
        }
    }
}

/// Waits for the answer to the setup. The `log` messages before it go to `tracing`.
pub(crate) async fn wait_for_ready<R: ServerMessage>(
    receiver: &mut WebSocketReceiver<R>,
) -> Result<ReadyResponse> {
    loop {
        let message = receiver.next_message().await?.context("connection closed by server")?;
        if let Some(ready) = as_ready(&message)? {
            return Ok(ready);
        }
    }
}

/// The next message of the only request of a connection.
pub(crate) async fn next_of_request<R: ServerMessage>(
    receiver: &mut WebSocketReceiver<R>,
) -> Result<Option<R>> {
    let Some(message) = receiver.next_message().await? else {
        return Ok(None);
    };
    match message.event() {
        Event::EndOfStream => Ok(None),
        Event::Error(error) => Err(server_error(error)),
        _ => Ok(Some(message)),
    }
}

pub(crate) fn check_multiplexed(
    client_req_id: Option<&ClientReqId>,
    close_ws_on_eos: Option<bool>,
) -> Result<()> {
    anyhow::ensure!(client_req_id.is_some(), "client_req_id must be set for multiplexed requests");
    anyhow::ensure!(
        close_ws_on_eos == Some(false),
        "close_ws_on_eos must be set to false for multiplexed requests"
    );
    Ok(())
}
