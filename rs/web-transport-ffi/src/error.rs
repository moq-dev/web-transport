//! Error enum exported to UniFFI.
//!
//! The legacy PyO3 binding raised a class hierarchy
//! (`SessionClosedByPeer`, `StreamClosedLocally`, etc.); the Python wrapper
//! in `py/web-transport/python/web_transport/_errors.py` reconstructs that
//! hierarchy from this enum's variants. Kotlin and Swift see the variants
//! directly.
//!
//! Not `#[uniffi(flat_error)]` — we need structured field access on the
//! foreign side (e.g. `SessionClosedByPeer.code`, `StreamIncompleteRead.partial`).

/// One HTTP field line, preserving repeated names and the exact value bytes.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HttpHeader {
    /// The lowercase HTTP field name.
    pub name: String,
    /// The HTTP field value bytes.
    pub value: Vec<u8>,
}

/// Error returned by all UniFFI-exported functions.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum WebTransportError {
    // ---- session errors -------------------------------------------------
    /// The client could not establish a session.
    #[error("connect: {0}")]
    Connect(String),

    #[error("session rejected: HTTP {status_code}: {detail}")]
    /// The peer rejected CONNECT with a status, negotiated protocol and ordinary headers.
    SessionRejected {
        /// HTTP status returned by the server.
        status_code: u16,
        /// Application protocol selected in the response, if any.
        protocol: Option<String>,
        /// Response fields, including repeated names.
        headers: Vec<HttpHeader>,
        /// Diagnostic description of the rejection.
        detail: String,
    },

    /// The peer closed the session or its underlying connection.
    #[error("session closed by peer ({closed_by}): {reason}")]
    SessionClosedByPeer {
        /// Source of the close (session, application, transport, or connection-reset).
        closed_by: String,
        /// Close code when available and representable for this source.
        code: Option<u64>,
        /// Reason supplied by the peer.
        reason: String,
    },

    /// The local endpoint closed the session.
    #[error("session closed locally")]
    SessionClosedLocally,

    /// The connection exceeded its idle timeout.
    #[error("session timed out")]
    SessionTimeout,

    /// A QUIC, HTTP/3, or WebTransport protocol error occurred.
    #[error("protocol: {0}")]
    Protocol(String),

    // ---- stream errors --------------------------------------------------
    /// The peer interrupted one direction of a stream.
    #[error("stream {kind} by peer with code {code}")]
    StreamClosedByPeer {
        /// Either reset for an incoming stream or stop for an outgoing stream.
        kind: String,
        /// Application error code supplied by the peer.
        code: u32,
    },

    /// The local endpoint already closed this stream direction.
    #[error("stream closed locally")]
    StreamClosedLocally,

    /// Reading to the end exceeded the requested byte limit.
    #[error("stream data exceeded {limit} byte limit")]
    StreamTooLong {
        /// Maximum number of bytes the caller allowed.
        limit: u64,
    },

    /// The stream ended before an exact read could complete.
    #[error("expected {expected} bytes, got {got} before EOF")]
    StreamIncompleteRead {
        /// Number of bytes requested.
        expected: u64,
        /// Number of bytes received before the end of the stream.
        got: u64,
        /// Bytes received by the incomplete read.
        partial: Vec<u8>,
    },

    // ---- datagram errors ------------------------------------------------
    /// The payload exceeds the current datagram size limit.
    #[error("datagram too large")]
    DatagramTooLarge,

    /// This connection cannot send datagrams.
    #[error("datagrams not supported: {reason}")]
    DatagramNotSupported {
        /// Either unsupported_by_peer or disabled_locally.
        reason: String,
    },

    // ---- miscellaneous --------------------------------------------------
    /// An argument or configuration value was invalid.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// An I/O operation or runtime task failed.
    #[error("io: {0}")]
    Io(String),

    /// The operation was cancelled before it completed.
    #[error("cancelled")]
    Cancelled,
}

impl WebTransportError {
    pub(crate) fn invalid(msg: impl Into<String>) -> Self {
        Self::InvalidArgument(msg.into())
    }

    pub(crate) fn protocol(msg: impl Into<String>) -> Self {
        Self::Protocol(msg.into())
    }
}

// ---------------------------------------------------------------------------
// Mapping from web-transport-quinn / quinn types to WebTransportError.
// ---------------------------------------------------------------------------

