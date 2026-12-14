//! Trait conformance and quiche's poll waiter lifetime.

use std::{
    future::poll_fn,
    net::{Ipv4Addr, SocketAddr},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
};

use anyhow::{Context as _, Result};
use rcgen::{CertifiedKey, KeyPair};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use url::Url;
use web_transport_quiche::{ClientBuilder, ServerBuilder, Settings};
use web_transport_trait::poll::{RecvStream, SendStream, Session};

fn make_self_signed() -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)> {
    let CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()])
            .context("rcgen self-signed")?;

    let cert_der = CertificateDer::from(cert.der().to_vec());
    let key_bytes = KeyPair::serialize_der(&signing_key);
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_bytes));

    Ok((vec![cert_der], key_der))
}

fn client() -> ClientBuilder {
    let mut settings = Settings::default();
    settings.verify_peer = false;
    ClientBuilder::default().with_settings(settings)
}

/// A client and server session, already connected.
async fn pair() -> Result<(
    web_transport_quiche::Connection,
    web_transport_quiche::Connection,
)> {
    let (chain, key) = make_self_signed()?;

    let mut server = ServerBuilder::default()
        .with_bind::<SocketAddr>((Ipv4Addr::LOCALHOST, 0).into())?
        .with_single_cert(chain, key)?;

    let addr = *server
        .local_addrs()
        .first()
        .context("server has no local address")?;

    let server_task = tokio::spawn(async move {
        let request = server.accept().await?.context("no connection")?;
        anyhow::Ok(request.ok().await?)
    });

    let url = Url::parse(&format!("https://127.0.0.1:{}/", addr.port()))?;
    let client = client()
        .with_bind((Ipv4Addr::LOCALHOST, 0))?
        .connect(url)
        .await?
        .established()
        .await?;

    let server = server_task.await??;
    Ok((client, server))
}

#[path = "../../web-transport-trait/tests/conformance/mod.rs"]
mod conformance;
#[path = "../../web-transport-trait/tests/conformance/poll.rs"]
mod poll;

#[tokio::test]
async fn async_conformance() -> Result<()> {
    conformance::check(pair().await?, web_transport_trait::Error::session_error).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poll_conformance() -> Result<()> {
    poll::check(pair().await?).await;
    Ok(())
}

/// A waker whose `Arc` count the test watches: anything still holding a clone is
/// retaining this allocation. Not `Waker::noop`, which is a static and so cannot be
/// counted.
#[derive(Default)]
struct FlagWaker {
    woken: AtomicBool,
}

impl Wake for FlagWaker {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::SeqCst);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.store(true, Ordering::SeqCst);
    }
}

/// A poll that finishes must not keep the poller's waker.
///
/// The bridge from `Context` to a `kio::Waiter` has to retain the waiter while a poll is
/// pending, or the registration it made dies with the poll. Retaining it past a `Ready`
/// is a different thing entirely: the stream is done with that caller, but goes on
/// holding its waker — and so the polling task's allocation — until something polls it
/// again. A stream whose last read completed and then sat idle would hold one for the
/// rest of the connection.
///
/// Single-threaded on purpose: the driver releases the stream lock before it wakes the
/// waker it took, so on another worker the read can turn `Ready` while that in-flight
/// wake still holds a clone, which is not a retention.
#[tokio::test]
async fn a_finished_poll_releases_the_poller() -> Result<()> {
    let (mut client, mut server) = pair().await?;

    // An opening byte, so the stream reaches the peer and can be accepted.
    let mut send = poll_fn(|cx| client.poll_open_uni(cx)).await?;
    poll_fn(|cx| send.poll_write(cx, b"hi")).await?;

    let mut recv = poll_fn(|cx| server.poll_accept_uni(cx)).await?;
    let mut drained = [0u8; 2];
    assert_eq!(
        poll_fn(|cx| recv.poll_read(cx, &mut drained))
            .await?
            .context("stream ended early")?,
        2
    );

    // Poll until the read is ready, tracking only the waker that sees it through.
    let mut dst = [0u8; 16];
    let flag = Arc::new(FlagWaker::default());
    let waker = Waker::from(flag.clone());

    // Park first, so the waiter this poll retains is the one the `Ready` below has to
    // let go of. Nothing more has been sent and the stream is open, so this cannot be
    // ready yet.
    assert!(recv
        .poll_read(&mut Context::from_waker(&waker), &mut dst)
        .is_pending());

    poll_fn(|cx| send.poll_write(cx, b"done")).await?;

    loop {
        match recv.poll_read(&mut Context::from_waker(&waker), &mut dst) {
            Poll::Ready(res) => {
                assert_eq!(res?.context("stream ended early")?, 4);
                break;
            }
            // Not arrived yet: yield and retry, so the tracked waker is the one that
            // completes the read rather than one left parked.
            Poll::Pending => tokio::task::yield_now().await,
        }
    }

    // The test's own `Waker` counts too, so it goes first.
    drop(waker);
    assert_eq!(
        Arc::strong_count(&flag),
        1,
        "the finished read is still holding the poller's waker"
    );

    Ok(())
}
