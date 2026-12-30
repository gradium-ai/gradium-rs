//! Speech-to-text connections driven message by message.

use super::{ENDPOINT, FlushId, FlushRequest, SttRequest, SttResponse, SttSetup};
use crate::Client;
use crate::api::speech::websocket::{
    WebSocketReceiver, WebSocketSender, check_multiplexed, connect, next_of_request, wait_for_ready,
};
use crate::api::speech::{
    AudioRequest, Base64Audio, ClientReqId, EndOfStreamRequest, Frames, Hertz, Notice,
    ReadyResponse, RequestId, Residency, Samples, StreamName,
};
use anyhow::Result;

fn audio_message(audio: Base64Audio, client_req_id: Option<ClientReqId>) -> SttRequest {
    SttRequest::Audio(
        AudioRequest::builder().audio(audio).maybe_client_req_id(client_req_id).build(),
    )
}

/// A speech-to-text request that you feed as the audio comes.
///
/// Send audio with `send_audio`, end the request with `send_eos`, and read the transcript and
/// the voice activity with `next_message`.
#[derive(Debug)]
pub struct SttRealtime {
    sender: SttRealtimeSender,
    receiver: SttRealtimeReceiver,
    ready: ReadyResponse,
}

/// The sending half of a [`SttRealtime`].
#[derive(Debug)]
pub struct SttRealtimeSender {
    socket: WebSocketSender<SttRequest>,
    client_req_id: Option<ClientReqId>,
}

/// The receiving half of a [`SttRealtime`].
#[derive(Debug)]
pub struct SttRealtimeReceiver {
    socket: WebSocketReceiver<SttResponse>,
}

