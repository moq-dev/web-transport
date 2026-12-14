//! Poll-only counterpart to the async suite. No async trait bounds or adapters.

use std::future::poll_fn;
use web_transport_trait::{
    poll::{RecvStream, SendStream, Session},
    Error,
};

use super::conformance::{stream_error, CLOSE};

async fn write(send: &mut impl SendStream, mut data: &[u8]) {
    while !data.is_empty() {
        let before = data.len();
        let n = poll_fn(|cx| send.poll_write_buf(cx, &mut data))
            .await
            .unwrap();
        assert!(n > 0);
        assert_eq!(before - data.len(), n);
    }
}

async fn read(recv: &mut impl RecvStream, mut expected: &[u8]) {
    while !expected.is_empty() {
        let chunk = poll_fn(|cx| recv.poll_read_chunk(cx, expected.len()))
            .await
            .unwrap()
            .unwrap();
        assert!(!chunk.is_empty());
        expected = expected.strip_prefix(&chunk[..]).expect("unexpected data");
    }
}

pub async fn check<S: Session>((mut client, mut server): (S, S)) {
    direction(&mut client, &mut server).await;
    direction(&mut server, &mut client).await;

    client.close(CLOSE.0, CLOSE.1);
    let err = poll_fn(|cx| server.poll_closed(cx)).await;
    assert_eq!(err.stream_error(), None);
    assert_eq!(
        err.session_error(),
        Some((CLOSE.0, CLOSE.1.into())),
        "{err:?}"
    );
}

async fn direction<S: Session>(local: &mut S, peer: &mut S) {
    let mut send = poll_fn(|cx| local.poll_open_uni(cx)).await.unwrap();
    send.set_priority(7);
    assert_eq!(poll_fn(|cx| send.poll_write(cx, b"h")).await.unwrap(), 1);
    write(&mut send, b"ello").await;
    send.finish().unwrap();
    assert!(poll_fn(|cx| send.poll_write(cx, b"!")).await.is_err());
    let mut recv = poll_fn(|cx| peer.poll_accept_uni(cx)).await.unwrap();
    let mut first = [0];
    assert_eq!(
        poll_fn(|cx| recv.poll_read(cx, &mut first)).await.unwrap(),
        Some(1)
    );
    assert_eq!(&first, b"h");
    read(&mut recv, b"ello").await;
    assert_eq!(
        poll_fn(|cx| recv.poll_read(cx, &mut [0])).await.unwrap(),
        None
    );
    poll_fn(|cx| recv.poll_closed(cx)).await.unwrap();
    poll_fn(|cx| send.poll_closed(cx)).await.unwrap();

    let (mut send, mut response) = poll_fn(|cx| local.poll_open_bi(cx)).await.unwrap();
    write(&mut send, b"ping").await;
    let (mut reply, mut request) = poll_fn(|cx| peer.poll_accept_bi(cx)).await.unwrap();
    read(&mut request, b"ping").await;
    write(&mut reply, b"pong").await;
    read(&mut response, b"pong").await;

    // Both halves have delivered data, so neither abort can race stream setup.
    request.stop(30);
    reply.reset(u32::MAX);
    stream_error(poll_fn(|cx| send.poll_closed(cx)).await.unwrap_err(), 30);
    stream_error(
        poll_fn(|cx| send.poll_write(cx, b"!")).await.unwrap_err(),
        30,
    );
    stream_error(
        poll_fn(|cx| response.poll_read(cx, &mut [0]))
            .await
            .unwrap_err(),
        u32::MAX,
    );
    stream_error(
        poll_fn(|cx| response.poll_closed(cx)).await.unwrap_err(),
        u32::MAX,
    );

    let data = b"datagram";
    assert!(local.max_datagram_size() >= data.len());
    poll_fn(|cx| local.poll_send_datagram(cx, data))
        .await
        .unwrap();
    assert_eq!(
        poll_fn(|cx| peer.poll_recv_datagram(cx)).await.unwrap(),
        data[..]
    );
}
