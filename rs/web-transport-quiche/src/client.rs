use std::sync::Arc;
use web_transport_proto::ConnectRequest;

use crate::{ez, h3, Connection, Settings};

/// An error returned when connecting to a WebTransport endpoint.
#[derive(thiserror::Error, Debug, Clone)]
pub enum ClientError {
    /// An I/O operation on the endpoint failed.
    #[error("io error")]
    Io(#[source] Arc<std::io::Error>),

    /// The underlying QUIC connection failed.
    #[error("connection error")]
    Connection(#[from] ez::ConnectionError),

    /// The HTTP/3 SETTINGS exchange failed.
    #[error("settings error")]
    Settings(#[from] h3::SettingsError),

    /// The WebTransport CONNECT exchange failed.
    #[error("connect error")]
    Connect(#[from] h3::ConnectError),

    /// The URL cannot be used to open a WebTransport session.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
}

impl From<std::io::Error> for ClientError {
    fn from(err: std::io::Error) -> Self {
        ClientError::Io(Arc::new(err))
    }
}

/// Construct a WebTransport client using sane defaults.
///
/// Unlike [ServerBuilder](crate::ServerBuilder), there is no `with_metrics`
/// counterpart. `tokio-quiche` hardcodes its own `DefaultMetrics` on the client
/// path, so custom [Metrics](ez::Metrics) are server-only.
pub struct ClientBuilder(ez::ClientBuilder);

impl Default for ClientBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientBuilder {
    /// Create a new client builder.
    pub fn new() -> Self {
        Self(ez::ClientBuilder::new())
    }

    /// Listen for incoming packets on the given socket.
    ///
    /// Defaults to an ephemeral port if not specified.
    pub fn with_socket(self, socket: std::net::UdpSocket) -> Result<Self, ClientError> {
        Ok(Self(self.0.with_socket(socket)?))
    }

    /// Listen for incoming packets on the given address.
    ///
    /// Defaults to an ephemeral port if not specified.
    pub fn with_bind<A: std::net::ToSocketAddrs>(self, addrs: A) -> Result<Self, ClientError> {
        // We use std to avoid async
        let socket = std::net::UdpSocket::bind(addrs)?;
        self.with_socket(socket)
    }

    /// Use the provided [Settings] instead of the defaults.
    ///
    /// **WARNING**: [Settings::verify_peer] is set to false by default.
    /// This will completely bypass certificate verification and is generally not recommended.
    pub fn with_settings(self, settings: Settings) -> Self {
        Self(self.0.with_settings(settings))
    }

    /// Optional: Use a client certificate for mTLS.
    pub fn with_single_cert(
        self,
        chain: Vec<ez::CertificateDer<'static>>,
        key: ez::PrivateKeyDer<'static>,
    ) -> Self {
        Self(self.0.with_single_cert(chain, key))
    }

    /// Verify the server certificate against an explicit set of root
    /// certificates instead of the system trust store.
    pub fn with_root_certificates(self, roots: Vec<ez::CertificateDer<'static>>) -> Self {
        Self(self.0.with_root_certificates(roots))
    }

    /// Use this name for SNI and certificate verification instead of the URL's host.
    ///
    /// The dial target is unchanged; only the name the server certificate must
    /// match is. This is how you reach a host by IP, or through a tunnel, while
    /// still verifying the certificate it was actually issued for.
    pub fn with_server_name(self, name: impl Into<String>) -> Self {
        Self(self.0.with_server_name(name))
    }

    /// Accept the server certificate only if the SHA-256 of its DER encoding
    /// matches one of the provided hashes, bypassing CA verification.
    ///
    /// This mirrors the browser's `serverCertificateHashes` option and is the
    /// usual way to reach a relay using a short-lived self-signed certificate.
    pub fn with_server_certificate_hashes(self, hashes: Vec<[u8; 32]>) -> Self {
        Self(self.0.with_server_certificate_hashes(hashes))
    }

    /// Send a PING on this interval, keeping an idle connection alive.
    ///
    /// Disabled by default. This must be shorter than the peer's
    /// [Settings::max_idle_timeout] to have any effect; a third of it is a
    /// reasonable choice.
    pub fn with_keep_alive(self, interval: std::time::Duration) -> Self {
        Self(self.0.with_keep_alive(interval))
    }

    /// Enable UDP generic segmentation offload (GSO), on by default.
    ///
    /// GSO cuts syscall overhead at high throughput by handing the kernel
    /// several packets at once, but some NICs and virtual network stacks
    /// mishandle it. Turn it off if large sends are being dropped.
    ///
    /// Only Linux supports GSO; elsewhere this does nothing.
    pub fn with_gso(self, enabled: bool) -> Self {
        Self(self.0.with_gso(enabled))
    }

    /// Connect to the WebTransport server at the given URL.
    ///
    /// DNS resolution and socket setup happen eagerly. The returned [Connecting]
    /// has an [established](Connecting::established) method to complete the full handshake
    /// (TLS + SETTINGS + CONNECT).
    ///
    /// This takes ownership because the underlying quiche implementation doesn't support reusing the same socket.
    pub async fn connect(
        self,
        request: impl Into<ConnectRequest>,
    ) -> Result<Connecting, ClientError> {
        let request = request.into();
        let (host, port) = Self::target(&request)?;

        let connecting = self.0.connect(&host, port).await?;

        Ok(Connecting {
            connecting,
            request,
        })
    }

    /// The host and port to dial for a request.
    fn target(request: &ConnectRequest) -> Result<(String, u16), ClientError> {
        // `Host` renders IPv6 in URL form, bracketed, which is not what a
        // resolver or a TLS server name wants.
        let host = match request.url.host() {
            Some(url::Host::Domain(host)) => host.to_string(),
            Some(url::Host::Ipv4(ip)) => ip.to_string(),
            Some(url::Host::Ipv6(ip)) => ip.to_string(),
            // Keep only the scheme: a hostless URL's path can carry data, such as
            // `data:text/plain,SECRET`.
            None => {
                let scheme = request.url.scheme();
                return Err(ClientError::InvalidUrl(format!("{scheme} URL has no host")));
            }
        };

        Ok((host, request.url.port().unwrap_or(443)))
    }
}

/// A WebTransport connection that is still completing the handshake.
///
/// Call [Connecting::established] to wait for the full handshake to complete
/// (TLS + SETTINGS + CONNECT).
pub struct Connecting {
    connecting: ez::Connecting,
    request: ConnectRequest,
}

impl Connecting {
    /// Wait for the full handshake to complete (TLS + SETTINGS + CONNECT).
    pub async fn established(self) -> Result<Connection, ClientError> {
        let conn = self.connecting.established().await?;
        Connection::connect(conn, self.request).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostless_url_error_omits_url_content() {
        let request =
            ConnectRequest::new(url::Url::parse("data:text/plain,SECRET?q=SECRET").unwrap());
        let err = ClientBuilder::target(&request).unwrap_err();
        assert_eq!(err.to_string(), "invalid URL: data URL has no host");
    }
}
