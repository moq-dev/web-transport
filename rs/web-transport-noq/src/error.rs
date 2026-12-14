use std::sync::Arc;

use thiserror::Error;

use crate::{ConnectError, SettingsError};

/// An error returned when connecting to a WebTransport endpoint.
#[derive(Error, Debug, Clone)]
pub enum ClientError {
    /// An I/O operation on the endpoint failed.
    #[error("failed to bind client endpoint")]
    IoError(#[source] Arc<std::io::Error>),

    /// Constructing QUIC cryptography failed.
    #[error(transparent)]
    Crypto(#[from] crate::crypto::ConfigError),

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] noq::ConnectionError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("failed to exchange h3 settings")]
    SettingsError(#[from] SettingsError),

    /// The WebTransport CONNECT exchange failed.
    #[error("failed to exchange h3 connect")]
    HttpError(#[from] ConnectError),

    /// Noq could not start the outgoing connection.
    #[error("quic error")]
    NoqError(#[from] noq::ConnectError),

    /// The server name is not a valid DNS name.
    #[error("invalid DNS name: {0}")]
    InvalidDnsName(String),

    /// TLS configuration failed.
    #[error("rustls error")]
    Rustls(#[from] rustls::Error),
}

/// A QUIC or WebTransport error returned by [`crate::Session`].
#[derive(Clone, Error, Debug)]
pub enum SessionError {
    /// The underlying QUIC connection failed.
    #[error("connection error")]
    ConnectionError(#[source] noq::ConnectionError),

    /// The WebTransport session closed or its framing failed.
    #[error("webtransport error")]
    WebTransportError(#[from] WebTransportError),

    /// QUIC could not queue the outgoing datagram.
    #[error("send datagram error")]
    SendDatagramError(#[from] noq::SendDatagramError),
}

impl From<noq::ConnectionError> for SessionError {
    fn from(e: noq::ConnectionError) -> Self {
        match &e {
            noq::ConnectionError::ApplicationClosed(close) => {
                match web_transport_proto::error_from_http3(close.error_code.into_inner()) {
                    Some(code) => WebTransportError::Closed(
                        code,
                        String::from_utf8_lossy(&close.reason).into_owned(),
                    )
                    .into(),
                    None => SessionError::ConnectionError(e),
                }
            }
            _ => SessionError::ConnectionError(e),
        }
    }
}

/// The QUIC code to reset or stop a stream with. Raw QUIC sends the code as is, while
/// HTTP/3 maps it into its own code space.
pub(crate) fn encode_stream_code(code: u32, raw: bool) -> noq::VarInt {
    if raw {
        return code.into();
    }
    noq::VarInt::try_from(web_transport_proto::error_to_http3(code)).unwrap()
}

/// Decode the peer's QUIC code for a stream reset or stop, or None if it is not one.
pub(crate) fn decode_stream_code(code: noq::VarInt, raw: bool) -> Option<u32> {
    let code = code.into_inner();
    // An older raw peer maps its codes into the HTTP/3 range too. No u32 reaches that
    // range, so the mapped form cannot be mistaken for a raw code.
    match web_transport_proto::error_from_http3(code) {
        Some(code) => Some(code),
        None if raw => u32::try_from(code).ok(),
        None => None,
    }
}

/// An error in a WebTransport stream header or session capsule.
#[derive(Clone, Error, Debug)]
pub enum WebTransportError {
    /// The session closed with an application code and reason.
    #[error("closed: code={0} reason={1}")]
    Closed(u32, String),

    /// The stream refers to an unknown WebTransport session.
    #[error("unknown session")]
    UnknownSession,

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[from] noq::ReadExactError),

    /// Writing to the underlying stream failed.
    #[error("write error")]
    WriteError(#[from] noq::WriteError),

    /// The session's HTTP/3 capsule stream was malformed or interrupted, with a diagnostic message.
    #[error("capsule error: {0}")]
    CapsuleError(String),
}

/// An error waiting for [`crate::SendStream::stopped`].
#[derive(Clone, Error, Debug)]
pub enum StoppedError {
    /// The session ended while waiting for the stream.
    #[error("session error")]
    SessionError(#[from] SessionError),

    /// The peer's STOP_SENDING code cannot represent an application error.
    #[error("invalid STOP_SENDING: {0}")]
    InvalidCode(noq::VarInt),
}

impl From<StoppedError> for WriteError {
    fn from(err: StoppedError) -> Self {
        match err {
            StoppedError::SessionError(err) => Self::SessionError(err),
            StoppedError::InvalidCode(code) => Self::InvalidStopped(code),
        }
    }
}

/// An error waiting for [`crate::RecvStream::received_reset`].
#[derive(Clone, Error, Debug)]
pub enum ResetError {
    /// The session ended while waiting for the stream.
    #[error("session error")]
    SessionError(#[from] SessionError),

    /// The peer's RESET_STREAM code cannot represent an application error.
    #[error("invalid RESET_STREAM: {0}")]
    InvalidCode(noq::VarInt),
}

impl From<ResetError> for ReadError {
    fn from(err: ResetError) -> Self {
        match err {
            ResetError::SessionError(err) => Self::SessionError(err),
            ResetError::InvalidCode(code) => Self::InvalidReset(code),
        }
    }
}

/// An error when writing to [`crate::SendStream`]. Similar to [`noq::WriteError`].
#[derive(Clone, Error, Debug)]
pub enum WriteError {
    /// The peer asked us to stop sending with the given application code.
    #[error("STOP_SENDING: {0}")]
    Stopped(u32),

    /// The STOP_SENDING code is outside the WebTransport range.
    #[error("invalid STOP_SENDING: {0}")]
    InvalidStopped(noq::VarInt),

    /// The session ended during the stream operation.
    #[error("session error")]
    SessionError(#[from] SessionError),

    /// This stream direction is already closed.
    #[error("stream closed")]
    ClosedStream,
}

impl From<noq::WriteError> for WriteError {
    fn from(e: noq::WriteError) -> Self {
        match e {
            noq::WriteError::Stopped(code) => {
                match web_transport_proto::error_from_http3(code.into_inner()) {
                    Some(code) => WriteError::Stopped(code),
                    None => WriteError::InvalidStopped(code),
                }
            }
            noq::WriteError::ClosedStream => WriteError::ClosedStream,
            noq::WriteError::ConnectionLost(e) => WriteError::SessionError(e.into()),
            noq::WriteError::ZeroRttRejected => unreachable!("0-RTT not supported"),
        }
    }
}

/// An error when reading from [`crate::RecvStream`]. Similar to [`noq::ReadError`].
#[derive(Clone, Error, Debug)]
pub enum ReadError {
    /// The session ended during the stream operation.
    #[error("session error")]
    SessionError(#[from] SessionError),

    /// The peer reset this stream with the given application code.
    #[error("RESET_STREAM: {0}")]
    Reset(u32),

    /// The RESET_STREAM code is outside the WebTransport range.
    #[error("invalid RESET_STREAM: {0}")]
    InvalidReset(noq::VarInt),

    /// This stream direction is already closed.
    #[error("stream already closed")]
    ClosedStream,
}

impl From<noq::ReadError> for ReadError {
    fn from(value: noq::ReadError) -> Self {
        match value {
            noq::ReadError::Reset(code) => {
                match web_transport_proto::error_from_http3(code.into_inner()) {
                    Some(code) => ReadError::Reset(code),
                    None => ReadError::InvalidReset(code),
                }
            }
            noq::ReadError::ConnectionLost(e) => ReadError::SessionError(e.into()),
            noq::ReadError::ClosedStream => ReadError::ClosedStream,
            noq::ReadError::ZeroRttRejected => unreachable!("0-RTT not supported"),
        }
    }
}

/// An error returned by [`crate::RecvStream::read_exact`]. Similar to [`noq::ReadExactError`].
#[derive(Clone, Error, Debug)]
pub enum ReadExactError {
    /// The stream ended after this many bytes of the requested read.
    #[error("finished early")]
    FinishedEarly(usize),

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[from] ReadError),
}

impl From<noq::ReadExactError> for ReadExactError {
    fn from(e: noq::ReadExactError) -> Self {
        match e {
            noq::ReadExactError::FinishedEarly(size) => ReadExactError::FinishedEarly(size),
            noq::ReadExactError::ReadError(e) => ReadExactError::ReadError(e.into()),
        }
    }
}

/// An error returned by [`crate::RecvStream::read_to_end`]. Similar to [`noq::ReadToEndError`].
#[derive(Clone, Error, Debug)]
pub enum ReadToEndError {
    /// The remaining stream data exceeded the requested byte limit.
    #[error("too long")]
    TooLong,

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[from] ReadError),
}

impl From<noq::ReadToEndError> for ReadToEndError {
    fn from(e: noq::ReadToEndError) -> Self {
        match e {
            noq::ReadToEndError::TooLong => ReadToEndError::TooLong,
            noq::ReadToEndError::Read(e) => ReadToEndError::ReadError(e.into()),
        }
    }
}

/// An error indicating the stream was already closed.
#[derive(Clone, Error, Debug)]
#[error("stream closed")]
pub struct ClosedStream;

impl From<noq::ClosedStream> for ClosedStream {
    fn from(_: noq::ClosedStream) -> Self {
        ClosedStream
    }
}

/// An error returned when receiving a new WebTransport session.
#[derive(Error, Debug, Clone)]
pub enum ServerError {
    /// Constructing QUIC cryptography failed.
    #[error(transparent)]
    Crypto(#[from] crate::crypto::ConfigError),

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] noq::ConnectionError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("failed to exchange h3 settings")]
    SettingsError(#[from] SettingsError),

    /// The WebTransport CONNECT exchange failed.
    #[error("failed to exchange h3 connect")]
    ConnectError(#[from] ConnectError),

    /// An I/O operation on the endpoint failed.
    #[error("io error")]
    IoError(#[source] Arc<std::io::Error>),

    /// TLS configuration failed.
    #[error("rustls error")]
    Rustls(#[from] rustls::Error),
}

impl web_transport_trait::Error for SessionError {
    fn session_error(&self) -> Option<(u32, String)> {
        if let SessionError::WebTransportError(WebTransportError::Closed(code, reason)) = self {
            return Some((*code, reason.to_string()));
        }

        None
    }
}

impl web_transport_trait::Error for WriteError {
    fn session_error(&self) -> Option<(u32, String)> {
        if let WriteError::SessionError(e) = self {
            return e.session_error();
        }

        None
    }

    fn stream_error(&self) -> Option<u32> {
        match self {
            WriteError::Stopped(code) => Some(*code),
            _ => None,
        }
    }
}

impl web_transport_trait::Error for ReadError {
    fn session_error(&self) -> Option<(u32, String)> {
        if let ReadError::SessionError(e) = self {
            return e.session_error();
        }

        None
    }

    fn stream_error(&self) -> Option<u32> {
        match self {
            ReadError::Reset(code) => Some(*code),
            _ => None,
        }
    }
}
