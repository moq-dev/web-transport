//! Included by each native backend's integration tests. Keep the bounds generic so
//! inherent methods cannot shadow the trait operations. Raw peers inject codes
//! the traits cannot send in the separate `peer_stream_codes` tests.

use bytes::Bytes;
use web_transport_trait::{Error, ReadAllError, RecvStream, SendStream, Session};

pub const CLOSE: (u32, &str) = (42, "done ✓");

pub fn stream_error(err: impl Error, expected: u32) {
    assert_eq!(err.stream_error(), Some(expected), "{err:?}");
    assert_eq!(err.session_error(), None, "{err:?}");
}

pub async fn check<S: Session>(
    (client, server): (S, S),
    decode_close: impl FnOnce(&S::Error) -> Option<(u32, String)>,
) {
    for (local, peer) in [(&client, &server), (&server, &client)] {
        let mut send = local.open_uni().await.unwrap();
        send.set_priority(7);
        send.write_chunk(Bytes::from_static(b"hello"))
            .await
            .unwrap();
        send.finish().unwrap();
        assert!(send.write(b"!").await.is_err());
        let mut recv = peer.accept_uni().await.unwrap();
        assert_eq!(recv.read_all(5).await.unwrap(), b"hello"[..]);
        recv.closed().await.unwrap();
        send.closed().await.unwrap();

        let (mut send, mut response) = local.open_bi().await.unwrap();
        send.write_all_buf(&mut &b"ping"[..]).await.unwrap();
        send.finish().unwrap();
        let (mut reply, mut request) = peer.accept_bi().await.unwrap();
        assert_eq!(request.read_all(4).await.unwrap(), b"ping"[..]);
        reply.write_all(b"pong").await.unwrap();
        reply.finish().unwrap();
        assert!(matches!(
            response.read_all(3).await,
            Err(ReadAllError::TooLong)
        ));
        assert_eq!(response.read_chunk(1).await.unwrap(), None);

        // Establish both halves before aborting. RESET_STREAM may discard queued
        // data, including the headers needed for the peer to accept the stream.
        let (mut send, mut response) = local.open_bi().await.unwrap();
        send.write_all(b"x").await.unwrap();
        let (mut reply, mut request) = peer.accept_bi().await.unwrap();
        assert_eq!(request.read_chunk(1).await.unwrap().unwrap(), b"x"[..]);
        reply.write_all(b"y").await.unwrap();
        assert_eq!(response.read_chunk(1).await.unwrap().unwrap(), b"y"[..]);

        request.stop(30);
        reply.reset(u32::MAX);
        stream_error(send.closed().await.unwrap_err(), 30);
        stream_error(send.write(b"!").await.unwrap_err(), 30);
        // At the limit a reset must not look like FIN or an oversized message.
        let err = response.read_all(0).await.unwrap_err();
        let ReadAllError::Read(err) = err else {
            panic!("{err:?}")
        };
        stream_error(err, u32::MAX);
        stream_error(response.closed().await.unwrap_err(), u32::MAX);

        let data = Bytes::from_static(b"datagram");
        assert!(local.max_datagram_size() >= data.len());
        local.send_datagram(data.clone()).unwrap();
        assert_eq!(peer.recv_datagram().await.unwrap(), data);
    }

    client.close(CLOSE.0, CLOSE.1);
    let err = server.closed().await;
    assert_eq!(err.stream_error(), None);
    assert_eq!(
        decode_close(&err),
        Some((CLOSE.0, CLOSE.1.into())),
        "{err:?}"
    );
}
