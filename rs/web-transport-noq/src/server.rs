use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::client::{
    controller_factory, default_transport_config, transport_config, ControllerFactory,
};
use crate::handshakes::{self, Handshakes};
use crate::{crypto, CongestionControl};
use crate::{
    proto::{ConnectRequest, ConnectResponse},
    Connecting, ServerError, Session, Settings,
};

/// Construct a WebTransport [Server] using sane defaults.
///
/// This is optional; advanced users may use [Server::new] directly.
pub struct ServerBuilder {
    provider: crypto::Provider,
    addr: std::net::SocketAddr,
    transport: noq::TransportConfig,
    congestion_controller: Option<ControllerFactory>,
    handshake_timeout: Option<Duration>,
}

impl Default for ServerBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerBuilder {
    /// Create a server builder with sane defaults.
    pub fn new() -> Self {
        Self {
            provider: crypto::default_provider(),
            addr: "[::]:443".parse().unwrap(),
            transport: default_transport_config(),
            congestion_controller: None,
            handshake_timeout: Some(handshakes::DEFAULT_TIMEOUT),
        }
    }

    /// Listen on the specified address.
    pub fn with_addr(self, addr: std::net::SocketAddr) -> Self {
        Self { addr, ..self }
    }

    /// Use the supplied QUIC transport configuration instead of [`default_transport_config`].
    ///
    /// It replaces every default, including the bound on the connection receive window.
    /// Start from [`default_transport_config`] to keep that bound.
    ///
    /// An explicit [`Self::with_congestion_control`] choice overrides only its
    /// congestion controller, regardless of the order these methods are called.
    pub fn with_transport_config(mut self, transport: noq::TransportConfig) -> Self {
        self.transport = transport;
        self
    }

    /// Override the transport configuration's congestion controller.
    ///
    /// [`CongestionControl::Default`] preserves the supplied configuration's
    /// controller, or Noq's default when no configuration is supplied.
    pub fn with_congestion_control(mut self, algorithm: CongestionControl) -> Self {
        self.congestion_controller = controller_factory(algorithm);
        self
    }

    /// Limit how long a client may take to complete its handshake, or `None` for no limit.
    ///
    /// Defaults to 30 seconds. See [`Server::with_handshake_timeout`].
    pub fn with_handshake_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.handshake_timeout = timeout;
        self
    }

    /// Supply a certificate used for TLS.
    // TODO support multiple certs based on...?
    pub fn with_certificate(
        self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Server, ServerError> {
        let addr = self.addr;
        let handshake_timeout = self.handshake_timeout;
        let config = self.config(chain, key)?;

        let server = crate::endpoint(crypto::endpoint_config()?, Some(config), addr)
            .map_err(|e| ServerError::IoError(e.into()))?;

        Ok(Server::new(server).with_handshake_timeout(handshake_timeout))
    }

    fn config(
        self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<noq::ServerConfig, ServerError> {
        // Standard Noq setup
        let mut config = rustls::ServerConfig::builder_with_provider(self.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(chain, key)?;

        config.alpn_protocols = vec![crate::ALPN.as_bytes().to_vec()]; // this one is important

        let config = noq::crypto::rustls::QuicServerConfig::try_from(config)
            .map_err(|_| crypto::ConfigError::NoInitialCipherSuite)?;
        let mut config = crypto::server_config(Arc::new(config))?;
        config.transport_config(transport_config(
            self.transport,
            self.congestion_controller.as_ref(),
        ));

        Ok(config)
    }
}

/// A WebTransport server that accepts new sessions.
pub struct Server {
    endpoint: noq::Endpoint,
    handshakes: Handshakes<Result<Request, ServerError>>,
}

impl core::ops::Deref for Server {
    type Target = noq::Endpoint;

    fn deref(&self) -> &Self::Target {
        &self.endpoint
    }
}

impl Server {
    /// Manually create a new server with a manually constructed Endpoint.
    ///
    /// NOTE: The ALPN must be set to `crate::ALPN` for WebTransport to work.
    pub fn new(endpoint: noq::Endpoint) -> Self {
        Self {
            endpoint,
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

    /// Accept a new WebTransport session Request from a client.
    ///
    /// Clients that fail their handshake, or run out of time for it, are skipped.
    ///
    /// # Panics
    ///
    /// Panics if called outside of a Tokio runtime.
    pub async fn accept(&mut self) -> Option<Request> {
        let mut handshakes = self.handshakes.drive();

        loop {
            tokio::select! {
                // Handshakes go first: there are only as many as the arrivals already taken,
                // whereas a steady stream of arrivals would never let them be polled.
                biased;
                Some(res) = handshakes.next() => {
                    if let Ok(session) = res {
                        return Some(session)
                    }
                }
                res = self.endpoint.accept() => {
                    let conn = res?;
                    handshakes.push(async move {
                        let conn = conn.await?;
                        Request::accept(conn).await
                    });
                }
            }
        }
    }
}

/// A mostly complete WebTransport handshake, just awaiting the server's decision on whether to accept or reject the session based on the URL.
pub struct Request {
    conn: noq::Connection,
    settings: Settings,
    connect: Connecting,
}

impl Request {
    /// Accept a new WebTransport session from a client.
    pub async fn accept(conn: noq::Connection) -> Result<Self, ServerError> {
        // Perform the H3 handshake by sending/reciving SETTINGS frames.
        let settings = Settings::connect(&conn).await?;

        // Accept the CONNECT request but don't send a response yet.
        let connect = Connecting::accept(&conn).await?;

        // Return the resulting request with a reference to the settings/connect streams.
        Ok(Self {
            conn,
            settings,
            connect,
        })
    }

    /// Accept the request with 200 OK and no application protocol.
    pub async fn ok(self) -> Result<Session, ServerError> {
        self.respond(ConnectResponse::default()).await
    }

    /// Reply to the session with the given response, usually 200 OK.
    ///
    /// [ConnectResponse::with_protocol] can be used to select a subprotocol.
    pub async fn respond(
        self,
        response: impl Into<ConnectResponse>,
    ) -> Result<Session, ServerError> {
        let response = response.into();
        let connect = self.connect.respond(response).await?;
        Ok(Session::new(self.conn, self.settings, connect))
    }

    /// Reject the session with a status code or a response containing headers.
    ///
    /// Waits for delivery or peer termination; cancel to impose an application deadline.
    pub async fn reject(self, response: impl Into<ConnectResponse>) -> Result<(), ServerError> {
        self.connect.reject(response).await?;
        Ok(())
    }

    /// Returns the underlying QUIC connection.
    pub fn conn(&self) -> &noq::Connection {
        &self.conn
    }
}

impl core::ops::Deref for Request {
    type Target = ConnectRequest;

    fn deref(&self) -> &Self::Target {
        &self.connect
    }
}

#[cfg(test)]
mod tests;
