// All three Quinn-family backends expose the native connection via Deref.
use std::time::Duration;

use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::Session;

type Peer = <Session as std::ops::Deref>::Target;

/// The receive window [`check_control`] and [`check_qpack`] need the session's side to use.
pub(super) const WINDOW: u32 = 4096;

/// The session reads the peer's control stream for its whole life, even while the
/// application accepts nothing.
pub(super) async fn check_control(
    session: &Session,
    peer: &Peer,
    control: &mut (impl AsyncWrite + Unpin),
) {
    flood(control, "control").await;
    check_alive(session, peer).await;
}

/// An application that accepts streams also drains the QPACK streams it never sees.
pub(super) async fn check_qpack(session: &Session, peer: &Peer) {
    let mut streams = Vec::new();
    for typ in [0x02, 0x03] {
        let mut stream = peer.open_uni().await.unwrap();
        stream.write_all(&[typ]).await.unwrap();
        streams.push(stream);
    }
    let writes = async {
        for stream in &mut streams {
            flood(stream, "QPACK").await;
        }
    };
    tokio::select! {
        biased;
        () = writes => {}
        res = session.accept_uni() => panic!("accepted a QPACK stream: {:?}", res.map(drop)),
    }
    check_alive(session, peer).await;
}

/// Write several windows, which only completes if the session keeps reading.
async fn flood(stream: &mut (impl AsyncWrite + Unpin), name: &str) {
    let mut written = 0;
    while written < 8 * WINDOW as usize {
        written += tokio::time::timeout(Duration::from_secs(5), stream.write(&[0; 1024]))
            .await
            .unwrap_or_else(|_| panic!("{name} stream held unread after {written} bytes"))
            .unwrap();
    }
}

async fn check_alive(session: &Session, peer: &Peer) {
    assert!(session.close_reason().is_none());
    session.send_datagram(b"alive"[..].into()).unwrap();
    let datagram = tokio::time::timeout(Duration::from_secs(5), peer.read_datagram())
        .await
        .unwrap()
        .unwrap();
    assert!(datagram.ends_with(b"alive"));
}
