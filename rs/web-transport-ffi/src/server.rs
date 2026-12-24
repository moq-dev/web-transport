//! WebTransport server wrapped for UniFFI.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

use crate::client::{build_server_tls, CongestionControl};
use crate::error::{map_server_error, report, HttpHeader, WebTransportError};
use crate::ffi::{spawn_abortable, RUNTIME};
use crate::session::{RemoteAddress, Session};

/// TLS credentials, listening address, and transport options for a server.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerConfig {
    /// DER certificates, starting with the server certificate.
    pub certificate_chain: Vec<Vec<u8>>,
    /// DER private key for the server certificate.
    pub private_key: Vec<u8>,
    /// Local IP address and UDP port. Port zero requests an available port.
    #[uniffi(default = "[::]:4433")]
    pub bind: String,
    /// Congestion controller for new connections.
    #[uniffi(default = None)]
    pub congestion_control: Option<CongestionControl>,
    /// Idle timeout in seconds, or None to impose no local timeout.
    #[uniffi(default = Some(30.0))]
    pub max_idle_timeout_secs: Option<f64>,
    /// Interval between keep-alive probes in seconds, or None to disable them.
    #[uniffi(default = None)]
    pub keep_alive_interval_secs: Option<f64>,
    /// Seconds a client may take to complete its handshake before it is dropped, or None for no
    /// limit. Only time spent waiting in `accept` counts.
    #[uniffi(default = Some(30.0))]
    pub handshake_timeout_secs: Option<f64>,
}

/// A listening endpoint for incoming WebTransport requests.
#[derive(uniffi::Object)]
pub struct Server {
    inner: Arc<Mutex<web_transport_quinn::Server>>,
    endpoint: quinn::Endpoint,
    local_addr: RemoteAddress,
    pub(crate) transport_config: Arc<quinn::TransportConfig>,
}

#[uniffi::export]
impl Server {
    /// Bind the configured UDP address and start listening.
    #[uniffi::constructor]
    pub fn new(config: ServerConfig) -> Result<Arc<Self>, WebTransportError> {
        let addr: SocketAddr = config
            .bind
            .parse()
            .map_err(|e| WebTransportError::invalid(format!("invalid bind address: {e}")))?;

        let tls = build_server_tls(config.certificate_chain.clone(), config.private_key.clone())?;

        let mut transport = web_transport_quinn::default_transport_config();
        transport.max_idle_timeout(
            config
                .max_idle_timeout_secs
                .map(Duration::try_from_secs_f64)
                .transpose()
                .map_err(|_| WebTransportError::invalid("invalid max_idle_timeout_secs"))?
                .map(quinn::IdleTimeout::try_from)
                .transpose()
                .map_err(|e| WebTransportError::invalid(format!("invalid idle timeout: {e}")))?,
        );
        transport.keep_alive_interval(
            config
                .keep_alive_interval_secs
                .map(Duration::try_from_secs_f64)
                .transpose()
                .map_err(|_| WebTransportError::invalid("invalid keep_alive_interval_secs"))?,
        );
        let handshake_timeout = config
            .handshake_timeout_secs
            .map(Duration::try_from_secs_f64)
            .transpose()
            .map_err(|_| WebTransportError::invalid("invalid handshake_timeout_secs"))?;
        // Zero would drop every client, not disable the limit as it does elsewhere.
        if handshake_timeout.is_some_and(|timeout| timeout.is_zero()) {
            return Err(WebTransportError::invalid(
                "handshake_timeout_secs must be positive, or None for no limit",
            ));
        }
        match config.congestion_control.unwrap_or_default() {
            CongestionControl::Default => {}
            CongestionControl::Throughput => {
                transport.congestion_controller_factory(Arc::new(
                    quinn::congestion::CubicConfig::default(),
                ));
            }
            CongestionControl::LowLatency => {
                transport.congestion_controller_factory(Arc::new(
                    quinn::congestion::BbrConfig::default(),
                ));
            }
        }
        let transport_config = Arc::new(transport);

        let quic = web_transport_quinn::crypto::QuicServerConfig::try_from(tls)
            .map_err(|e| WebTransportError::invalid(format!("QUIC config: {}", report(e))))?;
        let mut server_config = web_transport_quinn::crypto::server_config(Arc::new(quic))
            .map_err(|e| WebTransportError::invalid(report(e)))?;
        server_config.transport_config(transport_config.clone());

        let _guard = RUNTIME.enter();
        let endpoint_config = web_transport_quinn::crypto::endpoint_config()
            .map_err(|e| WebTransportError::invalid(report(e)))?;
        let socket = std::net::UdpSocket::bind(addr)
            .map_err(|e| WebTransportError::Io(format!("failed to bind: {e}")))?;
        let endpoint = quinn::Endpoint::new(
            endpoint_config,
            Some(server_config),
            socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|e| WebTransportError::Io(format!("failed to bind: {e}")))?;

        let local_addr = endpoint
            .local_addr()
            .map_err(|e| WebTransportError::Io(format!("local_addr: {e}")))?;

        let server = web_transport_quinn::Server::new(endpoint.clone())
            .with_handshake_timeout(handshake_timeout);

        Ok(Arc::new(Self {
            inner: Arc::new(Mutex::new(server)),
            endpoint,
            local_addr: RemoteAddress {
                host: local_addr.ip().to_string(),
                port: local_addr.port(),
            },
            transport_config,
        }))
    }

