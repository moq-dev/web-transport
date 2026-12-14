use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use std::{io, marker::PhantomData};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_quiche::quic::SimpleConnectionIdGenerator;
use tokio_quiche::settings::{CertificateKind, Hooks, TlsCertificatePaths};
use tokio_quiche::socket::QuicListener;

use rustls_pki_types::{CertificateDer, PrivateKeyDer};

use crate::ez::socket::capabilities;
use crate::ez::tls::{DynamicCertHook, StaticCertHook};
use crate::ez::DriverState;

use super::client::DGRAM_CHANNEL_CAPACITY;
use super::{
    CertResolver, ClientAuth, Connection, ConnectionError, DefaultMetrics, Driver, Lock, Metrics,
    Settings,
};

/// Used with [ServerBuilder] to require specific parameters.
#[derive(Default)]
pub struct ServerInit {}

/// Used with [ServerBuilder] to require at least one listener.
#[derive(Default)]
pub struct ServerWithListener {
    listeners: Vec<Listener>,
}

/// A listener, in insertion order so [Server::local_addrs] matches the order the
/// caller added them.
enum Listener {
    /// Supplied by the caller and used as-is.
    Ready(QuicListener),
    /// Opened by us. It stays a bare socket until the build step, the first
    /// point where every option affecting it is known.
    Socket(tokio::net::UdpSocket),
}

/// Construct a QUIC server using sane defaults.
pub struct ServerBuilder<M: Metrics = DefaultMetrics, S = ServerInit> {
    settings: Settings,
    metrics: M,
    state: S,
    alpn: Vec<Vec<u8>>,
    keep_alive: Option<Duration>,
    gso: bool,
    client_auth: ClientAuth,
}

impl Default for ServerBuilder<DefaultMetrics> {
    fn default() -> Self {
        Self::with_metrics(DefaultMetrics)
    }
}

impl ServerBuilder<DefaultMetrics, ServerInit> {
    /// Create a new server builder with custom metrics.
    ///
    /// Use [ServerBuilder::default] if you don't care about metrics.
    pub fn with_metrics<M: Metrics>(m: M) -> ServerBuilder<M, ServerInit> {
        ServerBuilder {
            settings: Settings::default(),
            metrics: m,
            state: ServerInit {},
            alpn: Vec::new(),
            keep_alive: None,
            gso: true,
            client_auth: ClientAuth::None,
        }
    }
}

impl<M: Metrics> ServerBuilder<M, ServerInit> {
    fn next(self) -> ServerBuilder<M, ServerWithListener> {
        ServerBuilder {
            settings: self.settings,
            metrics: self.metrics,
            state: ServerWithListener::default(),
            alpn: self.alpn,
            keep_alive: self.keep_alive,
            gso: self.gso,
            client_auth: self.client_auth,
        }
    }

