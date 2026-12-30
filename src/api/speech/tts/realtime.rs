//! Text-to-speech connections driven message by message.

use super::{ENDPOINT, SpeakerIndex, TtsRequest, TtsResponse, TtsSetup, TtsTextRequest};
use crate::Client;
use crate::api::speech::websocket::{
    WebSocketReceiver, WebSocketSender, check_multiplexed, connect, next_of_request, wait_for_ready,
};
use crate::api::speech::{
    ClientReqId, EndOfStreamRequest, Hertz, ModelExt, Notice, ReadyResponse, RequestId, Residency,
    Samples, StreamName,
};
use anyhow::Result;

fn text_message(
    text: impl Into<String>,
    speaker_id: Option<SpeakerIndex>,
    client_req_id: Option<ClientReqId>,
) -> TtsRequest {
    TtsRequest::Text(
        TtsTextRequest::builder()
            .text(text)
            .maybe_speaker_id(speaker_id)
            .maybe_client_req_id(client_req_id)
            .build(),
    )
}

/// A text-to-speech request that you feed as the text comes.
///
/// Send text with `send_text`, end the request with `send_eos`, and read audio and text with
/// `next_message`.
#[derive(Debug)]
pub struct TtsRealtime {
    sender: TtsRealtimeSender,
    receiver: TtsRealtimeReceiver,
    ready: ReadyResponse,
}

/// The sending half of a [`TtsRealtime`].
#[derive(Debug)]
pub struct TtsRealtimeSender {
    socket: WebSocketSender<TtsRequest>,
    client_req_id: Option<ClientReqId>,
}

/// The receiving half of a [`TtsRealtime`].
#[derive(Debug)]
pub struct TtsRealtimeReceiver {
    socket: WebSocketReceiver<TtsResponse>,
}

