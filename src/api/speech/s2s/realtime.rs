//! Speech-to-speech connections driven message by message.

use super::{ENDPOINT, S2sRequest, S2sResponse, S2sSetup};
use crate::Client;
use crate::api::speech::websocket::{
    WebSocketReceiver, WebSocketSender, check_multiplexed, connect, next_of_request, wait_for_ready,
};
use crate::api::speech::{
    AudioRequest, Base64Audio, ClientReqId, EndOfStreamRequest, Hertz, ModelExt, Notice,
    ReadyResponse, RequestId, Residency, Samples, StreamName,
};
use anyhow::Result;

fn audio_message(audio: Base64Audio, client_req_id: Option<ClientReqId>) -> S2sRequest {
    S2sRequest::Audio(
        AudioRequest::builder().audio(audio).maybe_client_req_id(client_req_id).build(),
    )
}

/// A speech-to-speech request that you feed as the audio comes.
///
/// Send audio with `send_audio`, end the request with `send_eos`, and read the output audio and
/// its text with `next_message`.
#[derive(Debug)]
pub struct S2sRealtime {
    sender: S2sRealtimeSender,
    receiver: S2sRealtimeReceiver,
    ready: ReadyResponse,
}

/// The sending half of a [`S2sRealtime`].
#[derive(Debug)]
pub struct S2sRealtimeSender {
    socket: WebSocketSender<S2sRequest>,
    client_req_id: Option<ClientReqId>,
}

/// The receiving half of a [`S2sRealtime`].
#[derive(Debug)]
pub struct S2sRealtimeReceiver {
    socket: WebSocketReceiver<S2sResponse>,
}

impl S2sRealtime {
    pub(super) async fn start(client: &Client, setup: S2sSetup) -> Result<Self> {
        let (mut sender, mut receiver) = connect(client, ENDPOINT).await?;
        let client_req_id = setup.client_req_id.clone();
        sender.send(&S2sRequest::Setup(setup)).await?;
        let ready = wait_for_ready(&mut receiver).await?;
        Ok(Self {
            sender: S2sRealtimeSender { socket: sender, client_req_id },
            receiver: S2sRealtimeReceiver { socket: receiver },
            ready,
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (S2sRealtimeSender, S2sRealtimeReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`S2sRealtimeSender::send_audio`].
    pub async fn send_audio(&mut self, audio: impl AsRef<[u8]>) -> Result<()> {
        self.sender.send_audio(audio).await
    }

    /// See [`S2sRealtimeSender::send_audio_base64`].
    pub async fn send_audio_base64(&mut self, audio: impl Into<Base64Audio>) -> Result<()> {
        self.sender.send_audio_base64(audio).await
    }

    /// See [`S2sRealtimeSender::send_eos`].
    pub async fn send_eos(&mut self) -> Result<()> {
        self.sender.send_eos().await
    }

    /// See [`S2sRealtimeReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<S2sResponse>> {
        self.receiver.next_message().await
    }

    /// The sample rate of the output audio.
    pub fn sample_rate(&self) -> Hertz {
        self.ready.sample_rate
    }

    /// The size of an output frame.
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

impl S2sRealtimeSender {
    /// Sends a chunk of audio, in the input format of the setup.
    pub async fn send_audio(&mut self, audio: impl AsRef<[u8]>) -> Result<()> {
        self.send_audio_base64(Base64Audio::encode(audio)).await
    }

    /// Sends a chunk of audio that is already encoded.
    pub async fn send_audio_base64(&mut self, audio: impl Into<Base64Audio>) -> Result<()> {
        self.socket.send(&audio_message(audio.into(), self.client_req_id.clone())).await
    }

    /// Tells the server that there is no more audio. It then sends the rest of the
    /// output.
    pub async fn send_eos(&mut self) -> Result<()> {
        let client_req_id = self.client_req_id.clone();
        self.socket
            .send(&S2sRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl S2sRealtimeReceiver {
    /// Waits for the next message. Returns `None` at the end of the output, or once the
    /// connection is closed.
    ///
    /// `log` messages are returned like the others.
    ///
    /// # Errors
    ///
    /// Fails if the server sends an error, or if the connection fails or is closed with a
    /// code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<S2sResponse>> {
        next_of_request(&mut self.socket).await
    }
}

/// A connection for several speech-to-speech requests.
///
/// Send one setup per request, each with its own `client_req_id`, which every message then
/// carries.
#[derive(Debug)]
pub struct S2sMultiplexStream {
    sender: S2sMultiplexSender,
    receiver: S2sMultiplexReceiver,
}

/// The sending half of a [`S2sMultiplexStream`].
#[derive(Debug)]
pub struct S2sMultiplexSender {
    socket: WebSocketSender<S2sRequest>,
}

/// The receiving half of a [`S2sMultiplexStream`].
#[derive(Debug)]
pub struct S2sMultiplexReceiver {
    socket: WebSocketReceiver<S2sResponse>,
}

impl S2sMultiplexStream {
    pub(super) async fn connect(client: &Client) -> Result<Self> {
        let (sender, receiver) = connect(client, ENDPOINT).await?;
        Ok(Self {
            sender: S2sMultiplexSender { socket: sender },
            receiver: S2sMultiplexReceiver { socket: receiver },
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (S2sMultiplexSender, S2sMultiplexReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`S2sMultiplexSender::send_setup`].
    pub async fn send_setup(&mut self, setup: S2sSetup) -> Result<()> {
        self.sender.send_setup(setup).await
    }

    /// See [`S2sMultiplexSender::send_audio`].
    pub async fn send_audio(
        &mut self,
        audio: impl AsRef<[u8]>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_audio(audio, client_req_id).await
    }

    /// See [`S2sMultiplexSender::send_audio_base64`].
    pub async fn send_audio_base64(
        &mut self,
        audio: impl Into<Base64Audio>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_audio_base64(audio, client_req_id).await
    }

    /// See [`S2sMultiplexSender::send_eos`].
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        self.sender.send_eos(client_req_id).await
    }

    /// See [`S2sMultiplexReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<S2sResponse>> {
        self.receiver.next_message().await
    }
}

impl S2sMultiplexSender {
    /// Starts a request.
    ///
    /// # Errors
    ///
    /// Fails if the setup has no `client_req_id`, or if its `close_ws_on_eos` is not
    /// `false`.
    pub async fn send_setup(&mut self, setup: S2sSetup) -> Result<()> {
        check_multiplexed(setup.client_req_id.as_ref(), setup.close_ws_on_eos)?;
        self.socket.send(&S2sRequest::Setup(setup)).await
    }

    /// Sends a chunk of audio, in the input format of the request's setup.
    pub async fn send_audio(
        &mut self,
        audio: impl AsRef<[u8]>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.send_audio_base64(Base64Audio::encode(audio), client_req_id).await
    }

    /// Sends a chunk of audio that is already encoded.
    pub async fn send_audio_base64(
        &mut self,
        audio: impl Into<Base64Audio>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.socket.send(&audio_message(audio.into(), Some(client_req_id.into()))).await
    }

    /// Tells the server that a request has no more audio.
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        let client_req_id = Some(client_req_id.into());
        self.socket
            .send(&S2sRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl S2sMultiplexReceiver {
    /// Waits for the next message, of any request. Returns `None` once the connection is
    /// closed.
    ///
    /// The end of a request and its errors are messages like the others: their
    /// `client_req_id` tells which request they are about.
    ///
    /// # Errors
    ///
    /// Fails if the connection fails or is closed with a code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<S2sResponse>> {
        self.socket.next_message().await
    }
}