    /// Configure the server to use the provided QUIC listener.
    pub fn with_listener(self, listener: QuicListener) -> ServerBuilder<M, ServerWithListener> {
        self.next().with_listener(listener)
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(
        self,
        socket: std::net::UdpSocket,
    ) -> io::Result<ServerBuilder<M, ServerWithListener>> {
        self.next().with_socket(socket)
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(
        self,
        addrs: A,
    ) -> io::Result<ServerBuilder<M, ServerWithListener>> {
        self.next().with_bind(addrs)
    }

    /// Use the provided [Settings] instead of the defaults.
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// See [ServerBuilder::with_keep_alive](ServerBuilder::<M, ServerWithListener>::with_keep_alive).
    pub fn with_keep_alive(mut self, interval: Duration) -> Self {
        self.keep_alive = Some(interval);
        self
    }

    /// Enable UDP generic segmentation offload (GSO), on by default.
    ///
    /// See [ServerBuilder::with_gso](ServerBuilder::<M, ServerWithListener>::with_gso).
    pub fn with_gso(mut self, enabled: bool) -> Self {
        self.gso = enabled;
        self
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ClientAuth::None].
    pub fn with_client_auth(mut self, auth: ClientAuth) -> Self {
        self.client_auth = auth;
        self
    }
}

impl<M: Metrics> ServerBuilder<M, ServerWithListener> {
    /// Configure the server to use the provided QUIC listener.
    ///
    /// The listener is used as-is: it carries its own capabilities and
    /// connection ID generator, so [ServerBuilder::with_gso] does not apply.
    pub fn with_listener(mut self, listener: QuicListener) -> Self {
        self.state.listeners.push(Listener::Ready(listener));
        self
    }

    /// Listen for incoming packets on the given socket.
    pub fn with_socket(mut self, socket: std::net::UdpSocket) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        let socket = tokio::net::UdpSocket::from_std(socket)?;
        self.state.listeners.push(Listener::Socket(socket));
        Ok(self)
    }

    /// Listen for incoming packets on the given address.
    pub fn with_bind<A: std::net::ToSocketAddrs>(self, addrs: A) -> io::Result<Self> {
        // We use std to avoid async
        let socket = std::net::UdpSocket::bind(addrs)?;
        self.with_socket(socket)
    }

    /// Use the provided [Settings] instead of the defaults.
    ///
    /// **NOTE**: [Settings::verify_peer] is ignored; use [ServerBuilder::with_client_auth]
    /// to verify client certificates.
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// Send a PING to each client on this interval, keeping idle connections alive.
    ///
    /// Disabled by default. A server usually wants to let idle clients time out
    /// rather than hold them open, so reach for this only when something in the
    /// path (a NAT or load balancer) drops silent flows sooner than
    /// [Settings::max_idle_timeout] would.
    pub fn with_keep_alive(mut self, interval: Duration) -> Self {
        self.keep_alive = Some(interval);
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
    pub fn with_gso(mut self, enabled: bool) -> Self {
        self.gso = enabled;
        self
    }

    /// Authenticate clients with mTLS.
    ///
    /// Defaults to [ClientAuth::None].
    pub fn with_client_auth(mut self, auth: ClientAuth) -> Self {
        self.client_auth = auth;
        self
    }

    /// Configure the server to use a static certificate for TLS.
    pub fn with_single_cert(
        mut self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> io::Result<Server<M>> {
        self.client_auth.validate()?;

        let alpn = std::mem::take(&mut self.alpn);
        let client_auth = std::mem::take(&mut self.client_auth);
        let hook = StaticCertHook {
            chain,
            key,
            alpn,
            client_auth,
        };

        self.build_with_hook(Arc::new(hook))
    }

    /// Configure the server to use a dynamic certificate resolver for TLS.
    pub fn with_cert_resolver(mut self, resolver: Arc<dyn CertResolver>) -> io::Result<Server<M>> {
        self.client_auth.validate()?;

        let alpn = std::mem::take(&mut self.alpn);
        let client_auth = std::mem::take(&mut self.client_auth);
        let hook = DynamicCertHook {
            resolver,
            alpn,
            client_auth,
        };

        self.build_with_hook(Arc::new(hook))
    }

    fn build_with_hook(
        mut self,
        hook: Arc<dyn tokio_quiche::quic::ConnectionHook + Send + Sync>,
    ) -> io::Result<Server<M>> {
        // quiche applies `verify_peer` *after* the hook and would overwrite the
        // verification mode installed there, downgrading a required client
        // certificate to an optional one. On a server the same knob is expressed
        // by [ClientAuth], which the hook has already applied.
        self.settings.verify_peer = false;

        // ConnectionHook is only invoked when tls_cert is set, so we provide a dummy.
        let dummy_tls = TlsCertificatePaths {
            cert: "",
            private_key: "",
            kind: CertificateKind::X509,
        };

        let hooks = Hooks {
            connection_hook: Some(hook),
        };

        let listeners: Vec<QuicListener> = self
            .state
            .listeners
            .into_iter()
            .map(|listener| match listener {
                Listener::Ready(listener) => listener,
                Listener::Socket(socket) => QuicListener {
                    capabilities: capabilities(&socket, self.gso),
                    socket,
                    cid_generator: Arc::new(SimpleConnectionIdGenerator),
                },
            })
            .collect();

        // Capture local addresses before the listeners are consumed.
        let local_addrs: Vec<SocketAddr> = listeners
            .iter()
            .map(|l| l.socket.local_addr())
            .collect::<io::Result<_>>()?;

        let params = tokio_quiche::ConnectionParams::new_server(self.settings, dummy_tls, hooks);
        let server = tokio_quiche::listen_with_capabilities(listeners, params, self.metrics)?;
        Ok(Server::new(server, local_addrs, self.keep_alive))
    }
}

/// An incoming QUIC connection whose TLS handshake is still in flight.
///
/// Only the addresses are known at this point, which is enough to [reject](Incoming::reject)
/// a peer without paying for a handshake. Everything the handshake establishes —
/// ALPN, SNI, peer certificates — lives on the [Connection] returned by
/// [Incoming::accept], because none of it exists yet: the ClientHello is still an
/// unparsed packet.
///
/// To choose a certificate or refuse a connection based on SNI, use
/// [ServerBuilder::with_cert_resolver], which runs while the handshake is in
/// progress — the last point where the server can still decide.
pub struct Incoming {
    connection: Connection,
    driver: Lock<DriverState>,
}

impl Incoming {
    /// Returns the peer's socket address.
    pub fn peer_addr(&self) -> SocketAddr {
        self.connection.peer_addr()
    }

    /// Returns the local socket address for this connection.
    pub fn local_addr(&self) -> SocketAddr {
        self.connection.local_addr()
    }

    /// Reject the connection with an error code and reason.
    ///
    /// This is equivalent to [Connection::close].
    pub fn reject(self, code: u64, reason: &str) {
        self.connection.close(code, reason);
    }

    /// Accept the connection, waiting for the TLS handshake to complete.
    ///
    /// Returns the connection once the handshake is complete, or an error if the connection
    /// is closed before the handshake finishes.
    pub async fn accept(self) -> Result<Connection, ConnectionError> {
        // Wait for handshake to complete
        kio::wait(|waiter| self.driver.lock().poll_handshake(waiter)).await?;

        Ok(self.connection)
    }
}

/// A QUIC server that accepts new connections.
pub struct Server<M: Metrics = DefaultMetrics> {
    accept: mpsc::Receiver<io::Result<Incoming>>,
    local_addrs: Vec<SocketAddr>,
    _metrics: PhantomData<M>,
}

impl<M: Metrics> Server<M> {
    fn new(
        sockets: Vec<tokio_quiche::QuicConnectionStream<M>>,
        local_addrs: Vec<SocketAddr>,
        keep_alive: Option<Duration>,
    ) -> Self {
        let mut tasks = JoinSet::default();

        let (tx, accept) = mpsc::channel(sockets.len());
        for socket in sockets {
            tasks.spawn(Self::run_socket(socket, tx.clone(), keep_alive));
        }

        // Supervise listeners even while the application isn't polling accept.
        tokio::spawn(async move {
            loop {
                let result = tokio::select! {
                    _ = tx.closed() => return,
                    result = tasks.join_next() => result,
                };
                let err = match result {
                    None => return,
                    Some(Ok(Ok(()))) => continue,
                    Some(Ok(Err(err))) => err,
                    Some(Err(err)) => err.into(),
                };
                tasks.shutdown().await;
                let _ = tx.send(Err(err)).await;
                return;
            }
        });

        Self {
            accept,
            local_addrs,
            _metrics: PhantomData,
        }
    }

    async fn run_socket(
        socket: tokio_quiche::QuicConnectionStream<M>,
        accept: mpsc::Sender<io::Result<Incoming>>,
        keep_alive: Option<Duration>,
    ) -> io::Result<()> {
        let mut rx = socket.into_inner();
        while let Some(initial) = rx.recv().await {
            let initial = initial?;

            let dgram_out = flume::bounded(DGRAM_CHANNEL_CAPACITY);
            let dgram_max = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));

            let state = Lock::new(DriverState::new(true));
            let session = Driver::new(state.clone(), dgram_out.1, dgram_max.clone(), keep_alive);

            let inner = initial.start(session);
            let connection = Connection::new(inner, state.clone(), dgram_out.0, dgram_max);
            let incoming = Incoming {
                connection,
                driver: state,
            };

            if accept.send(Ok(incoming)).await.is_err() {
                return Ok(());
            }
        }

        Ok(())
    }

    /// Accept a new QUIC [Incoming] from a client.
    ///
    /// A listener failure stops all listeners and returns the error once.
    /// Returns `Ok(None)` when the server has shut down.
    pub async fn accept(&mut self) -> io::Result<Option<Incoming>> {
        self.accept.recv().await.transpose()
    }

    /// Returns the local addresses of all listeners.
    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.local_addrs
    }
}

#[cfg(test)]
mod test;
