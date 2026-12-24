//! Handshake deadlines over real sockets, for the matching Quinn and Noq servers.
//!
//! Tokio's clock only moves when a test advances it, so packets always arrive in no time.

use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use anyhow::{Context as _, Result};
use rcgen::{CertifiedKey, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::time::advance;
use web_transport_proto::{ConnectRequest, Settings};

use crate::{
    backend::{ClientBuilder, Server, ServerBuilder, Session},
    quic,
};

/// Shorter than the 30 second idle timeout, which would close a stalled connection by itself.
const TIMEOUT: Duration = Duration::from_secs(10);

/// What a client needs to reach the server.
struct Net {
    addr: SocketAddr,
    chain: Vec<CertificateDer<'static>>,
    /// Keeps a blocking task alive, which stops a paused clock from advancing by itself.
    _frozen: std::sync::mpsc::Sender<()>,
}

/// Bind a server on a frozen clock.
fn bind(configure: impl FnOnce(ServerBuilder) -> ServerBuilder) -> Result<(Server, Net)> {
    tokio::time::pause();
    let (frozen, wait) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || wait.recv());

    let CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()])?;
    let chain = vec![cert.der().clone()];
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KeyPair::serialize_der(
        &signing_key,
    )));

    let server = configure(ServerBuilder::new().with_addr((Ipv4Addr::LOCALHOST, 0).into()))
        .with_certificate(chain.clone(), key)?;
    let net = Net {
        addr: server.local_addr()?,
        chain,
        _frozen: frozen,
    };
    Ok((server, net))
}

impl Net {
    fn url(&self, path: &str) -> Result<url::Url> {
        Ok(format!("https://{}/{path}", self.addr).parse()?)
    }

    /// Accept a well-behaved client connecting from scratch, returning both ends.
    async fn accept_healthy(&self, server: &mut Server) -> Result<(Session, Session)> {
        let client = ClientBuilder::new().with_server_certificates(self.chain.clone())?;
        let url = self.url("healthy")?;
        let accept = async {
            let request = server.accept().await.context("server closed")?;
            assert_eq!(request.url.path(), "/healthy");
            anyhow::Ok(request.ok().await?)
        };
        let connect = async { anyhow::Ok(client.connect(url).await?) };
        tokio::try_join!(accept, connect)
    }
}

/// A client that performs each step of the handshake by hand.
struct RawClient {
    conn: quic::Connection,
    _endpoint: quic::Endpoint,
    /// Keeps the control and CONNECT streams open.
    streams: Vec<quic::SendStream>,
}

impl RawClient {
    /// Complete the QUIC handshake and wait for the server's SETTINGS, sending none.
    async fn connect(net: &Net) -> Result<Self> {
        let endpoint = crate::raw_endpoint(net.chain.clone())?;
        let conn = endpoint.connect(net.addr, "localhost")?.await?;
        let mut control = conn.accept_uni().await?;
        Settings::read(&mut control).await?;
        Ok(Self {
            conn,
            _endpoint: endpoint,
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
        let accept = async { server.accept().await.context("server closed") };
        let (_, request) = tokio::try_join!(connect, accept)?;
        assert_eq!(request.url.path(), "/raw");
        Ok(())
    }

    async fn assert_dropped(&self) {
        let err = self.conn.closed().await;
        assert!(
            matches!(err, quic::ConnectionError::ApplicationClosed(_)),
            "{err:?}"
        );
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
        _ = server.accept() => anyhow::bail!("accept returned"),
        res = other => res,
    }
}

#[tokio::test]
async fn stalled_http3_handshakes_are_closed() -> Result<()> {
    let (mut server, net) = bind(|builder| builder.with_handshake_timeout(Some(TIMEOUT)))?;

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
    assert!(before_settings.conn.close_reason().is_none());
    assert!(before_connect.conn.close_reason().is_none());

    accept_none(&mut server, async {
        // Step past the deadline, since Tokio rounds timers up to a whole millisecond.
        advance(Duration::from_millis(200)).await;
        before_settings.assert_dropped().await;
        before_connect.assert_dropped().await;
        Ok(())
    })
    .await?;
    net.accept_healthy(&mut server).await?;
    Ok(())
}

/// `receive_window.rs` covers the other limit of the same default server.
#[tokio::test]
async fn default_server_drops_only_the_stalled_client_after_30_seconds() -> Result<()> {
    const DEFAULT: Duration = Duration::from_secs(30);
    let (mut server, net) = bind(|builder| builder)?;
    let mut stalled = accept_none(&mut server, RawClient::connect(&net)).await?;

    // Traffic halfway keeps the equally long idle timeout from closing the connection first.
    accept_none(&mut server, async {
        advance(DEFAULT / 2).await;
        stalled.send_settings().await
    })
    .await?;
    let (accepted, connected) = net.accept_healthy(&mut server).await?;

    accept_none(&mut server, async {
        advance(DEFAULT / 2 - Duration::from_millis(100)).await;
        Ok(())
    })
    .await?;
    net.accept_healthy(&mut server).await?;
    assert!(stalled.conn.close_reason().is_none());

    accept_none(&mut server, async {
        advance(Duration::from_millis(200)).await;
        Ok(())
    })
    .await?;
    // The close arrives within another client's round trips. Waiting for it instead would
    // hang on the frozen clock if it never came.
    net.accept_healthy(&mut server).await?;
    assert!(stalled.conn.close_reason().is_some());
    stalled.assert_dropped().await;

    accept_none(&mut server, async {
        // An established session outlives the deadline.
        let mut send = connected.open_uni().await?;
        send.write_all(b"alive").await?;
        send.finish()?;
        let mut recv = accepted.accept_uni().await?;
        assert_eq!(recv.read_to_end(16).await?, b"alive");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn stalled_quic_handshake_is_closed() -> Result<()> {
    let (mut server, net) = bind(|builder| builder.with_handshake_timeout(Some(TIMEOUT)))?;
    let endpoint = (*server).clone();

    // Deliver only a client's first packet, so its QUIC handshake cannot finish.
    let relay = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let client = crate::raw_endpoint(net.chain.clone())?;
    let _connecting = client.connect(relay.local_addr()?, "localhost")?;
    let mut packet = [0; 2048];
    let len = relay.recv(&mut packet).await?;
    relay.send_to(&packet[..len], net.addr).await?;

    accept_none(&mut server, async {
        while endpoint.open_connections() == 0 {
            tokio::task::yield_now().await;
        }
        advance(TIMEOUT - Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(endpoint.open_connections(), 1);

        // Closing takes a few more round trip estimates, still well before the idle timeout.
        for _ in 0..10 {
            advance(Duration::from_secs(1)).await;
            tokio::task::yield_now().await;
        }
        assert_eq!(endpoint.open_connections(), 0);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn slow_accept_loop_keeps_healthy_clients() -> Result<()> {
    let (server, net) = bind(|builder| builder)?;
    // A manually constructed server takes the setting too.
    let mut server = Server::new((*server).clone()).with_handshake_timeout(Some(TIMEOUT));

    let mut client = accept_none(&mut server, RawClient::connect(&net)).await?;
    advance(2 * TIMEOUT).await;
    client.accept(&net, &mut server).await
}

#[tokio::test]
async fn timeout_can_be_disabled() -> Result<()> {
    let (mut server, net) = bind(|builder| builder.with_handshake_timeout(None))?;
    let mut client = accept_none(&mut server, RawClient::connect(&net)).await?;
    accept_none(&mut server, async {
        advance(Duration::from_secs(29)).await;
        Ok(())
    })
    .await?;
    client.accept(&net, &mut server).await
}