pub(crate) fn report(err: impl std::error::Error + Send + Sync + 'static) -> String {
    format!("{:#}", anyhow::Error::new(err))
}

fn close_reason_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn map_connection_error(err: quinn::ConnectionError) -> WebTransportError {
    match err {
        quinn::ConnectionError::TimedOut => WebTransportError::SessionTimeout,
        quinn::ConnectionError::LocallyClosed => WebTransportError::SessionClosedLocally,
        quinn::ConnectionError::ApplicationClosed(ref close) => {
            let code = web_transport_quinn::proto::error_from_http3(close.error_code.into_inner())
                .map(|c| c as u64);
            WebTransportError::SessionClosedByPeer {
                closed_by: "application".into(),
                code,
                reason: close_reason_string(&close.reason),
            }
        }
        quinn::ConnectionError::ConnectionClosed(ref close) => {
            let code: u64 = close.error_code.into();
            WebTransportError::SessionClosedByPeer {
                closed_by: "transport".into(),
                code: Some(code),
                reason: close_reason_string(&close.reason),
            }
        }
        quinn::ConnectionError::Reset => WebTransportError::SessionClosedByPeer {
            closed_by: "connection-reset".into(),
            code: None,
            reason: String::new(),
        },
        quinn::ConnectionError::TransportError(ref te) => {
            WebTransportError::protocol(te.to_string())
        }
        quinn::ConnectionError::VersionMismatch => {
            WebTransportError::protocol("QUIC version mismatch")
        }
        quinn::ConnectionError::CidsExhausted => {
            WebTransportError::protocol("connection IDs exhausted")
        }
    }
}

pub(crate) fn map_session_error(err: web_transport_quinn::SessionError) -> WebTransportError {
    match err {
        web_transport_quinn::SessionError::ConnectionError(ce) => map_connection_error(ce),
        web_transport_quinn::SessionError::WebTransportError(wte) => match wte {
            web_transport_quinn::WebTransportError::Closed(code, reason) => {
                WebTransportError::SessionClosedByPeer {
                    closed_by: "session".into(),
                    code: Some(code as u64),
                    reason,
                }
            }
            _ => WebTransportError::protocol(report(wte)),
        },
        web_transport_quinn::SessionError::SendDatagramError(sde) => map_send_datagram_error(sde),
    }
}

pub(crate) fn map_write_error(err: web_transport_quinn::WriteError) -> WebTransportError {
    match err {
        web_transport_quinn::WriteError::Stopped(code) => WebTransportError::StreamClosedByPeer {
            kind: "stop".into(),
            code,
        },
        web_transport_quinn::WriteError::InvalidStopped(_) => {
            WebTransportError::protocol("peer sent STOP_SENDING with invalid error code")
        }
        web_transport_quinn::WriteError::SessionError(se) => map_session_error(se),
        web_transport_quinn::WriteError::ClosedStream => WebTransportError::StreamClosedLocally,
    }
}

pub(crate) fn map_read_error(err: web_transport_quinn::ReadError) -> WebTransportError {
    match err {
        web_transport_quinn::ReadError::Reset(code) => WebTransportError::StreamClosedByPeer {
            kind: "reset".into(),
            code,
        },
        web_transport_quinn::ReadError::InvalidReset(_) => {
            WebTransportError::protocol("peer sent RESET_STREAM with invalid error code")
        }
        web_transport_quinn::ReadError::SessionError(se) => map_session_error(se),
        web_transport_quinn::ReadError::ClosedStream => WebTransportError::StreamClosedLocally,
        web_transport_quinn::ReadError::IllegalOrderedRead => {
            WebTransportError::protocol("illegal ordered read on unordered stream")
        }
    }
}

pub(crate) fn map_read_to_end_error(
    err: web_transport_quinn::ReadToEndError,
    limit: usize,
) -> WebTransportError {
    match err {
        web_transport_quinn::ReadToEndError::TooLong => WebTransportError::StreamTooLong {
            limit: limit as u64,
        },
        web_transport_quinn::ReadToEndError::ReadError(re) => map_read_error(re),
    }
}

