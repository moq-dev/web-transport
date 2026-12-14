use std::io;
use std::sync::Arc;

use futures::StreamExt;
use futures::{future::BoxFuture, stream::FuturesUnordered};

use crate::{ez, h3};

/// An error returned when receiving a new WebTransport session.
#[derive(thiserror::Error, Debug, Clone)]
pub enum ServerError {
    #[error("io error")]
    Io(#[source] Arc<std::io::Error>),

    #[error("connection error")]
    Connection(#[from] ez::ConnectionError),

    #[error("settings error")]
    Settings(#[from] h3::SettingsError),

    #[error("connect error")]
    Connect(#[from] h3::ConnectError),
}

impl From<std::io::Error> for ServerError {
    fn from(err: std::io::Error) -> Self {
        ServerError::Io(Arc::new(err))
    }
}

/// Construct a WebTransport server using sane defaults.
pub struct ServerBuilder<M: ez::Metrics = ez::DefaultMetrics, S = ez::ServerInit>(
    ez::ServerBuilder<M, S>,
);

impl Default for ServerBuilder<ez::DefaultMetrics> {
    fn default() -> Self {
        Self(ez::ServerBuilder::default())
    }
}

impl ServerBuilder<ez::DefaultMetrics, ez::ServerInit> {
    /// Create a new server builder with custom metrics.
    ///
    /// Use [ServerBuilder::default] if you don't care about metrics.
    pub fn with_metrics<M: ez::Metrics>(m: M) -> ServerBuilder<M, ez::ServerInit> {
        ServerBuilder(ez::ServerBuilder::with_metrics(m))
    }
}

impl<M: ez::Metrics> ServerBuilder<M, ez::ServerInit> {
    /// Configure the server to use the provided QUIC listener.
    pub fn with_listener(
        self,
        listener: tokio_quiche::socket::QuicListener,
    ) -> ServerBuilder<M, ez::ServerWithListener> {
        ServerBuilder::<M, ez::ServerWithListener>(self.0.with_listener(listener))
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(
        self,
        socket: std::net::UdpSocket,
    ) -> io::Result<ServerBuilder<M, ez::ServerWithListener>> {
        Ok(ServerBuilder::<M, ez::ServerWithListener>(
            self.0.with_socket(socket)?,
        ))
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(
        self,
        addrs: A,
    ) -> io::Result<ServerBuilder<M, ez::ServerWithListener>> {
        Ok(ServerBuilder::<M, ez::ServerWithListener>(
            self.0.with_bind(addrs)?,
        ))
    }

    /// Use the provided [Settings](ez::Settings) instead of the defaults.
    pub fn with_settings(self, settings: ez::Settings) -> Self {
        Self(self.0.with_settings(settings))
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// See [ServerBuilder::with_keep_alive](ServerBuilder::<M, ez::ServerWithListener>::with_keep_alive).
    pub fn with_keep_alive(self, interval: std::time::Duration) -> Self {
        Self(self.0.with_keep_alive(interval))
    }

    /// Enable UDP generic segmentation offload (GSO), on by default.
    ///
    /// See [ServerBuilder::with_gso](ServerBuilder::<M, ez::ServerWithListener>::with_gso).
    pub fn with_gso(self, enabled: bool) -> Self {
        Self(self.0.with_gso(enabled))
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ez::ClientAuth::None].
    pub fn with_client_auth(self, auth: ez::ClientAuth) -> Self {
        Self(self.0.with_client_auth(auth))
    }
}

impl<M: ez::Metrics> ServerBuilder<M, ez::ServerWithListener> {
    /// Configure the server to use the provided QUIC listener.
    ///
    /// The listener is used as-is: it carries its own capabilities and
    /// connection ID generator, so [ServerBuilder::with_gso] does not apply.
    pub fn with_listener(self, listener: tokio_quiche::socket::QuicListener) -> Self {
        Self(self.0.with_listener(listener))
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(self, socket: std::net::UdpSocket) -> io::Result<Self> {
        Ok(Self(self.0.with_socket(socket)?))
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(self, addrs: A) -> io::Result<Self> {
        Ok(Self(self.0.with_bind(addrs)?))
    }

    /// Use the provided [Settings](ez::Settings) instead of the defaults.
    ///
    /// **NOTE**: [Settings::verify_peer](ez::Settings::verify_peer) is ignored; use
    /// [ServerBuilder::with_client_auth] to verify client certificates.
    pub fn with_settings(self, settings: ez::Settings) -> Self {
        Self(self.0.with_settings(settings))
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// Disabled by default. A server usually wants to let idle clients time out
    /// rather than hold them open, so reach for this only when something in the
    /// path (a NAT or load balancer) drops silent flows sooner than
    /// [Settings::max_idle_timeout](ez::Settings::max_idle_timeout) would.
    pub fn with_keep_alive(self, interval: std::time::Duration) -> Self {
        Self(self.0.with_keep_alive(interval))
    }

    /// Enable UDP generic segmentation offload (GSO), on by default.
    ///
    /// GSO cuts syscall overhead at high throughput by handing the kernel
    /// several packets at once, but some NICs and virtual network stacks
    /// mishandle it. Turn it off if large sends are being dropped.
    ///
    /// This applies to sockets from [ServerBuilder::with_socket] and
    /// [ServerBuilder::with_bind] only, not to a [ServerBuilder::with_listener]
    /// listener. Only Linux supports GSO; elsewhere this does nothing.
    pub fn with_gso(self, enabled: bool) -> Self {
        Self(self.0.with_gso(enabled))
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ez::ClientAuth::None].
    pub fn with_client_auth(self, auth: ez::ClientAuth) -> Self {
        Self(self.0.with_client_auth(auth))
    }

    /// Configure the server to use a static certificate for TLS.
    pub fn with_single_cert(
        self,
        chain: Vec<ez::CertificateDer<'static>>,
        key: ez::PrivateKeyDer<'static>,
    ) -> io::Result<Server<M>> {
        Ok(Server::new(self.0.with_single_cert(chain, key)?))
    }

    /// Configure the server to use a dynamic certificate resolver for TLS.
    pub fn with_cert_resolver(
        self,
        resolver: std::sync::Arc<dyn ez::CertResolver>,
    ) -> io::Result<Server<M>> {
        Ok(Server::new(self.0.with_cert_resolver(resolver)?))
    }
}

/// A WebTransport server that accepts new sessions.
pub struct Server<M: ez::Metrics = ez::DefaultMetrics> {
    inner: ez::Server<M>,
    accept: FuturesUnordered<BoxFuture<'static, Result<h3::Request, ServerError>>>,
}

impl<M: ez::Metrics> Server<M> {
    /// Wrap an underlying QUIC server, abstracting away the HTTP/3 handshake required for WebTransport.
    ///
    /// **Note**: The ALPN must be set to `h3`.
    pub fn new(inner: ez::Server<M>) -> Self {
        Self {
            inner,
            accept: Default::default(),
        }
    }

    /// Returns the local addresses of all listeners.
    pub fn local_addrs(&self) -> &[std::net::SocketAddr] {
        self.inner.local_addrs()
    }

    /// Accept a new WebTransport session [h3::Request] from a client.
    ///
    /// Returns [h3::Request] which allows the server to inspect the URL and decide whether to accept or reject the session.
    /// A listener failure stops all listeners and returns the error once.
    /// Returns `Ok(None)` when the server has shut down.
    pub async fn accept(&mut self) -> io::Result<Option<h3::Request>> {
        loop {
            tokio::select! {
                Some(incoming) = async { self.inner.accept().await.transpose() } => {
                    let incoming = incoming.inspect_err(|_| self.accept.clear())?;
                    self.accept.push(Box::pin(async move {
                        let conn = incoming.accept().await?;
                        h3::Request::accept(conn).await
                    }));
                }
                Some(res) = self.accept.next() => {
                    match res {
                        Ok(session) => return Ok(Some(session)),
                        Err(err) => tracing::warn!("ignoring failed handshake: {:#}", anyhow::Error::new(err)),
                    }
                }
                else => return Ok(None),
            }
        }
    }
}
