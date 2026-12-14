use super::*;
use web_transport_quinn::{
    quinn::ConnectionError, ReadError, ReadExactError, SessionError, WebTransportError,
};

#[test]
fn close_chain_keeps_one_code_and_reason() {
    let session = SessionError::from(WebTransportError::Closed(48621, "peer-drained".into()));
    let stream = NapiStreamError::session(session.clone());
    let read = ReadExactError::from(ReadError::from(session));
    let js = reason(read.clone());
    let report = anyhow::Error::new(read);
    let messages: Vec<_> = report.chain().map(ToString::to_string).collect();
    for (index, message) in messages.iter().enumerate() {
        assert!(!messages[..index].contains(message), "{messages:?}");
    }
    for text in [format!("{report:#}"), js.reason, stream.message] {
        for detail in ["48621", "peer-drained"] {
            assert_eq!(text.matches(detail).count(), 1, "{text}");
        }
    }
}

#[test]
fn backend_close_wins_over_a_racing_local_request() {
    let local = || {
        Some(NapiCloseInfo {
            close_code: 42,
            reason: "local".into(),
        })
    };
    let peer = SessionError::WebTransportError(WebTransportError::Closed(7, "peer".into()));
    let info = session_error_to_close_info(&peer, local()).unwrap();
    assert_eq!((info.close_code, info.reason.as_str()), (7, "peer"));
    assert!(session_error_to_close_info(
        &SessionError::ConnectionError(ConnectionError::TimedOut),
        local()
    )
    .is_err());
    let info = session_error_to_close_info(
        &SessionError::ConnectionError(ConnectionError::LocallyClosed),
        local(),
    )
    .unwrap();
    assert_eq!((info.close_code, info.reason.as_str()), (42, "local"));
    // A backend/endpoint teardown without Session.close() is a session failure,
    // rather than an application close whose details we can report.
    assert!(session_error_to_close_info(
        &SessionError::ConnectionError(ConnectionError::LocallyClosed),
        None
    )
    .is_err());
}
