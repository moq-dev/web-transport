use super::*;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn blocked_writer_keeps_one_pending_probe() {
    let version = Version::QMux02;
    let mut config = Config::new(version);
    config.max_idle_timeout = 300;
    let (incoming, reader) = mpsc::channel(1);
    let (outgoing, mut written) = mpsc::channel(8);
    let (entered, mut writing) = mpsc::channel(1);
    let writable = Arc::new(Semaphore::new(0));
    let session = Session::new(
        BlockedTransport {
            incoming: reader,
            outgoing,
            writable: writable.clone(),
            entered,
        },
        true,
        config.clone(),
    );
    writing.recv().await.unwrap();
    send_frame(
        &incoming,
        version,
        Frame::TransportParameters(config.to_transport_params()),
    )
    .await;
    session.established().await.unwrap();

    // The first write spans two probe deadlines. As soon as it lands, a single
    // request should follow without waiting for the next timer wake.
    tokio::time::sleep(Duration::from_millis(200)).await;
    writable.add_permits(4);
    tokio::time::sleep(Duration::from_millis(1)).await;
    written.try_recv().unwrap(); // transport parameters
    let ping = written.try_recv().unwrap();
    assert!(matches!(Frame::decode(ping, version).unwrap(), Some(Frame::Ping(p)) if !p.response));
    assert!(written.is_empty());
}
