use std::sync::Arc;

use iroh::endpoint;
use n0_error::stack_error;

use crate::{ConnectError, SettingsError};

/// An error returned when connecting to a WebTransport endpoint.
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ClientError {
    /// Iroh could not connect to the remote endpoint.
    #[error("failed to connect")]
    Connect(#[error(source)] Arc<endpoint::ConnectError>),

    /// The underlying QUIC connection failed.
    #[error("connection failed")]
    Connection(#[error(source, std_err)] endpoint::ConnectionError),

    /// Writing to the underlying stream failed.
    #[error("failed to write")]
    WriteError(#[error(source, std_err)] endpoint::WriteError),

    /// Reading from the underlying stream failed.
    #[error("failed to read")]
    ReadError(#[error(source, std_err)] endpoint::ReadError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("failed to exchange h3 settings")]
    SettingsError(#[error(from, source, std_err)] SettingsError),

    /// The WebTransport CONNECT exchange failed.
    #[error("failed to exchange h3 connect")]
    HttpError(#[error(from, source, std_err)] ConnectError),

    /// The WebTransport URL does not use HTTPS.
    #[error("invalid URL")]
    InvalidUrl,

    /// Iroh could not bind the local endpoint.
    #[error("endpoint failed to bind")]
    Bind(#[error(source)] Arc<endpoint::BindError>),
}

/// An error returned by [`crate::Session`], split between underlying QUIC errors and WebTransport errors.
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum SessionError {
    /// The underlying QUIC connection failed.
    #[error("connection error")]
    ConnectionError(#[error(source, from, std_err)] endpoint::ConnectionError),

    /// The WebTransport session closed or its framing failed.
    #[error("webtransport error")]
    WebTransportError(#[error(source, from, std_err)] WebTransportError),

    /// QUIC could not queue the outgoing datagram.
    #[error("send datagram error")]
    SendDatagramError(#[error(source, from, std_err)] endpoint::SendDatagramError),
}

/// The QUIC code to reset or stop a stream with. Raw QUIC sends the code as is, while
/// HTTP/3 maps it into its own code space.
pub(crate) fn encode_stream_code(code: u32, raw: bool) -> endpoint::VarInt {
    if raw {
        return code.into();
    }
    endpoint::VarInt::try_from(web_transport_proto::error_to_http3(code)).unwrap()
}

/// Decode the peer's QUIC code for a stream reset or stop, or None if it is not one.
pub(crate) fn decode_stream_code(code: endpoint::VarInt, raw: bool) -> Option<u32> {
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
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum WebTransportError {
    /// The session closed with an application code and reason.
    #[error("closed: code={code} reason={reason}")]
    Closed {
        /// Application close code.
        code: u32,
        /// Application close reason.
        reason: String,
    },

    /// The session's HTTP/3 capsule stream was malformed or interrupted, with a diagnostic message.
    #[error("capsule error: {_0}")]
    CapsuleError(String),

    /// The stream refers to an unknown WebTransport session.
    #[error("unknown session")]
    UnknownSession,

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[error(source, from, std_err)] endpoint::ReadExactError),

    /// Writing to the underlying stream failed.
    #[error("write error")]
    WriteError(#[error(source, from, std_err)] endpoint::WriteError),
}

/// An error waiting for [`crate::SendStream::stopped`].
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum StoppedError {
    /// The session ended while waiting for the stream.
    #[error("session error")]
    SessionError(#[error(source, from)] SessionError),

    /// The peer's STOP_SENDING code cannot represent an application error.
    #[error("invalid STOP_SENDING: {_0}")]
    InvalidCode(endpoint::VarInt),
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
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ResetError {
    /// The session ended while waiting for the stream.
    #[error("session error")]
    SessionError(#[error(source, from)] SessionError),

    /// The peer's RESET_STREAM code cannot represent an application error.
    #[error("invalid RESET_STREAM: {_0}")]
    InvalidCode(endpoint::VarInt),
}

impl From<ResetError> for ReadError {
    fn from(err: ResetError) -> Self {
        match err {
            ResetError::SessionError(err) => Self::SessionError(err),
            ResetError::InvalidCode(code) => Self::InvalidReset(code),
        }
    }
}

/// An error when writing to [`crate::SendStream`]. Similar to [`iroh::endpoint::WriteError`].
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum WriteError {
    /// The peer asked us to stop sending with the given application code.
    #[error("STOP_SENDING: {_0}")]
    Stopped(u32),

    /// The STOP_SENDING code is outside the WebTransport range.
    #[error("invalid STOP_SENDING: {_0}")]
    InvalidStopped(endpoint::VarInt),

    /// The session ended during the stream operation.
    #[error("session error")]
    SessionError(#[error(source, from)] SessionError),

    /// This stream direction is already closed.
    #[error("stream closed")]
    ClosedStream,
}

impl From<endpoint::WriteError> for WriteError {
    fn from(e: endpoint::WriteError) -> Self {
        match e {
            endpoint::WriteError::Stopped(code) => {
                match web_transport_proto::error_from_http3(code.into_inner()) {
                    Some(code) => WriteError::Stopped(code),
                    None => WriteError::InvalidStopped(code),
                }
            }
            endpoint::WriteError::ClosedStream => WriteError::ClosedStream,
            endpoint::WriteError::ConnectionLost(e) => WriteError::SessionError(e.into()),
            endpoint::WriteError::ZeroRttRejected => unreachable!("0-RTT not supported"),
        }
    }
}

/// An error when reading from [`crate::RecvStream`]. Similar to [`iroh::endpoint::ReadError`].
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ReadError {
    /// The session ended during the stream operation.
    #[error("session error")]
    SessionError(#[error(source, from)] SessionError),

    /// The peer reset this stream with the given application code.
    #[error("RESET_STREAM: {_0}")]
    Reset(u32),

    /// The RESET_STREAM code is outside the WebTransport range.
    #[error("invalid RESET_STREAM: {_0}")]
    InvalidReset(endpoint::VarInt),

    /// This stream direction is already closed.
    #[error("stream already closed")]
    ClosedStream,
}

impl From<endpoint::ReadError> for ReadError {
    fn from(value: endpoint::ReadError) -> Self {
        match value {
            endpoint::ReadError::Reset(code) => {
                match web_transport_proto::error_from_http3(code.into_inner()) {
                    Some(code) => ReadError::Reset(code),
                    None => ReadError::InvalidReset(code),
                }
            }
            endpoint::ReadError::ConnectionLost(e) => Self::SessionError(e.into()),
            endpoint::ReadError::ClosedStream => Self::ClosedStream,
            endpoint::ReadError::ZeroRttRejected => unreachable!("0-RTT not supported"),
        }
    }
}

/// An error returned by [`crate::RecvStream::read_exact`]. Similar to [`iroh::endpoint::ReadExactError`].
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ReadExactError {
    /// The stream ended after this many bytes of the requested read.
    #[error("finished early")]
    FinishedEarly(usize),

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[error(source, from)] ReadError),
}

impl From<endpoint::ReadExactError> for ReadExactError {
    fn from(e: endpoint::ReadExactError) -> Self {
        match e {
            endpoint::ReadExactError::FinishedEarly(size) => ReadExactError::FinishedEarly(size),
            endpoint::ReadExactError::ReadError(e) => ReadExactError::ReadError(e.into()),
        }
    }
}

/// An error returned by [`crate::RecvStream::read_to_end`]. Similar to [`iroh::endpoint::ReadToEndError`].
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ReadToEndError {
    /// The remaining stream data exceeded the requested byte limit.
    #[error("too long")]
    TooLong,

    /// Reading from the underlying stream failed.
    #[error("read error")]
    ReadError(#[error(source, from)] ReadError),
}

impl From<endpoint::ReadToEndError> for ReadToEndError {
    fn from(e: endpoint::ReadToEndError) -> Self {
        match e {
            endpoint::ReadToEndError::TooLong => ReadToEndError::TooLong,
            endpoint::ReadToEndError::Read(e) => ReadToEndError::ReadError(e.into()),
        }
    }
}

/// An error indicating the stream was already closed.
#[stack_error(derive)]
#[derive(Clone)]
#[error("stream closed")]
pub struct ClosedStream;

impl From<endpoint::ClosedStream> for ClosedStream {
    fn from(_: endpoint::ClosedStream) -> Self {
        ClosedStream
    }
}

/// An error returned when receiving a new WebTransport session.
#[stack_error(derive, from_sources)]
#[derive(Clone)]
pub enum ServerError {
    /// The underlying QUIC connection failed.
    #[error("connection failed")]
    Connection(#[error(source, std_err)] endpoint::ConnectionError),

    /// The incoming Iroh handshake failed.
    #[error("connection failed during handshake")]
    Connecting(#[error(source)] Arc<endpoint::ConnectingError>),

    /// Writing to the underlying stream failed.
    #[error("failed to write")]
    WriteError(#[error(source, std_err)] endpoint::WriteError),

    /// Reading from the underlying stream failed.
    #[error("failed to read")]
    ReadError(#[error(source, std_err)] endpoint::ReadError),

    /// An I/O operation on the endpoint failed.
    #[error("io error")]
    IoError(#[error(source)] Arc<std::io::Error>),

    /// Iroh could not bind the local endpoint.
    #[error("failed to bind endpoint")]
    Bind(#[error(source)] Arc<endpoint::BindError>),

    /// The WebTransport CONNECT exchange failed.
    #[error("failed to exchange h3 connect")]
    HttpError(#[error(source, from, std_err)] ConnectError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("failed to exchange h3 settings")]
    SettingsError(#[error(source, from, std_err)] SettingsError),
}

impl web_transport_trait::Error for SessionError {
    fn session_error(&self) -> Option<(u32, String)> {
        if let SessionError::WebTransportError(WebTransportError::Closed { code, reason }) = self {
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
