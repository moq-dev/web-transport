use web_transport_proto::error_from_http3;

use crate::ez;

/// An error returned by [Connection](crate::Connection), split based on whether they are underlying QUIC errors or WebTransport errors.
#[derive(Clone, thiserror::Error, Debug)]
pub enum SessionError {
    /// The peer closed the session with this code and reason.
    #[error("remote closed: code={0} reason={1}")]
    Remote(u32, String),

    /// The local endpoint closed the session with this code and reason.
    #[error("local closed: code={0} reason={1}")]
    Local(u32, String),

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[source] ez::ConnectionError),

    /// The WebTransport stream header could not be processed.
    #[error("invalid stream header")]
    Header(#[source] ez::StreamError),

    /// The stream refers to an unknown WebTransport session.
    #[error("unknown session")]
    Unknown,
}

/// An error when reading from or writing to a WebTransport stream.
#[derive(thiserror::Error, Debug)]
pub enum StreamError {
    /// The session ended during the stream operation.
    #[error("session error")]
    Session(#[from] SessionError),

    /// The peer reset this stream with the given application code.
    #[error("reset stream: {0}")]
    Reset(u32),

    /// The peer asked us to stop sending with the given application code.
    #[error("stop stream: {0}")]
    Stop(u32),

    /// The RESET_STREAM code is outside the WebTransport range.
    #[error("invalid reset code: {0}")]
    InvalidReset(u64),

    /// The STOP_SENDING code is outside the WebTransport range.
    #[error("invalid stop code: {0}")]
    InvalidStop(u64),

    /// This stream direction is already closed.
    #[error("stream closed")]
    Closed,
}

impl From<ez::ConnectionError> for SessionError {
    fn from(err: ez::ConnectionError) -> Self {
        match &err {
            ez::ConnectionError::Remote(code, reason) => match error_from_http3(*code) {
                Some(code) => SessionError::Remote(code, reason.clone()),
                None => SessionError::Connection(err),
            },
            ez::ConnectionError::Local(code, reason) => match error_from_http3(*code) {
                Some(code) => SessionError::Local(code, reason.clone()),
                None => SessionError::Connection(err),
            },
            _ => SessionError::Connection(err),
        }
    }
}

impl From<ez::StreamError> for StreamError {
    fn from(err: ez::StreamError) -> Self {
        match err {
            ez::StreamError::Reset(code) => match web_transport_proto::error_from_http3(code) {
                Some(code) => StreamError::Reset(code),
                None => StreamError::InvalidReset(code),
            },
            ez::StreamError::Connection(e) => StreamError::Session(e.into()),
            ez::StreamError::Stop(code) => match web_transport_proto::error_from_http3(code) {
                Some(code) => StreamError::Stop(code),
                None => StreamError::InvalidStop(code),
            },
            ez::StreamError::Closed => StreamError::Closed,
        }
    }
}

impl web_transport_trait::Error for StreamError {
    fn session_error(&self) -> Option<(u32, String)> {
        if let StreamError::Session(e) = self {
            return e.session_error();
        }

        None
    }

    fn stream_error(&self) -> Option<u32> {
        match self {
            StreamError::Reset(code) | StreamError::Stop(code) => Some(*code),
            _ => None,
        }
    }
}
impl web_transport_trait::Error for SessionError {
    fn session_error(&self) -> Option<(u32, String)> {
        match self {
            SessionError::Remote(code, reason) => Some((*code, reason.clone())),
            SessionError::Local(code, reason) => Some((*code, reason.clone())),
            _ => None,
        }
    }
}
