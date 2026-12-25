use super::*;
use std::{
    future::Future,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Wake, Waker},
    time::Duration,
};

struct WakeFlag(AtomicBool);

impl Wake for WakeFlag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn bind() -> NapiServer {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let key = PrivateKeyDer::from_pem_slice(cert.signing_key.serialize_pem().as_bytes()).unwrap();
    let server = web_transport_quinn::ServerBuilder::new()
        .with_addr("127.0.0.1:0".parse().unwrap())
        .with_certificate(vec![cert.cert.der().clone()], key)
        .unwrap();
    NapiServer::new(server).unwrap()
}

#[tokio::test]
async fn handshake_timeout_drops_a_stalled_client() {
    stalled_client_is_dropped(Some(10_000.0), Duration::from_secs(10)).await;
}

#[tokio::test]
async fn omitted_handshake_timeout_is_30_seconds() {
    stalled_client_is_dropped(None, Duration::from_secs(30)).await;
}

async fn stalled_client_is_dropped(handshake_timeout: Option<f64>, limit: Duration) {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let server = NapiServer::bind(
        "127.0.0.1:0".into(),
        cert.cert.pem().into_bytes().into(),
        cert.signing_key.serialize_pem().into_bytes().into(),
        Some(NapiServerOptions {
            // Well past both limits, so the test fails instead of hanging without a handshake timeout.
            idle_timeout: Some(120_000.0),
            handshake_timeout,
            ..Default::default()
        }),
    )
    .unwrap();
    let endpoint: quinn::Endpoint = (**server.inner.server.lock().await.as_ref().unwrap()).clone();

    // Deliver only a client's first packet, so its handshake cannot finish.
    let relay = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let url: url::Url = format!("https://{}", relay.local_addr().unwrap())
        .parse()
        .unwrap();
    let client = web_transport_quinn::ClientBuilder::new()
        .dangerous()
        .with_no_certificate_verification()
        .unwrap();
    let connecting = tokio::spawn(async move { client.connect(url).await });
    let mut packet = [0; 2048];
    let len = relay.recv(&mut packet).await.unwrap();
    connecting.abort();

    // From here Tokio skips to the next timer whenever this runtime has nothing else to do.
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    relay
        .send_to(&packet[..len], endpoint.local_addr().unwrap())
        .await
        .unwrap();

    let dropped = async {
        // Yielding keeps the clock still until the connection arrives.
        while endpoint.open_connections() == 0 {
            tokio::task::yield_now().await;
        }
        // NAPI's own runtime drives the endpoint, on another thread and the real clock, so wait
        // for it to see the connection end rather than guess how long it takes.
        endpoint.wait_idle().await;
    };
    tokio::select! {
        _ = server.accept() => panic!("accepted a stalled client"),
        _ = dropped => {}
    }

    // A closed connection drains for a few round trip estimates before it is gone.
    const DRAINING: Duration = Duration::from_secs(5);
    let elapsed = start.elapsed();
    assert!(
        (limit..limit + DRAINING).contains(&elapsed),
        "dropped after {elapsed:?}"
    );
}

#[tokio::test]
async fn close_wakes_pending_and_queued_accepts() {
    let server = bind();
    let wake = Arc::new(WakeFlag(AtomicBool::new(false)));
    let waker = Waker::from(wake.clone());
    let mut cx = Context::from_waker(&waker);
    let mut pending = std::pin::pin!(server.accept());
    let mut queued = std::pin::pin!(server.accept());

    assert!(pending.as_mut().poll(&mut cx).is_pending());
    // Prove that accept is suspended in native code holding the server, without a sleep.
    assert!(server.inner.server.try_lock().is_err());
    assert!(queued.as_mut().poll(&mut cx).is_pending());
    wake.0.store(false, Ordering::SeqCst);

    server.close();
    server.close();
    assert!(wake.0.load(Ordering::SeqCst));
    let (pending, queued) = tokio::join!(pending, queued);
    assert!(pending.unwrap().is_none());
    assert!(queued.unwrap().is_none());
    assert!(server.inner.server.try_lock().unwrap().is_none());
    assert!(server.accept().await.unwrap().is_none());
}

#[tokio::test]
async fn close_drops_an_idle_server() {
    let server = bind();
    server.close();
    assert!(server.inner.server.try_lock().unwrap().is_none());
    assert!(server.accept().await.unwrap().is_none());
}

#[tokio::test]
async fn close_drops_server_when_a_request_is_already_ready() {
    let server = bind();
    let mut guard = server.inner.server.lock().await;
    let backend = guard.as_mut().unwrap();
    let url: url::Url = format!("https://{}", backend.local_addr().unwrap())
        .parse()
        .unwrap();
    let client = web_transport_quinn::ClientBuilder::new()
        .dangerous()
        .with_no_certificate_verification()
        .unwrap();
    let connecting = tokio::spawn(async move { client.connect(url).await });
    let request = backend.accept().await.unwrap();

    // Reproduce close losing try_lock after accept has already selected a ready request.
    server.close();
    assert!(server.inner.server.try_lock().is_err());
    assert!(server
        .inner
        .finish_accept(guard, Some(request))
        .await
        .is_none());
    assert!(server.inner.server.try_lock().unwrap().is_none());
    assert!(connecting.await.unwrap().is_err());
}
