use crate::proto::{ConnectRequest, ConnectResponse, VarInt};

use thiserror::Error;

use crate::ez;

/// An error returned when exchanging the HTTP/3 CONNECT handshake.
#[derive(Error, Debug, Clone)]
pub enum ConnectError {
    /// The CONNECT message could not be encoded or decoded.
    #[error("protocol error")]
    Proto(#[from] web_transport_proto::ConnectError),

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] ez::ConnectionError),

    /// The CONNECT stream failed.
    #[error("stream error")]
    Stream(#[from] ez::StreamError),

    #[error("http error status: {}", .0.status)]
    /// The peer rejected the session; includes its status, protocol and headers.
    Status(Box<ConnectResponse>),
}

/// An HTTP/3 CONNECT request/response for establishing a WebTransport session.
pub struct Connecting {
    /// The CONNECT request received from the client.
    pub request: ConnectRequest,

    // The CONNECT stream, kept open for the session's lifetime.
    send: ez::SendStream,
    recv: ez::RecvStream,
}

impl Connecting {
    /// Accept an HTTP/3 CONNECT request from the client.
    ///
    /// This is called by the server to receive the CONNECT request.
    pub(crate) async fn accept(conn: &ez::Connection) -> Result<Self, ConnectError> {
        // Accept the stream that will be used to send the HTTP CONNECT request.
        // If they try to send any other type of HTTP request, we will error out.
        let (send, mut recv) = conn.accept_bi().await?;

        let request = web_transport_proto::ConnectRequest::read(&mut recv).await?;
        tracing::debug!(?request, "received CONNECT");

        // The request was successfully decoded, so we can send a response.
        Ok(Self {
            request,
            send,
            recv,
        })
    }

    #[cfg(test)]
    pub(crate) async fn ok(self) -> Result<Connected, ConnectError> {
        self.respond(ConnectResponse::default()).await
    }

    /// Send an HTTP/3 CONNECT response to the client.
    ///
    /// This is called by the server to accept or reject the connection.
    pub(crate) async fn respond(
        mut self,
        response: impl Into<ConnectResponse>,
    ) -> Result<Connected, ConnectError> {
        let response = response.into();

        tracing::debug!(?response, "sending CONNECT");
        response.write(&mut self.send).await?;

        Ok(Connected {
            request: self.request,
            response,
            send: self.send,
            recv: self.recv,
        })
    }

    /// Reject the CONNECT request with a status code or a response containing headers.
    ///
    /// Waits for delivery or peer termination, subject to the QUIC idle timeout.
    /// Cancel the future to impose an application deadline.
    pub(crate) async fn reject(
        self,
        response: impl Into<ConnectResponse>,
    ) -> Result<(), ConnectError> {
        let mut connect = self.respond(response).await?;
        // RFC 9114 §4.1.1: a complete response can stop the request with H3_NO_ERROR.
        connect.recv.stop(0x100);
        match connect.send.rejected().await {
            Ok(()) | Err(ez::StreamError::Connection(ez::ConnectionError::Remote(..))) => (),
            Err(err) => return Err(err.into()),
        }
        Ok(())
    }
}

impl core::ops::Deref for Connecting {
    type Target = ConnectRequest;

    fn deref(&self) -> &Self::Target {
        &self.request
    }
}

pub(crate) struct Connected {
    // The request that was sent by the client.
    pub request: ConnectRequest,

    // The response sent by the server.
    pub response: ConnectResponse,

    // A reference to the send/recv stream, so we don't close it until dropped.
    pub(crate) send: ez::SendStream,
    pub(crate) recv: ez::RecvStream,
}

impl Connected {
    /// Send an HTTP/3 CONNECT request to the server and wait for the response.
    ///
    /// This is called by the client to initiate a WebTransport session.
    pub async fn open(
        conn: &ez::Connection,
        request: impl Into<ConnectRequest>,
    ) -> Result<Self, ConnectError> {
        tracing::debug!("opening bi");

        // Create a new stream that will be used to send the CONNECT frame.
        let (mut send, mut recv) = conn.open_bi().await?;

        // Create a new CONNECT request that we'll send using HTTP/3
        let request = request.into();

        tracing::debug!(?request, "sending CONNECT");
        request.write(&mut send).await?;

        let response = web_transport_proto::ConnectResponse::read(&mut recv).await?;
        tracing::debug!(?response, "received CONNECT");

        // Throw an error if we didn't get a 200 OK.
        if response.status != http::StatusCode::OK {
            return Err(ConnectError::Status(Box::new(response)));
        }

        Ok(Self {
            request,
            response,
            send,
            recv,
        })
    }

    // The session ID is the stream ID of the CONNECT request.
    pub fn session_id(&self) -> VarInt {
        VarInt::try_from(u64::from(self.send.id())).unwrap()
    }
}
