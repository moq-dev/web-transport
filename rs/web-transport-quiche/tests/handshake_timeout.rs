//! Handshake deadlines over real sockets.
//!
//! Tokio clocks are per runtime. Sockets run on [`IO`], where time passes normally because
//! tokio-quiche mixes its clock with Quiche's own. Only `Server::accept` runs on the test's
//! runtime, whose clock is frozen until the test advances it.

use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::LazyLock,
    time::Duration,
};

use anyhow::{bail, Context as _, Result};
use rcgen::CertifiedKey;
use rustls_pki_types::PrivatePkcs8KeyDer;
use tokio::time::advance;
use web_transport_proto::{ConnectRequest, Settings};
use web_transport_quiche::{ez, ClientBuilder, Server, ServerBuilder};

const LOCALHOST: (Ipv4Addr, u16) = (Ipv4Addr::LOCALHOST, 0);
const TIMEOUT: Duration = Duration::from_secs(10);

static IO: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("build runtime")
});

/// What a client needs to reach the server.
struct Net {
    addr: SocketAddr,
    /// Keeps a blocking task alive, which stops a paused clock from advancing by itself.
    _frozen: std::sync::mpsc::Sender<()>,
}

type Builder = ServerBuilder<ez::DefaultMetrics, ez::ServerWithListener>;

fn bind(configure: impl FnOnce(ServerBuilder) -> io::Result<Builder>) -> Result<(Server, Net)> {
    tokio::time::pause();
    let (frozen, wait) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || wait.recv());

    let CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    let key = PrivatePkcs8KeyDer::from(signing_key.serialize_der());
    let _io = IO.enter();
    let server = configure(ServerBuilder::default())?
        .with_single_cert(vec![cert.der().clone()], key.into())?;
    let net = Net {
        addr: *server.local_addrs().first().context("no address")?,
        _frozen: frozen,
    };
    Ok((server, net))
}

/// Verification is covered by verify.rs.
fn unverified() -> ez::Settings {
    let mut settings = ez::Settings::default();
    settings.verify_peer = false;
    settings
}

impl Net {
    fn url(&self, path: &str) -> Result<url::Url> {
        Ok(format!("https://{}/{path}", self.addr).parse()?)
    }

    /// Accept a well-behaved client connecting from scratch.
    async fn accept_healthy(&self, server: &mut Server) -> Result<()> {
        let client = ClientBuilder::new().with_settings(unverified());
        let url = self.url("healthy")?;
        let accept = async {
            let request = server.accept().await?.context("server closed")?;
            assert_eq!(request.url.path(), "/healthy");
            anyhow::Ok(request.ok().await?)
        };
        let connect = async {
            let connect = async { client.connect(url).await?.established().await };
            anyhow::Ok(IO.spawn(connect).await??)
        };
        tokio::try_join!(accept, connect)?;
        Ok(())
    }
}

/// A client that performs each step of the handshake by hand.
struct RawClient {
    conn: ez::Connection,
    /// Keeps the control and CONNECT streams open.
    streams: Vec<ez::SendStream>,
}

impl RawClient {
    /// Complete the QUIC handshake and wait for the server's SETTINGS, sending none.
    async fn connect(net: &Net) -> Result<Self> {
        let client = ez::ClientBuilder::new().with_settings(unverified());
        let port = net.addr.port();
        let connect = async move {
            let connecting = client.connect("127.0.0.1", port).await?;
            anyhow::Ok(connecting.established().await?)
        };
        let conn = IO.spawn(connect).await??;
        let mut control = conn.accept_uni().await?;
        Settings::read(&mut control).await?;
        Ok(Self {
            conn,
            streams: Vec::new(),
        })
    }

    async fn send_settings(&mut self) -> Result<()> {
        let mut settings = Settings::default();
        settings.enable_webtransport(1);
        let mut send = self.conn.open_uni().await?;
        settings.write(&mut send).await?;
        self.streams.push(send);
        Ok(())
    }

    /// Send SETTINGS and CONNECT, then accept the resulting request.
    async fn accept(&mut self, net: &Net, server: &mut Server) -> Result<()> {
        let url = net.url("raw")?;
        let connect = async {
            self.send_settings().await?;
            let (mut send, _recv) = self.conn.open_bi().await?;
            ConnectRequest::new(url).write(&mut send).await?;
            self.streams.push(send);
            anyhow::Ok(())
        };
        let accept = async { server.accept().await?.context("server closed") };
        let (_, request) = tokio::try_join!(connect, accept)?;
        assert_eq!(request.url.path(), "/raw");
        Ok(())
    }

    async fn assert_dropped(&self) {
        let err = self.conn.closed().await;
        assert!(matches!(err, ez::ConnectionError::Remote(..)), "{err:?}");
    }
}

/// Run `other` while the server accepts, expecting no request.
async fn accept_none<T>(
    server: &mut Server,
    other: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        // Enter `accept` first, so the clock counts whatever `other` advances.
        biased;
        _ = server.accept() => bail!("accept returned"),
        res = other => res,
    }
}

#[tokio::test]
async fn stalled_http3_handshakes_are_closed() -> Result<()> {
    let (mut server, net) = bind(|builder| {
        Ok(builder
            .with_bind(LOCALHOST)?
            .with_handshake_timeout(Some(TIMEOUT)))
    })?;

    let (before_settings, before_connect) = accept_none(&mut server, async {
        let before_settings = RawClient::connect(&net).await?;
        let mut before_connect = RawClient::connect(&net).await?;
        before_connect.send_settings().await?;
        Ok((before_settings, before_connect))
    })
    .await?;

    // Neither holds up another client, before or just short of the deadline.
    net.accept_healthy(&mut server).await?;
    accept_none(&mut server, async {
        advance(TIMEOUT - Duration::from_millis(100)).await;
        Ok(())
    })
    .await?;
    net.accept_healthy(&mut server).await?;
    assert!(!before_settings.conn.is_closed());
    assert!(!before_connect.conn.is_closed());

    accept_none(&mut server, async {
        // Step past the deadline, since Tokio rounds timers up to a whole millisecond.
        advance(Duration::from_millis(200)).await;
        before_settings.assert_dropped().await;
        before_connect.assert_dropped().await;
        Ok(())
    })
    .await?;
    net.accept_healthy(&mut server).await
}

#[tokio::test]
async fn slow_accept_loop_keeps_healthy_clients() -> Result<()> {
    let (server, net) = bind(|builder| builder.with_bind(LOCALHOST))?;
    // The setting can also change on a server that is already built.
    let mut server = server.with_handshake_timeout(Some(TIMEOUT));

    let mut client = accept_none(&mut server, RawClient::connect(&net)).await?;
    advance(10 * TIMEOUT).await;
    client.accept(&net, &mut server).await
}

/// The builder must carry the setting through both of its states.
#[tokio::test]
async fn timeout_can_be_disabled() -> Result<()> {
    let (mut server, net) =
        bind(|builder| builder.with_handshake_timeout(None).with_bind(LOCALHOST))?;
    let mut client = accept_none(&mut server, RawClient::connect(&net)).await?;
    accept_none(&mut server, async {
        advance(10 * TIMEOUT).await;
        Ok(())
    })
    .await?;
    client.accept(&net, &mut server).await
}
