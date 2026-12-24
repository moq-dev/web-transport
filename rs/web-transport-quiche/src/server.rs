use std::io;
use std::time::Duration;

use crate::handshakes::{self, Handshakes};
use crate::{ez, h3};

/// An error returned when receiving a new WebTransport session.
#[derive(thiserror::Error, Debug, Clone)]
pub enum ServerError {
    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] ez::ConnectionError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("settings error")]
    Settings(#[from] h3::SettingsError),

    /// The WebTransport CONNECT exchange failed.
    #[error("connect error")]
    Connect(#[from] h3::ConnectError),
}

/// Construct a WebTransport server using sane defaults.
pub struct ServerBuilder<M: ez::Metrics = ez::DefaultMetrics, S = ez::ServerInit> {
    inner: ez::ServerBuilder<M, S>,
    handshake_timeout: Option<Duration>,
}

impl Default for ServerBuilder<ez::DefaultMetrics> {
    fn default() -> Self {
        ServerBuilder::with_metrics(ez::DefaultMetrics)
    }
}

impl ServerBuilder<ez::DefaultMetrics, ez::ServerInit> {
    /// Create a new server builder with custom metrics.
    ///
    /// Use [ServerBuilder::default] if you don't care about metrics.
    pub fn with_metrics<M: ez::Metrics>(m: M) -> ServerBuilder<M, ez::ServerInit> {
        ServerBuilder {
            inner: ez::ServerBuilder::with_metrics(m),
            handshake_timeout: Some(handshakes::DEFAULT_TIMEOUT),
        }
    }
}

impl<M: ez::Metrics> ServerBuilder<M, ez::ServerInit> {
    /// Configure the server to use the provided QUIC listener.
    pub fn with_listener(
        self,
        listener: tokio_quiche::socket::QuicListener,
    ) -> ServerBuilder<M, ez::ServerWithListener> {
        ServerBuilder {
            inner: self.inner.with_listener(listener),
            handshake_timeout: self.handshake_timeout,
        }
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(
        self,
        socket: std::net::UdpSocket,
    ) -> io::Result<ServerBuilder<M, ez::ServerWithListener>> {
        Ok(ServerBuilder {
            inner: self.inner.with_socket(socket)?,
            handshake_timeout: self.handshake_timeout,
        })
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(
        self,
        addrs: A,
    ) -> io::Result<ServerBuilder<M, ez::ServerWithListener>> {
        Ok(ServerBuilder {
            inner: self.inner.with_bind(addrs)?,
            handshake_timeout: self.handshake_timeout,
        })
    }

    /// Use the provided [Settings](ez::Settings) instead of the defaults.
    pub fn with_settings(self, settings: ez::Settings) -> Self {
        Self {
            inner: self.inner.with_settings(settings),
            ..self
        }
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// See [ServerBuilder::with_keep_alive](ServerBuilder::<M, ez::ServerWithListener>::with_keep_alive).
    pub fn with_keep_alive(self, interval: std::time::Duration) -> Self {
        Self {
            inner: self.inner.with_keep_alive(interval),
            ..self
        }
    }

    /// Limit how long a client may take to complete its handshake, or `None` for no limit.
    ///
    /// Defaults to 30 seconds. See [`Server::with_handshake_timeout`].
    pub fn with_handshake_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.handshake_timeout = timeout;
        self
    }

    /// Enable UDP generic segmentation offload (GSO), on by default.
    ///
    /// See [ServerBuilder::with_gso](ServerBuilder::<M, ez::ServerWithListener>::with_gso).
    pub fn with_gso(self, enabled: bool) -> Self {
        Self {
            inner: self.inner.with_gso(enabled),
            ..self
        }
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ez::ClientAuth::None].
    pub fn with_client_auth(self, auth: ez::ClientAuth) -> Self {
        Self {
            inner: self.inner.with_client_auth(auth),
            ..self
        }
    }
}

impl<M: ez::Metrics> ServerBuilder<M, ez::ServerWithListener> {
    /// Configure the server to use the provided QUIC listener.
    ///
    /// The listener is used as-is: it carries its own capabilities and
    /// connection ID generator, so [ServerBuilder::with_gso] does not apply.
    pub fn with_listener(self, listener: tokio_quiche::socket::QuicListener) -> Self {
        Self {
            inner: self.inner.with_listener(listener),
            ..self
        }
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(self, socket: std::net::UdpSocket) -> io::Result<Self> {
        Ok(Self {
            inner: self.inner.with_socket(socket)?,
            ..self
        })
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(self, addrs: A) -> io::Result<Self> {
        Ok(Self {
            inner: self.inner.with_bind(addrs)?,
            ..self
        })
    }

    /// Use the provided [Settings](ez::Settings) instead of the defaults.
    ///
    /// **NOTE**: [Settings::verify_peer](ez::Settings::verify_peer) is ignored; use
    /// [ServerBuilder::with_client_auth] to verify client certificates.
    pub fn with_settings(self, settings: ez::Settings) -> Self {
        Self {
            inner: self.inner.with_settings(settings),
            ..self
        }
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// Disabled by default. A server usually wants to let idle clients time out
    /// rather than hold them open, so reach for this only when something in the
    /// path (a NAT or load balancer) drops silent flows sooner than
    /// [Settings::max_idle_timeout](ez::Settings::max_idle_timeout) would.
    pub fn with_keep_alive(self, interval: std::time::Duration) -> Self {
        Self {
            inner: self.inner.with_keep_alive(interval),
            ..self
        }
    }

    /// Limit how long a client may take to complete its handshake, or `None` for no limit.
    ///
    /// Defaults to 30 seconds. See [`Server::with_handshake_timeout`].
    pub fn with_handshake_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.handshake_timeout = timeout;
        self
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
        Self {
            inner: self.inner.with_gso(enabled),
            ..self
        }
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ez::ClientAuth::None].
    pub fn with_client_auth(self, auth: ez::ClientAuth) -> Self {
        Self {
            inner: self.inner.with_client_auth(auth),
            ..self
        }
    }

    /// Configure the server to use a static certificate for TLS.
    pub fn with_single_cert(
        self,
        chain: Vec<ez::CertificateDer<'static>>,
        key: ez::PrivateKeyDer<'static>,
    ) -> io::Result<Server> {
        let server = Server::new(self.inner.with_single_cert(chain, key)?);
        Ok(server.with_handshake_timeout(self.handshake_timeout))
    }

    /// Configure the server to use a dynamic certificate resolver for TLS.
    pub fn with_cert_resolver(
        self,
        resolver: std::sync::Arc<dyn ez::CertResolver>,
    ) -> io::Result<Server> {
        let server = Server::new(self.inner.with_cert_resolver(resolver)?);
        Ok(server.with_handshake_timeout(self.handshake_timeout))
    }
}

/// A WebTransport server that accepts new sessions.
pub struct Server {
    inner: ez::Server,
    handshakes: Handshakes<Result<h3::Request, ServerError>>,
}

impl Server {
    /// Wrap an underlying QUIC server, abstracting away the HTTP/3 handshake required for WebTransport.
    ///
    /// **Note**: The ALPN must be set to `h3`.
    pub fn new(inner: ez::Server) -> Self {
        Self {
            inner,
            handshakes: Default::default(),
        }
    }

    /// Limit how long a client may take to complete its handshake, or `None` for no limit.
    ///
    /// Defaults to 30 seconds. The handshake covers QUIC, the HTTP/3 SETTINGS exchange, and the
    /// CONNECT request, and the connection is closed when time runs out. Only time spent inside
    /// [`Self::accept`] counts, so a slow accept loop does not drop healthy clients.
    pub fn with_handshake_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.handshakes.set_timeout(timeout);
        self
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
        let mut handshakes = self.handshakes.drive();

        loop {
            tokio::select! {
                // Handshakes go first: there are only as many as the arrivals already taken,
                // whereas a steady stream of arrivals would never let them be polled.
                biased;
                Some(res) = handshakes.next() => {
                    match res {
                        Ok(session) => return Ok(Some(session)),
                        Err(err) => tracing::warn!("ignoring failed handshake: {:#}", anyhow::Error::new(err)),
                    }
                }
                Some(incoming) = async { self.inner.accept().await.transpose() } => {
                    let incoming = incoming.inspect_err(|_| handshakes.clear())?;
                    handshakes.push(async move {
                        let conn = incoming.accept().await?;
                        h3::Request::accept(conn).await
                    });
                }
                else => return Ok(None),
            }
        }
    }
}