    /// Wait for the next incoming session request.
    ///
    /// Returns `None` once the endpoint is closed.
    pub async fn accept(&self) -> Option<Arc<SessionRequest>> {
        let inner = self.inner.clone();
        // Abort when cancelled: a detached accept would take the next request and drop it.
        let req = spawn_abortable(async move { Ok(inner.lock().await.accept().await) })
            .await
            .ok()
            .flatten()?;
        Some(SessionRequest::new(req))
    }

    /// Close all connections.
    #[uniffi::method(default(code = 0, reason = ""))]
    pub fn close(&self, code: u64, reason: String) -> Result<(), WebTransportError> {
        let var_code = quinn::VarInt::from_u64(code)
            .map_err(|_| WebTransportError::invalid("code must be < 2^62"))?;
        let _guard = RUNTIME.enter();
        self.endpoint.close(var_code, reason.as_bytes());
        Ok(())
    }

    /// Wait for all connections to shut down cleanly.
    pub async fn wait_closed(&self) {
        let endpoint = self.endpoint.clone();
        let handle = RUNTIME.spawn(async move {
            endpoint.wait_idle().await;
        });
        let _ = handle.await;
    }

    /// Local IP address and UDP port the server is bound to.
    pub fn local_addr(&self) -> RemoteAddress {
        self.local_addr.clone()
    }

    /// Replace the TLS certificate for new incoming connections.
    pub fn reload_certificates(
        &self,
        certificate_chain: Vec<Vec<u8>>,
        private_key: Vec<u8>,
    ) -> Result<(), WebTransportError> {
        let tls = build_server_tls(certificate_chain, private_key)?;
        let quic = web_transport_quinn::crypto::QuicServerConfig::try_from(tls)
            .map_err(|e| WebTransportError::invalid(format!("QUIC config: {}", report(e))))?;
        let mut server_config = web_transport_quinn::crypto::server_config(Arc::new(quic))
            .map_err(|e| WebTransportError::invalid(report(e)))?;
        server_config.transport_config(self.transport_config.clone());
        self.endpoint.set_server_config(Some(server_config));
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _guard = RUNTIME.enter();
        self.endpoint.close(quinn::VarInt::from_u32(0), b"");
    }
}

/// An incoming CONNECT request that can be accepted or rejected once.
#[derive(uniffi::Object)]
pub struct SessionRequest {
    inner: tokio::sync::Mutex<Option<web_transport_quinn::Request>>,
    url: String,
    remote_address: RemoteAddress,
}

impl SessionRequest {
    pub(crate) fn new(request: web_transport_quinn::Request) -> Arc<Self> {
        let url = request.url.to_string();
        let addr = request.conn().remote_address();
        Arc::new(Self {
            inner: tokio::sync::Mutex::new(Some(request)),
            url,
            remote_address: RemoteAddress {
                host: addr.ip().to_string(),
                port: addr.port(),
            },
        })
    }
}

#[uniffi::export]
impl SessionRequest {
    /// The URL requested by the client.
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Client IP address and UDP port when the request arrived.
    pub fn remote_address(&self) -> RemoteAddress {
        self.remote_address.clone()
    }

    /// Accept the session request.
    pub async fn accept(&self) -> Result<Arc<Session>, WebTransportError> {
        let request = {
            let mut guard = self.inner.lock().await;
            guard.take().ok_or_else(|| {
                WebTransportError::protocol("request already accepted or rejected")
            })?
        };
        let handle = RUNTIME.spawn(async move { request.ok().await.map_err(map_server_error) });
        let session = handle
            .await
            .map_err(|e| WebTransportError::Io(format!("accept task: {e}")))??;
        Ok(Session::new(session))
    }

    /// Reject with a status, repeated ordinary headers and an optional offered protocol.
    #[uniffi::method(default(status_code = 404, headers = [], protocol = None))]
    pub async fn reject(
        &self,
        status_code: u16,
        headers: Vec<HttpHeader>,
        protocol: Option<String>,
    ) -> Result<(), WebTransportError> {
        let status = http::StatusCode::from_u16(status_code)
            .map_err(|e| WebTransportError::invalid(format!("invalid status code: {e}")))?;
        let mut response = web_transport_quinn::proto::ConnectResponse::new(status);
        response.protocol = protocol;
        for header in headers {
            let name = http::HeaderName::from_bytes(header.name.as_bytes())
                .map_err(|e| WebTransportError::invalid(format!("invalid header name: {e}")))?;
            let value = http::HeaderValue::from_bytes(&header.value)
                .map_err(|e| WebTransportError::invalid(format!("invalid header value: {e}")))?;
            response.headers.append(name, value);
        }
        // Validate reserved fields and size before consuming the request.
        response
            .encode(&mut Vec::new())
            .map_err(|e| WebTransportError::invalid(format!("invalid response: {}", report(e))))?;
        let request = {
            let mut guard = self.inner.lock().await;
            if let (Some(protocol), Some(request)) = (&response.protocol, guard.as_ref()) {
                if !request.protocols.contains(protocol) {
                    return Err(WebTransportError::invalid(
                        "protocol was not offered by the peer",
                    ));
                }
            }
            guard.take().ok_or_else(|| {
                WebTransportError::protocol("request already accepted or rejected")
            })?
        };
        spawn_abortable(async move { request.reject(response).await.map_err(map_server_error) })
            .await
    }
}