impl TtsRealtime {
    pub(super) async fn start(client: &Client, setup: TtsSetup) -> Result<Self> {
        let (mut sender, mut receiver) = connect(client, ENDPOINT).await?;
        let client_req_id = setup.client_req_id.clone();
        sender.send(&TtsRequest::Setup(setup)).await?;
        let ready = wait_for_ready(&mut receiver).await?;
        Ok(Self {
            sender: TtsRealtimeSender { socket: sender, client_req_id },
            receiver: TtsRealtimeReceiver { socket: receiver },
            ready,
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (TtsRealtimeSender, TtsRealtimeReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`TtsRealtimeSender::send_text`].
    pub async fn send_text(&mut self, text: impl Into<String>) -> Result<()> {
        self.sender.send_text(text).await
    }

    /// See [`TtsRealtimeSender::send_speaker_text`].
    pub async fn send_speaker_text(
        &mut self,
        text: impl Into<String>,
        speaker_id: impl Into<SpeakerIndex>,
    ) -> Result<()> {
        self.sender.send_speaker_text(text, speaker_id).await
    }

    /// See [`TtsRealtimeSender::send_eos`].
    pub async fn send_eos(&mut self) -> Result<()> {
        self.sender.send_eos().await
    }

    /// See [`TtsRealtimeReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        self.receiver.next_message().await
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

    pub fn text_stream_names(&self) -> &[StreamName] {
        &self.ready.text_stream_names
    }

    /// The ID of the request, for logs and support.
    pub fn request_id(&self) -> &RequestId {
        &self.ready.request_id
    }

    /// The data residency the request got, when the server tells.
    pub fn residency(&self) -> Option<&Residency> {
        self.ready.residency.as_ref()
    }

    /// The session notices.
    pub fn notices(&self) -> &[Notice] {
        &self.ready.notices
    }

    /// The model that the setup's `model_name` resolved to, when the server tells.
    pub fn model_ext(&self) -> Option<&ModelExt> {
        self.ready.model_ext.as_ref()
    }
}

impl TtsRealtimeSender {
    /// Sends a piece of text to synthesize.
    ///
    /// The server joins consecutive pieces with a space: split on whitespace, never inside a
    /// word.
    pub async fn send_text(&mut self, text: impl Into<String>) -> Result<()> {
        self.socket.send(&text_message(text, None, self.client_req_id.clone())).await
    }

    /// Sends a piece of text for one speaker of a `full-duplex-tts` request.
    ///
    /// Speaker `0` has the setup's `voice_id`, and the next ones its `additional_voice_ids`,
    /// in order. A new turn starts when the speaker changes.
    pub async fn send_speaker_text(
        &mut self,
        text: impl Into<String>,
        speaker_id: impl Into<SpeakerIndex>,
    ) -> Result<()> {
        let message = text_message(text, Some(speaker_id.into()), self.client_req_id.clone());
        self.socket.send(&message).await
    }

    /// Tells the server that there is no more text. It then sends the rest of the audio.
    pub async fn send_eos(&mut self) -> Result<()> {
        let client_req_id = self.client_req_id.clone();
        self.socket
            .send(&TtsRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl TtsRealtimeReceiver {
    /// Waits for the next message. Returns `None` at the end of the output, or once the
    /// connection is closed.
    ///
    /// `log` messages are returned like the others.
    ///
    /// # Errors
    ///
    /// Fails if the server sends an error, or if the connection fails or is closed with a
    /// code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        next_of_request(&mut self.socket).await
    }
}

/// A connection for several text-to-speech requests.
///
/// Send one setup per request, each with its own `client_req_id`, which every message then
/// carries.
#[derive(Debug)]
pub struct TtsMultiplexStream {
    sender: TtsMultiplexSender,
    receiver: TtsMultiplexReceiver,
}

/// The sending half of a [`TtsMultiplexStream`].
#[derive(Debug)]
pub struct TtsMultiplexSender {
    socket: WebSocketSender<TtsRequest>,
}

/// The receiving half of a [`TtsMultiplexStream`].
#[derive(Debug)]
pub struct TtsMultiplexReceiver {
    socket: WebSocketReceiver<TtsResponse>,
}

impl TtsMultiplexStream {
    pub(super) async fn connect(client: &Client) -> Result<Self> {
        let (sender, receiver) = connect(client, ENDPOINT).await?;
        Ok(Self {
            sender: TtsMultiplexSender { socket: sender },
            receiver: TtsMultiplexReceiver { socket: receiver },
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (TtsMultiplexSender, TtsMultiplexReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`TtsMultiplexSender::send_setup`].
    pub async fn send_setup(&mut self, setup: TtsSetup) -> Result<()> {
        self.sender.send_setup(setup).await
    }

    /// See [`TtsMultiplexSender::send_text`].
    pub async fn send_text(
        &mut self,
        text: impl Into<String>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_text(text, client_req_id).await
    }

    /// See [`TtsMultiplexSender::send_speaker_text`].
    pub async fn send_speaker_text(
        &mut self,
        text: impl Into<String>,
        speaker_id: impl Into<SpeakerIndex>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_speaker_text(text, speaker_id, client_req_id).await
    }

    /// See [`TtsMultiplexSender::send_eos`].
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        self.sender.send_eos(client_req_id).await
    }

    /// See [`TtsMultiplexReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        self.receiver.next_message().await
    }
}

impl TtsMultiplexSender {
    /// Starts a request.
    ///
    /// # Errors
    ///
    /// Fails if the setup has no `client_req_id`, or if its `close_ws_on_eos` is not
    /// `false`.
    pub async fn send_setup(&mut self, setup: TtsSetup) -> Result<()> {
        check_multiplexed(setup.client_req_id.as_ref(), setup.close_ws_on_eos)?;
        self.socket.send(&TtsRequest::Setup(setup)).await
    }

    /// Sends a piece of text to synthesize. See [`TtsRealtimeSender::send_text`].
    pub async fn send_text(
        &mut self,
        text: impl Into<String>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.socket.send(&text_message(text, None, Some(client_req_id.into()))).await
    }

    /// Sends a piece of text for one speaker. See [`TtsRealtimeSender::send_speaker_text`].
    pub async fn send_speaker_text(
        &mut self,
        text: impl Into<String>,
        speaker_id: impl Into<SpeakerIndex>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        let message = text_message(text, Some(speaker_id.into()), Some(client_req_id.into()));
        self.socket.send(&message).await
    }

    /// Tells the server that a request has no more text.
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        let client_req_id = Some(client_req_id.into());
        self.socket
            .send(&TtsRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl TtsMultiplexReceiver {
    /// Waits for the next message, of any request. Returns `None` once the connection is
    /// closed.
    ///
    /// The end of a request and its errors are messages like the others: their
    /// `client_req_id` tells which request they are about.
    ///
    /// # Errors
    ///
    /// Fails if the connection fails or is closed with a code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<TtsResponse>> {
        self.socket.next_message().await
    }
}