pub(crate) fn map_read_exact_error(
    err: web_transport_quinn::ReadExactError,
    expected: usize,
    buf: &[u8],
) -> WebTransportError {
    match err {
        web_transport_quinn::ReadExactError::FinishedEarly(bytes_read) => {
            WebTransportError::StreamIncompleteRead {
                expected: expected as u64,
                got: bytes_read as u64,
                partial: buf[..bytes_read].to_vec(),
            }
        }
        web_transport_quinn::ReadExactError::ReadError(re) => map_read_error(re),
    }
}

pub(crate) fn map_send_datagram_error(err: quinn::SendDatagramError) -> WebTransportError {
    match err {
        quinn::SendDatagramError::UnsupportedByPeer => WebTransportError::DatagramNotSupported {
            reason: "unsupported_by_peer".into(),
        },
        quinn::SendDatagramError::Disabled => WebTransportError::DatagramNotSupported {
            reason: "disabled_locally".into(),
        },
        quinn::SendDatagramError::TooLarge => WebTransportError::DatagramTooLarge,
        quinn::SendDatagramError::ConnectionLost(ce) => map_connection_error(ce),
    }
}

pub(crate) fn map_client_error(err: web_transport_quinn::ClientError) -> WebTransportError {
    match &err {
        web_transport_quinn::ClientError::HttpError(
            web_transport_quinn::ConnectError::ErrorStatus(response),
        ) => WebTransportError::SessionRejected {
            status_code: response.status.as_u16(),
            protocol: response.protocol.clone(),
            headers: response
                .headers
                .iter()
                .map(|(name, value)| HttpHeader {
                    name: name.to_string(),
                    value: value.as_bytes().to_vec(),
                })
                .collect(),
            detail: report(err),
        },
        _ => WebTransportError::Connect(report(err)),
    }
}

pub(crate) fn map_server_error(err: web_transport_quinn::ServerError) -> WebTransportError {
    match err {
        web_transport_quinn::ServerError::Connection(ce) => map_connection_error(ce),
        web_transport_quinn::ServerError::SettingsError(_)
        | web_transport_quinn::ServerError::ConnectError(_)
        | web_transport_quinn::ServerError::IoError(_)
        | web_transport_quinn::ServerError::Rustls(_)
        | web_transport_quinn::ServerError::Crypto(_) => WebTransportError::protocol(report(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_response_preserves_fields() {
        use web_transport_quinn::{proto::ConnectResponse, ClientError, ConnectError};
        let response = ConnectResponse::new(http::StatusCode::FORBIDDEN)
            .with_protocol("moq")
            .with_header(
                http::header::SET_COOKIE,
                http::HeaderValue::from_static("a=1"),
            )
            .with_header(
                http::header::SET_COOKIE,
                http::HeaderValue::from_static("b=2"),
            );
        let error = map_client_error(ClientError::HttpError(ConnectError::ErrorStatus(Box::new(
            response,
        ))));
        let WebTransportError::SessionRejected {
            status_code,
            protocol,
            headers,
            ..
        } = error
        else {
            panic!("not a rejection")
        };
        assert_eq!(status_code, 403);
        assert_eq!(protocol.as_deref(), Some("moq"));
        assert_eq!(
            headers
                .iter()
                .map(|h| (h.name.as_str(), h.value.as_slice()))
                .collect::<Vec<_>>(),
            [
                ("set-cookie", b"a=1".as_slice()),
                ("set-cookie", b"b=2".as_slice())
            ]
        );
    }

    #[test]
    fn timeout_maps_to_session_timeout() {
        let mapped = map_connection_error(quinn::ConnectionError::TimedOut);
        assert!(matches!(mapped, WebTransportError::SessionTimeout));
    }

    #[test]
    fn locally_closed_maps_to_session_closed_locally() {
        let mapped = map_connection_error(quinn::ConnectionError::LocallyClosed);
        assert!(matches!(mapped, WebTransportError::SessionClosedLocally));
    }

    #[test]
    fn datagram_too_large_maps_to_datagram_too_large() {
        let mapped = map_send_datagram_error(quinn::SendDatagramError::TooLarge);
        assert!(matches!(mapped, WebTransportError::DatagramTooLarge));
    }

    #[test]
    fn version_mismatch_maps_to_protocol() {
        let mapped = map_connection_error(quinn::ConnectionError::VersionMismatch);
        assert!(matches!(mapped, WebTransportError::Protocol(_)));
    }
}
