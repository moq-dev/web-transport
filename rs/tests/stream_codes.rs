// All three Quinn-family backends expose the native connection via Deref.
use crate::{ReadError, ResetError, Session, StoppedError, WriteError};
use web_transport_trait::{Error as _, RecvStream as _, SendStream as _};

pub(super) mod stream_code_cases;
type Peer = <Session as std::ops::Deref>::Target;

pub(super) async fn check(session: &Session, peer: &Peer) {
    check_codes(session, peer, stream_code_cases::HTTP3).await;

    let (mut send, mut recv) = session.open_bi().await.unwrap();
    let (mut tx, mut rx) = peer.accept_bi().await.unwrap();
    send.finish().unwrap();
    tx.finish().unwrap();
    rx.read_to_end(64).await.unwrap();
    // The receive side observes FIN when the application reads to EOF.
    assert_eq!(recv.read(&mut [0]).await.unwrap(), None);
    assert_eq!(send.stopped().await.unwrap(), None);
    assert_eq!(recv.received_reset().await.unwrap(), None);

    let (_send, mut recv) = session.open_bi().await.unwrap();
    let (_tx, _rx) = peer.accept_bi().await.unwrap();
    recv.stop(7).unwrap();
    assert_eq!(recv.received_reset().await.unwrap(), None);
}

pub(super) async fn check_raw(session: &Session, peer: &Peer) {
    // These codes only have special meaning in HTTP/3. Older raw peers
    // also send mapped values above u32::MAX.
    check_codes(
        session,
        peer,
        &[
            (0x21, Some(0x21)),
            (0x10c, Some(0x10c)),
            (0x52e4_a40f_a8fa, Some(30)),
            (1 << 32, None),
        ],
    )
    .await;
}

async fn check_codes(session: &Session, peer: &Peer, cases: &[(u64, Option<u32>)]) {
    for &(wire, expected) in cases {
        let code = wire.try_into().unwrap();
        let (mut send, mut recv) = session.open_bi().await.unwrap();
        send.write_all(b"x").await.unwrap();
        let (mut tx, mut rx) = peer.accept_bi().await.unwrap();
        tx.write_all(b"y").await.unwrap();
        assert_eq!(recv.read(&mut [0]).await.unwrap(), Some(1));
        rx.stop(code).unwrap();
        tx.reset(code).unwrap();
        let stopped = send.stopped().await;
        let reset = recv.received_reset().await;
        if let Some(app) = expected {
            assert_eq!(stopped.unwrap(), Some(app));
            assert_eq!(reset.unwrap(), Some(app));
        } else {
            assert!(
                matches!(stopped, Err(StoppedError::InvalidCode(c)) if c == code),
                "{wire:#x}: {stopped:?}"
            );
            assert!(
                matches!(reset, Err(ResetError::InvalidCode(c)) if c == code),
                "{wire:#x}: {reset:?}"
            );
        }

        // A second waiter must still observe the peer's stop and reset.
        let stopped = send.closed().await.unwrap_err();
        let reset = recv.closed().await.unwrap_err();
        assert_eq!(stopped.stream_error(), expected, "{stopped:?}");
        assert_eq!(reset.stream_error(), expected, "{reset:?}");
        assert_eq!(stopped.session_error(), None);
        assert_eq!(reset.session_error(), None);
        if let Some(app) = expected {
            assert!(matches!(stopped, WriteError::Stopped(c) if c == app));
            assert!(matches!(reset, ReadError::Reset(c) if c == app));
        } else {
            assert!(matches!(stopped, WriteError::InvalidStopped(c) if c == code));
            assert!(matches!(reset, ReadError::InvalidReset(c) if c == code));
        }
    }
}