impl SttRealtime {
    pub(super) async fn start(client: &Client, setup: SttSetup) -> Result<Self> {
        let (mut sender, mut receiver) = connect(client, ENDPOINT).await?;
        let client_req_id = setup.client_req_id.clone();
        sender.send(&SttRequest::Setup(setup)).await?;
        let ready = wait_for_ready(&mut receiver).await?;
        Ok(Self {
            sender: SttRealtimeSender { socket: sender, client_req_id },
            receiver: SttRealtimeReceiver { socket: receiver },
            ready,
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (SttRealtimeSender, SttRealtimeReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`SttRealtimeSender::send_audio`].
    pub async fn send_audio(&mut self, audio: impl AsRef<[u8]>) -> Result<()> {
        self.sender.send_audio(audio).await
    }

    /// See [`SttRealtimeSender::send_audio_base64`].
    pub async fn send_audio_base64(&mut self, audio: impl Into<Base64Audio>) -> Result<()> {
        self.sender.send_audio_base64(audio).await
    }

    /// See [`SttRealtimeSender::send_flush`].
    pub async fn send_flush(&mut self, flush_id: impl Into<FlushId>) -> Result<()> {
        self.sender.send_flush(flush_id).await
    }

    /// See [`SttRealtimeSender::send_eos`].
    pub async fn send_eos(&mut self) -> Result<()> {
        self.sender.send_eos().await
    }

    /// See [`SttRealtimeReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<SttResponse>> {
        self.receiver.next_message().await
    }

    /// The sample rate of the model. The input is resampled to it.
    pub fn sample_rate(&self) -> Hertz {
        self.ready.sample_rate
    }

    /// The size of a model frame, which is a good size for the audio you send.
    pub fn frame_size(&self) -> Samples {
        self.ready.frame_size
    }

    /// The delay of the model, when the server tells.
    pub fn delay_in_frames(&self) -> Option<Frames> {
        self.ready.delay_in_frames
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
}

impl SttRealtimeSender {
    /// Sends a chunk of audio, in the input format of the setup.
    pub async fn send_audio(&mut self, audio: impl AsRef<[u8]>) -> Result<()> {
        self.send_audio_base64(Base64Audio::encode(audio)).await
    }

    /// Sends a chunk of audio that is already encoded.
    pub async fn send_audio_base64(&mut self, audio: impl Into<Base64Audio>) -> Result<()> {
        self.socket.send(&audio_message(audio.into(), self.client_req_id.clone())).await
    }

    /// Asks the server to transcribe the audio it has buffered, without ending the request.
    /// It repeats `flush_id` in the `flushed` message that answers.
    pub async fn send_flush(&mut self, flush_id: impl Into<FlushId>) -> Result<()> {
        let client_req_id = self.client_req_id.clone();
        self.socket
            .send(&SttRequest::Flush(
                FlushRequest::builder()
                    .flush_id(flush_id)
                    .maybe_client_req_id(client_req_id)
                    .build(),
            ))
            .await
    }

    /// Tells the server that there is no more audio. It then sends the rest of the
    /// transcript.
    pub async fn send_eos(&mut self) -> Result<()> {
        let client_req_id = self.client_req_id.clone();
        self.socket
            .send(&SttRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl SttRealtimeReceiver {
    /// Waits for the next message. Returns `None` at the end of the output, or once the
    /// connection is closed.
    ///
    /// `log` messages are returned like the others.
    ///
    /// # Errors
    ///
    /// Fails if the server sends an error, or if the connection fails or is closed with a
    /// code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<SttResponse>> {
        next_of_request(&mut self.socket).await
    }
}

/// A connection for several speech-to-text requests.
///
/// Send one setup per request, each with its own `client_req_id`, which every message then
/// carries.
#[derive(Debug)]
pub struct SttMultiplexStream {
    sender: SttMultiplexSender,
    receiver: SttMultiplexReceiver,
}

/// The sending half of a [`SttMultiplexStream`].
#[derive(Debug)]
pub struct SttMultiplexSender {
    socket: WebSocketSender<SttRequest>,
}

/// The receiving half of a [`SttMultiplexStream`].
#[derive(Debug)]
pub struct SttMultiplexReceiver {
    socket: WebSocketReceiver<SttResponse>,
}

impl SttMultiplexStream {
    pub(super) async fn connect(client: &Client) -> Result<Self> {
        let (sender, receiver) = connect(client, ENDPOINT).await?;
        Ok(Self {
            sender: SttMultiplexSender { socket: sender },
            receiver: SttMultiplexReceiver { socket: receiver },
        })
    }

    /// Splits the connection, to send and receive from different tasks.
    pub fn split(self) -> (SttMultiplexSender, SttMultiplexReceiver) {
        (self.sender, self.receiver)
    }

    /// See [`SttMultiplexSender::send_setup`].
    pub async fn send_setup(&mut self, setup: SttSetup) -> Result<()> {
        self.sender.send_setup(setup).await
    }

    /// See [`SttMultiplexSender::send_audio`].
    pub async fn send_audio(
        &mut self,
        audio: impl AsRef<[u8]>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_audio(audio, client_req_id).await
    }

    /// See [`SttMultiplexSender::send_audio_base64`].
    pub async fn send_audio_base64(
        &mut self,
        audio: impl Into<Base64Audio>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_audio_base64(audio, client_req_id).await
    }

    /// See [`SttMultiplexSender::send_flush`].
    pub async fn send_flush(
        &mut self,
        flush_id: impl Into<FlushId>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        self.sender.send_flush(flush_id, client_req_id).await
    }

    /// See [`SttMultiplexSender::send_eos`].
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        self.sender.send_eos(client_req_id).await
    }

    /// See [`SttMultiplexReceiver::next_message`].
    pub async fn next_message(&mut self) -> Result<Option<SttResponse>> {
        self.receiver.next_message().await
    }
}

impl SttMultiplexSender {
    /// Starts a request.
    ///
    /// # Errors
    ///
    /// Fails if the setup has no `client_req_id`, or if its `close_ws_on_eos` is not
    /// `false`.
    pub async fn send_setup(&mut self, setup: SttSetup) -> Result<()> {
        check_multiplexed(setup.client_req_id.as_ref(), setup.close_ws_on_eos)?;
        self.socket.send(&SttRequest::Setup(setup)).await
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

    /// Asks the server to transcribe the audio it has buffered. See
    /// [`SttRealtimeSender::send_flush`].
    pub async fn send_flush(
        &mut self,
        flush_id: impl Into<FlushId>,
        client_req_id: impl Into<ClientReqId>,
    ) -> Result<()> {
        let client_req_id = Some(client_req_id.into());
        self.socket
            .send(&SttRequest::Flush(
                FlushRequest::builder()
                    .flush_id(flush_id)
                    .maybe_client_req_id(client_req_id)
                    .build(),
            ))
            .await
    }

    /// Tells the server that a request has no more audio.
    pub async fn send_eos(&mut self, client_req_id: impl Into<ClientReqId>) -> Result<()> {
        let client_req_id = Some(client_req_id.into());
        self.socket
            .send(&SttRequest::EndOfStream(
                EndOfStreamRequest::builder().maybe_client_req_id(client_req_id).build(),
            ))
            .await
    }
}

impl SttMultiplexReceiver {
    /// Waits for the next message, of any request. Returns `None` once the connection is
    /// closed.
    ///
    /// The end of a request and its errors are messages like the others: their
    /// `client_req_id` tells which request they are about.
    ///
    /// # Errors
    ///
    /// Fails if the connection fails or is closed with a code other than 1000.
    pub async fn next_message(&mut self) -> Result<Option<SttResponse>> {
        self.socket.next_message().await
    }
}
