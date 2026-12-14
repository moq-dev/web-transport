//! Per-stream send prioritization.
//!
//! The application sets an `i32` send order where higher is sent first, but quiche
//! schedules by an 8-bit urgency where *lower* is sent first. The connection
//! bridges the two by ranking its send streams, so this drives that ranking over a
//! real connection rather than the unit tests' in-memory bookkeeping: the streams
//! that finish first must be the ones that asked to.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, Result};
use futures::FutureExt;
use rcgen::{CertifiedKey, KeyPair};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::sync::mpsc;
use url::Url;
use web_transport_quiche::{ClientBuilder, ServerBuilder, Settings};

/// Enough streams that the scheduler has real choices to make.
const STREAMS: usize = 32;

/// Payload per stream.
///
/// The total stays under the default connection flow-control window (10MB) on
/// purpose: every stream can then buffer in full, so transmission order is quiche's
/// scheduling decision rather than a race for scarce send credit.
const PAYLOAD: usize = 256 * 1024;

/// The streams are split into two tiers of equal size, and the first [`CHECKED`]
/// completions must all come from the urgent one.
///
/// Streams in one urgency band round-robin. Compare tiers so the order of
/// reader tasks within a band cannot decide the outcome.
const CHECKED: usize = 8;

/// Send order for the urgent tier — the upper half of the tags. Far from the other
/// tier's 0 to show the value is ranked, not truncated to a `u8`.
const URGENT: i32 = 1_000_000;

/// Ceiling on the whole exchange.
///
/// Every await below is otherwise unbounded, so a stream that stalls would park
/// `finished.recv()` or a writer join forever and the failure would surface as
/// CI's job timeout rather than as this test. Generous enough that a loaded
/// runner won't trip it: 8MB over loopback is well under a second.
const TIMEOUT: Duration = Duration::from_secs(30);

fn make_self_signed() -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)> {
    let CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()])
            .context("rcgen self-signed")?;

    let cert_der = CertificateDer::from(cert.der().to_vec());
    let key_bytes = KeyPair::serialize_der(&signing_key);
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_bytes));

    Ok((vec![cert_der], key_der))
}

fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_test_writer()
        .try_init();
}

/// Each stream carries one repeated byte so the reader can name it without
/// depending on the order the streams arrive in.
fn tag(stream: usize) -> u8 {
    stream as u8
}

/// The upper half of the streams are the urgent tier.
fn is_urgent(stream: usize) -> bool {
    stream >= STREAMS / 2
}

/// Accept `STREAMS` unidirectional streams, reading each to EOF and reporting its
/// tag in *completion* order.
async fn spawn_server() -> Result<(SocketAddr, mpsc::UnboundedReceiver<u8>)> {
    let (chain, key) = make_self_signed()?;

    let bind: SocketAddr = (Ipv4Addr::LOCALHOST, 0).into();
    let mut server = ServerBuilder::default()
        .with_bind(bind)?
        .with_single_cert(chain, key)?;

    let addr = *server
        .local_addrs()
        .first()
        .context("server has no local address")?;

    let (done, finished) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        let request = server.accept().await?.context("server accept")?;
        let session = request.ok().await.context("server session")?;

        for _ in 0..STREAMS {
            let mut recv = session.accept_uni().await.context("accept uni")?;
            let done = done.clone();

            tokio::spawn(async move {
                let mut tag = None;
                let mut read = 0;
                let mut buf = [0u8; 8 * 1024];

                while let Some(n) = recv.read(&mut buf).await? {
                    if n == 0 {
                        break;
                    }
                    tag.get_or_insert(buf[0]);
                    read += n;
                }

                assert_eq!(read, PAYLOAD, "stream {tag:?} truncated");
                let _ = done.send(tag.context("stream carried no data")?);

                anyhow::Ok(())
            });
        }

        // Readers own streams, so retain the session until the client completes.
        session.closed().await;

        anyhow::Ok(())
    });

    Ok((addr, finished))
}

/// Streams that asked to go first do, even though quiche only has 256 urgencies to
/// spend and the send order is an `i32`.
#[tokio::test]
async fn higher_priority_finishes_first() -> Result<()> {
    tokio::time::timeout(TIMEOUT, run())
        .await
        .context("timed out waiting for the streams to complete")?
}

async fn run() -> Result<()> {
    init_tracing();

    let (addr, mut finished) = spawn_server().await?;

    let mut settings = Settings::default();
    settings.verify_peer = false;
    // Quiche also caps buffering by the available congestion window. Let one
    // packet of credit buffer the whole batch without changing the wire pacing.
    settings.send_capacity_factor = (STREAMS * PAYLOAD).div_ceil(1200) as f64;

    let session = ClientBuilder::default()
        .with_settings(settings)
        .with_bind((Ipv4Addr::LOCALHOST, 0))?
        .connect(Url::parse(&format!("https://127.0.0.1:{}/", addr.port()))?)
        .await?
        .established()
        .await
        .context("client handshake")?;

    // Open and rank every stream before writing any payload.
    //
    // The urgent tier is the *upper* half of the tags, so it is also the half opened
    // last: a backend ignoring priority drains roughly in stream-ID order, which is
    // the opposite of what's asserted below, so this cannot pass by accident.
    let mut streams = Vec::with_capacity(STREAMS);
    for stream in 0..STREAMS {
        let mut send = session.open_uni().await.context("open uni")?;
        send.set_priority(if is_urgent(stream) { URGENT } else { 0 });
        streams.push(send);
    }

    // On the current-thread runtime the driver cannot run until we yield.
    // A barrier only makes writers runnable and lets some drain before others run.
    for (stream, send) in streams.iter_mut().enumerate() {
        send.write_all(&vec![tag(stream); PAYLOAD])
            .now_or_never()
            .context("payload did not fit in the initial send buffer")??;
        send.finish()?;
    }

    let mut order = Vec::with_capacity(CHECKED);
    for _ in 0..CHECKED {
        order.push(finished.recv().await.context("stream never completed")?);
    }

    for mut send in streams {
        send.closed().await?;
    }

    for tag in &order {
        assert!(
            is_urgent(*tag as usize),
            "stream {tag} finished in the first {CHECKED} despite being in the low-priority tier: {order:?}"
        );
    }

    session.close(0, "bye");
    session.closed().await;
    Ok(())
}
