use crate::Session;
use web_transport_trait::SendStream as _;

pub(super) const WINDOW: u32 = 1024;

pub(super) async fn check(session: &Session, peer: &<Session as std::ops::Deref>::Target) {
    let mut send = session.open_uni().await.unwrap();
    let payload: Vec<_> = (0..2 * WINDOW).map(|i| (i % 251) as u8).collect();
    let mut source = payload.as_slice();

    // Poll successive write_buf calls until flow control blocks, then cancel.
    // The raw stream has no header, so the entire window belongs to the payload.
    tokio::select! {
        biased;
        result = send.write_all_buf(&mut source) => panic!("expected a blocked write, got {result:?}"),
        () = std::future::ready(()) => {}
    }
    assert_eq!(source.len(), WINDOW as usize);

    let mut recv = peer.accept_uni().await.unwrap();
    let mut received = vec![0; WINDOW as usize];
    recv.read_exact(&mut received).await.unwrap();
    send.write_all_buf(&mut source).await.unwrap();
    send.finish().unwrap();
    received.extend(recv.read_to_end(WINDOW as usize).await.unwrap());
    assert_eq!(received, payload);
}
