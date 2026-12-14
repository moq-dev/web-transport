use super::*;
use crate::Ping;
use web_transport_trait::{SendStream as _, Session as _};

async fn pair() -> (Session, Peer) {
    let version = Version::QMux02;
    let mut params = Config::new(version).to_transport_params();
    params.max_idle_timeout = 300;
    let (session, peer) = scripted_session(version, params, false);
    session.established().await.unwrap();
    (session, peer)
}

#[tokio::test(start_paused = true)]
async fn one_way_sender_probes_a_quiet_receiver() {
    let (session, peer) = pair().await;
    let mut stream = session.open_uni().await.unwrap();
    // Three idle windows, all before the independent one-second RTT probe.
    for sequence in 0..10 {
        for _ in 0..3 {
            stream.write(b"x").await.unwrap();
            tokio::time::sleep(Duration::from_millis(31)).await;
        }
        assert!(peer
            .received()
            .iter()
            .any(|frame| matches!(frame, Frame::Ping(p) if !p.response && p.sequence == sequence)));
        peer.send(Frame::Ping(Ping {
            sequence,
            response: true,
        }));
    }
}

#[tokio::test(start_paused = true)]
async fn quiet_receiver_pings_a_one_way_sender() {
    let (session, peer) = pair().await;
    // A 0.7.x sender never probes while busy and needs to hear from us.
    for _ in 0..4 {
        peer.send(Frame::Datagram(Bytes::from_static(b"x").into()));
        tokio::time::sleep(Duration::from_millis(26)).await;
    }
    assert!(peer
        .received()
        .iter()
        .any(|frame| matches!(frame, Frame::Ping(p) if !p.response)));
    drop(session);
}
