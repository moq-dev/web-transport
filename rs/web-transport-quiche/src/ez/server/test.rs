use super::*;

#[tokio::test]
async fn socket_failure_reaches_accept() {
    let (tx, rx) = mpsc::channel(1);
    let mut server = Server::new::<DefaultMetrics>(vec![rx.into()], vec![], None);
    tx.send(Err(io::ErrorKind::BrokenPipe.into()))
        .await
        .unwrap();
    drop(tx);

    let err = server.accept().await.err().expect("socket failure");
    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    assert!(server.accept().await.unwrap().is_none());
}

#[tokio::test]
async fn socket_failure_stops_other_listeners_before_webtransport_accept() {
    let (tx, rx) = mpsc::channel(1);
    let (other, idle) = mpsc::channel(1);
    let inner = Server::new::<DefaultMetrics>(vec![rx.into(), idle.into()], vec![], None);
    let mut server = crate::Server::new(inner);

    tx.send(Err(io::ErrorKind::ConnectionReset.into()))
        .await
        .unwrap();
    other.closed().await;
    let err = server.accept().await.err().expect("socket failure");
    assert_eq!(err.kind(), io::ErrorKind::ConnectionReset);
    assert!(server.accept().await.unwrap().is_none());
}

#[tokio::test]
async fn clean_shutdown_returns_none() {
    let (tx, rx) = mpsc::channel(1);
    let inner = Server::new::<DefaultMetrics>(vec![rx.into()], vec![], None);
    let mut server = crate::Server::new(inner);
    drop(tx);
    assert!(server.accept().await.unwrap().is_none());
}
