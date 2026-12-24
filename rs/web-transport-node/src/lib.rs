//! Native Node.js bindings for WebTransport sessions and streams over Quinn.

#![warn(missing_docs)]

use std::sync::Arc;

use napi::bindgen_prelude::*;
use napi_derive::napi;

use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use tokio::sync::{watch, Mutex};
use web_transport_quinn::quinn;

// Teardown safety: every `#[napi] async fn` below runs on napi-rs's global tokio
// runtime. On `process.exit()` napi tears that runtime down with
// `Runtime::shutdown_background()` (non-blocking) and then finalizes the wrapped
// Rust objects -- so a worker thread can still be dropping a parked task (e.g. a
// `read()` blocked on the network) *after* the object it borrowed has been freed.
// If that task's future borrows `&self`, the drop dereferences freed memory and
// the process SIGSEGVs on exit (a use-after-free in `tokio-rt-worker`).
//
// To make those forced drops memory-safe, each async method clones the handle it
// needs (an `Arc<Mutex<..>>` for the non-`Clone` streams, or the cheap `Clone`
// handle for `Session`/`Client`) *before* its first `.await`. The `&self` borrow
// then ends before any suspension point, so the future owns everything it touches
// and a teardown-time drop only ever frees live memory. Do not "simplify" these
// clones back into `self.inner.lock()` across an await -- that reintroduces the
// crash.

/// Convert an error into a JavaScript error carrying its message.
fn reason(err: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::from_reason(format!("{:#}", anyhow::Error::new(err)))
}

fn session_error_to_close_info(
    err: &web_transport_quinn::SessionError,
    local: Option<NapiCloseInfo>,
) -> Result<NapiCloseInfo> {
    match err {
        web_transport_quinn::SessionError::WebTransportError(
            web_transport_quinn::WebTransportError::Closed(code, reason),
        ) => Ok(NapiCloseInfo {
            close_code: *code,
            reason: reason.clone(),
        }),
        web_transport_quinn::SessionError::ConnectionError(
            web_transport_quinn::quinn::ConnectionError::ApplicationClosed(close),
        ) if close.error_code.into_inner() == 0x100 => {
            // H3_NO_ERROR is an orderly HTTP/3 shutdown without application close details.
            Ok(NapiCloseInfo {
                close_code: 0,
                reason: String::new(),
            })
        }
        web_transport_quinn::SessionError::ConnectionError(
            web_transport_quinn::quinn::ConnectionError::LocallyClosed,
        ) => local.ok_or_else(|| reason(err.clone())),
        other => Err(reason(other.clone())),
    }
}

/// The origin of a stream failure, matching W3C `WebTransportErrorSource`.
#[napi(string_enum = "lowercase")]
pub enum NapiErrorSource {
    /// The peer reset or stopped this stream.
    Stream,
    /// The whole session failed.
    Session,
}

/// A stream failure carrying the fields of W3C `WebTransportError`.
#[napi(object)]
pub struct NapiStreamError {
    /// Whether the failure affects one stream or the whole session.
    pub source: NapiErrorSource,
    /// The peer's RESET_STREAM or STOP_SENDING code, or null for a session failure or a code
    /// outside the WebTransport range.
    pub stream_error_code: Option<u32>,
    /// Diagnostic text for the JavaScript error.
    pub message: String,
}

impl NapiStreamError {
    fn stream(code: Option<u32>, message: String) -> Self {
        Self {
            source: NapiErrorSource::Stream,
            stream_error_code: code,
            message,
        }
    }

    fn session(err: web_transport_quinn::SessionError) -> Self {
        Self {
            source: NapiErrorSource::Session,
            stream_error_code: None,
            message: format!("{:#}", anyhow::Error::new(err)),
        }
    }
}

/// A WebTransport client that can connect to servers.
#[napi]
pub struct NapiClient {
    inner: web_transport_quinn::Client,
}

#[napi]
impl NapiClient {
    /// Create a client with certificate verification and QUIC transport options.
    ///
    /// Without certificate options, server certificates are verified with the operating system's trust store.
    #[napi(factory)]
    pub fn with_options(options: NapiClientOptions) -> Result<Self> {
        napi::bindgen_prelude::within_runtime_if_available(|| {
            let builder = web_transport_quinn::ClientBuilder::new().with_transport_config(
                transport_config(options.idle_timeout, options.keep_alive_interval)?,
            );
            let disable_verify = options.server_certificate_disable_verify.unwrap_or(false);
            let client = match (disable_verify, options.server_certificate_hashes) {
                (true, Some(_)) => {
                    return Err(Error::from_reason(
                        "serverCertificateDisableVerify and serverCertificateHashes cannot be used together",
                    ))
                }
                (true, None) => builder.dangerous().with_no_certificate_verification(),
                (false, Some(hashes)) => builder
                    .with_server_certificate_hashes(hashes.iter().map(|h| h.to_vec()).collect()),
                (false, None) => builder.with_system_roots(),
            }
            .map_err(reason)?;
            Ok(Self { inner: client })
        })
    }

    /// Connect to a WebTransport server at the given URL.
    #[napi]
    pub async fn connect(
        &self,
        url_str: String,
        options: Option<NapiConnectOptions>,
    ) -> Result<NapiSession> {
        // Own the client handle for the duration of the future (see module note).
        let client = self.inner.clone();
        let url: url::Url = url_str.parse().map_err(reason)?;
        let mut request = web_transport_quinn::proto::ConnectRequest::new(url);
        if let Some(opts) = options {
            if let Some(protocols) = opts.protocols {
                request = request.with_protocols(protocols);
            }
        }
        let session = client.connect(request).await.map_err(reason)?;
        Ok(NapiSession::new(session))
    }
}

/// Options for connecting to a WebTransport server.
#[napi(object)]
pub struct NapiConnectOptions {
    /// Subprotocols for WT-Available-Protocols negotiation.
    pub protocols: Option<Vec<String>>,
}

/// Options for creating a WebTransport client.
#[napi(object)]
#[derive(Default)]
#[non_exhaustive]
pub struct NapiClientOptions {
    /// Skip all certificate verification. WARNING: Only use for testing.
    pub server_certificate_disable_verify: Option<bool>,
    /// Accept only server certificates with these SHA-256 hashes instead of system root CAs.
    /// An empty list accepts no certificate.
    pub server_certificate_hashes: Option<Vec<Buffer>>,
    /// Milliseconds without network activity before a connection closes, or 0 to disable this
    /// endpoint's timeout. Omitted keeps the 30000 ms default. A connection uses the smaller of both
    /// peers' timeouts, so a peer's own timeout still applies when this one is disabled.
    pub idle_timeout: Option<f64>,
    /// Milliseconds without sending before a keep-alive packet is sent, which keeps an otherwise
    /// idle connection open when shorter than the idle timeout. Omitted or 0 sends none.
    pub keep_alive_interval: Option<f64>,
}

/// Options for binding a WebTransport server.
#[napi(object)]
#[derive(Default)]
#[non_exhaustive]
pub struct NapiServerOptions {
    /// Milliseconds without network activity before a connection closes, or 0 to disable this
    /// endpoint's timeout. Omitted keeps the 30000 ms default. A connection uses the smaller of both
    /// peers' timeouts, so a peer's own timeout still applies when this one is disabled.
    pub idle_timeout: Option<f64>,
    /// Milliseconds without sending before a keep-alive packet is sent, which keeps an otherwise
    /// idle connection open when shorter than the idle timeout. Omitted or 0 sends none.
    pub keep_alive_interval: Option<f64>,
    /// Milliseconds a client may take to complete its handshake before it is dropped, or 0 for no
    /// limit. Omitted keeps the 30000 ms default. Only time spent waiting in `accept` counts.
    pub handshake_timeout: Option<f64>,
}

/// Build the default transport configuration, changing only the options that were supplied.
fn transport_config(
    idle_timeout: Option<f64>,
    keep_alive_interval: Option<f64>,
) -> Result<web_transport_quinn::quinn::TransportConfig> {
    let mut config = web_transport_quinn::default_transport_config();
    if let Some(ms) = idle_timeout {
        let timeout = millis("idleTimeout", ms)?
            .map(web_transport_quinn::quinn::IdleTimeout::try_from)
            .transpose()
            .map_err(|e| Error::from_reason(format!("idleTimeout: {e}")))?;
        config.max_idle_timeout(timeout);
    }
    if let Some(ms) = keep_alive_interval {
        config.keep_alive_interval(millis("keepAliveInterval", ms)?);
    }
    Ok(config)
}

/// Parse a JavaScript millisecond count, where 0 means disabled.
fn millis(name: &str, ms: f64) -> Result<Option<std::time::Duration>> {
    // Number.MAX_SAFE_INTEGER: larger integers are not exactly representable in JavaScript.
    const MAX: f64 = 9_007_199_254_740_991.0;
    if !(0.0..=MAX).contains(&ms) || ms.fract() != 0.0 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{name} must be a non-negative safe integer number of milliseconds, got {ms}"),
        ));
    }
    Ok((ms != 0.0).then(|| std::time::Duration::from_millis(ms as u64)))
}

/// The address of a UDP socket.
#[napi(object)]
#[derive(Clone)]
pub struct NapiSocketAddress {
    /// IP address, without brackets for IPv6.
    pub host: String,
    /// UDP port.
    pub port: u16,
}

impl From<std::net::SocketAddr> for NapiSocketAddress {
    fn from(addr: std::net::SocketAddr) -> Self {
        Self {
            host: addr.ip().to_string(),
            port: addr.port(),
        }
    }
}

/// A WebTransport server that accepts incoming sessions.
#[napi]
pub struct NapiServer {
    inner: Arc<ServerState>,
    // Outside the state's lock, which a pending accept holds.
    local_address: NapiSocketAddress,
}

impl NapiServer {
    fn new(server: web_transport_quinn::Server) -> Result<Self> {
        let local_address = server.local_addr().map_err(reason)?.into();
        Ok(Self {
            inner: Arc::new(ServerState {
                server: Mutex::new(Some(server)),
                closed: watch::channel(false).0,
            }),
            local_address,
        })
    }
}

struct ServerState {
    server: Mutex<Option<web_transport_quinn::Server>>,
    closed: watch::Sender<bool>,
}

impl ServerState {
    async fn finish_accept(
        &self,
        mut guard: tokio::sync::MutexGuard<'_, Option<web_transport_quinn::Server>>,
        request: Option<web_transport_quinn::Request>,
    ) -> Option<web_transport_quinn::Request> {
        if request.is_none() {
            guard.take();
            return None;
        }
        // Unlock before checking shutdown, so close either takes the server itself or is
        // observed here even when it raced with an accept that already produced a request.
        drop(guard);
        if *self.closed.borrow() {
            self.server.lock().await.take();
            None
        } else {
            request
        }
    }
}

#[napi]
impl NapiServer {
    /// Create a server bound to the given address with the given TLS certificate and QUIC transport options.
    #[napi(factory)]
    pub fn bind(
        addr: String,
        cert_pem: Buffer,
        key_pem: Buffer,
        options: Option<NapiServerOptions>,
    ) -> Result<Self> {
        let options = options.unwrap_or_default();
        napi::bindgen_prelude::within_runtime_if_available(|| {
            let transport = transport_config(options.idle_timeout, options.keep_alive_interval)?;
            let mut builder =
                web_transport_quinn::ServerBuilder::new().with_transport_config(transport);
            if let Some(ms) = options.handshake_timeout {
                builder = builder.with_handshake_timeout(millis("handshakeTimeout", ms)?);
            }

            let certs = CertificateDer::pem_slice_iter(&cert_pem)
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| Error::from_reason(format!("invalid certificate PEM: {e}")))?;
            let key = PrivateKeyDer::from_pem_slice(&key_pem)
                .map_err(|e| Error::from_reason(format!("invalid private key PEM: {e}")))?;

            let addr: std::net::SocketAddr = addr.parse().map_err(reason)?;

            let server = builder
                .with_addr(addr)
                .with_certificate(certs, key)
                .map_err(reason)?;

            Self::new(server)
        })
    }

    /// The bound address, which stays readable after the server closes.
    #[napi(getter)]
    pub fn local_address(&self) -> NapiSocketAddress {
        self.local_address.clone()
    }

    /// Accept the next incoming WebTransport session request.
    #[napi]
    pub async fn accept(&self) -> Result<Option<NapiRequest>> {
        // Own the shared state for the duration of the future (see module note).
        let inner = self.inner.clone();
        let mut closed = inner.closed.subscribe();
        let mut guard = inner.server.lock().await;
        let server = match guard.as_mut() {
            Some(server) => server,
            None => return Ok(None),
        };
        let request = tokio::select! {
            biased;
            _ = closed.wait_for(|closed| *closed) => None,
            request = server.accept() => request,
        };
        Ok(inner
            .finish_accept(guard, request)
            .await
            .map(NapiRequest::new))
    }

    /// Close the server, stopping it from accepting new connections.
    #[napi]
    pub fn close(&self) {
        within_runtime_if_available(|| {
            // A pending accept owns the lock. Wake it to drop the server; otherwise drop it now.
            self.inner.closed.send_replace(true);
            if let Ok(mut server) = self.inner.server.try_lock() {
                server.take();
            }
        });
    }
}

#[cfg(test)]
mod option_tests {
    use super::*;
    use std::time::Duration;
    use web_transport_quinn::quinn::{IdleTimeout, TransportConfig};

    // Quinn exposes no getters, so compare the complete configurations.
    fn assert_config(actual: Result<TransportConfig>, expected: &TransportConfig) {
        assert_eq!(format!("{:?}", actual.unwrap()), format!("{expected:?}"));
    }

    /// Quinn's defaults with the connection receive window this binding documents.
    fn bounded() -> TransportConfig {
        let mut config = TransportConfig::default();
        config.receive_window(10_000_000u32.into());
        config
    }

    #[test]
    fn omitted_options_keep_defaults() {
        let expected = bounded();
        assert_config(transport_config(None, None), &expected);
        // The default this binding documents.
        let mut thirty = bounded();
        thirty.max_idle_timeout(Some(Duration::from_secs(30).try_into().unwrap()));
        thirty.keep_alive_interval(None);
        assert_eq!(format!("{expected:?}"), format!("{thirty:?}"));
    }

    #[test]
    fn options_set_idle_timeout_and_keep_alive() {
        let mut expected = bounded();
        expected
            .max_idle_timeout(Some(
                IdleTimeout::try_from(Duration::from_millis(1500)).unwrap(),
            ))
            .keep_alive_interval(Some(Duration::from_millis(250)));
        assert_config(transport_config(Some(1500.0), Some(250.0)), &expected);
    }

    #[test]
    fn zero_disables() {
        let mut expected = bounded();
        expected.max_idle_timeout(None).keep_alive_interval(None);
        assert_config(transport_config(Some(0.0), Some(0.0)), &expected);
        assert_config(transport_config(Some(-0.0), None), &expected);
    }

    #[test]
    fn largest_safe_integer_is_accepted() {
        let max = 9_007_199_254_740_991.0;
        let mut expected = bounded();
        expected
            .max_idle_timeout(Some(
                IdleTimeout::try_from(Duration::from_millis(max as u64)).unwrap(),
            ))
            .keep_alive_interval(Some(Duration::from_millis(max as u64)));
        assert_config(transport_config(Some(max), Some(max)), &expected);
    }

    #[test]
    fn invalid_milliseconds_are_rejected() {
        for ms in [
            -1.0,
            0.5,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            9_007_199_254_740_992.0,
        ] {
            let err = transport_config(Some(ms), None).unwrap_err();
            assert_eq!(err.status, Status::InvalidArg);
            assert!(err.reason.starts_with("idleTimeout "), "{}", err.reason);
            let err = transport_config(None, Some(ms)).unwrap_err();
            assert!(
                err.reason.starts_with("keepAliveInterval "),
                "{}",
                err.reason
            );
        }
    }

    #[test]
    fn client_rejects_conflicting_verification() {
        // A present hash list pins, even when empty, so it cannot fall back to system roots.
        for hashes in [vec![], vec![vec![0; 32].into()]] {
            let err = NapiClient::with_options(NapiClientOptions {
                server_certificate_disable_verify: Some(true),
                server_certificate_hashes: Some(hashes),
                ..Default::default()
            })
            .err()
            .unwrap();
            assert!(err.reason.contains("cannot be used together"));
        }
    }

    #[test]
    fn client_and_server_reject_invalid_transport_options() {
        let err = NapiClient::with_options(NapiClientOptions {
            idle_timeout: Some(-1.0),
            ..Default::default()
        })
        .err()
        .unwrap();
        assert!(err.reason.starts_with("idleTimeout "));
        let err = NapiServer::bind(
            "127.0.0.1:0".into(),
            Vec::new().into(),
            Vec::new().into(),
            Some(NapiServerOptions {
                keep_alive_interval: Some(f64::NAN),
                ..Default::default()
            }),
        )
        .err()
        .unwrap();
        assert!(err.reason.starts_with("keepAliveInterval "));
        let err = NapiServer::bind(
            "127.0.0.1:0".into(),
            Vec::new().into(),
            Vec::new().into(),
            Some(NapiServerOptions {
                handshake_timeout: Some(0.5),
                ..Default::default()
            }),
        )
        .err()
        .unwrap();
        assert!(err.reason.starts_with("handshakeTimeout "));
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use std::{
        future::Future,
        sync::atomic::{AtomicBool, Ordering},
        task::{Context, Wake, Waker},
        time::Duration,
    };

    struct WakeFlag(AtomicBool);

    impl Wake for WakeFlag {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    fn bind() -> NapiServer {
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let key =
            PrivateKeyDer::from_pem_slice(cert.signing_key.serialize_pem().as_bytes()).unwrap();
        let server = web_transport_quinn::ServerBuilder::new()
            .with_addr("127.0.0.1:0".parse().unwrap())
            .with_certificate(vec![cert.cert.der().clone()], key)
            .unwrap();
        NapiServer::new(server).unwrap()
    }

    #[tokio::test]
    async fn handshake_timeout_drops_a_stalled_client() {
        stalled_client_is_dropped(Some(10_000.0), Duration::from_secs(10)).await;
    }

    #[tokio::test]
    async fn omitted_handshake_timeout_is_30_seconds() {
        stalled_client_is_dropped(None, Duration::from_secs(30)).await;
    }

    async fn stalled_client_is_dropped(handshake_timeout: Option<f64>, limit: Duration) {
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let server = NapiServer::bind(
            "127.0.0.1:0".into(),
            cert.cert.pem().into_bytes().into(),
            cert.signing_key.serialize_pem().into_bytes().into(),
            Some(NapiServerOptions {
                // Leaves only the handshake timeout to drop the connection.
                idle_timeout: Some(0.0),
                handshake_timeout,
                ..Default::default()
            }),
        )
        .unwrap();
        let endpoint: quinn::Endpoint =
            (**server.inner.server.lock().await.as_ref().unwrap()).clone();

        // Deliver only a client's first packet, so its handshake cannot finish.
        let relay = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let url: url::Url = format!("https://{}", relay.local_addr().unwrap())
            .parse()
            .unwrap();
        let client = web_transport_quinn::ClientBuilder::new()
            .dangerous()
            .with_no_certificate_verification()
            .unwrap();
        let connecting = tokio::spawn(async move { client.connect(url).await });
        let mut packet = [0; 2048];
        let len = relay.recv(&mut packet).await.unwrap();
        relay
            .send_to(&packet[..len], endpoint.local_addr().unwrap())
            .await
            .unwrap();

        let dropped = async {
            while endpoint.open_connections() == 0 {
                tokio::task::yield_now().await;
            }
            tokio::time::pause();
            // The seconds of slack cover real time spent before the clock paused.
            const SLACK: Duration = Duration::from_secs(5);
            tokio::time::advance(limit - SLACK).await;
            tokio::task::yield_now().await;
            assert_eq!(endpoint.open_connections(), 1);

            // Skip the timeout, then the draining period.
            for _ in 0..100 {
                tokio::time::advance(2 * SLACK / 100).await;
            }
            assert_eq!(endpoint.open_connections(), 0);
        };
        tokio::select! {
            _ = server.accept() => panic!("accepted a stalled client"),
            _ = dropped => {}
        }
        connecting.abort();
    }

    #[tokio::test]
    async fn close_wakes_pending_and_queued_accepts() {
        let server = bind();
        let wake = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(wake.clone());
        let mut cx = Context::from_waker(&waker);
        let mut pending = std::pin::pin!(server.accept());
        let mut queued = std::pin::pin!(server.accept());

        assert!(pending.as_mut().poll(&mut cx).is_pending());
        // Prove that accept is suspended in native code holding the server, without a sleep.
        assert!(server.inner.server.try_lock().is_err());
        assert!(queued.as_mut().poll(&mut cx).is_pending());
        wake.0.store(false, Ordering::SeqCst);

        server.close();
        server.close();
        assert!(wake.0.load(Ordering::SeqCst));
        let (pending, queued) = tokio::join!(pending, queued);
        assert!(pending.unwrap().is_none());
        assert!(queued.unwrap().is_none());
        assert!(server.inner.server.try_lock().unwrap().is_none());
        assert!(server.accept().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn close_drops_an_idle_server() {
        let server = bind();
        server.close();
        assert!(server.inner.server.try_lock().unwrap().is_none());
        assert!(server.accept().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn close_drops_server_when_a_request_is_already_ready() {
        let server = bind();
        let mut guard = server.inner.server.lock().await;
        let backend = guard.as_mut().unwrap();
        let url: url::Url = format!("https://{}", backend.local_addr().unwrap())
            .parse()
            .unwrap();
        let client = web_transport_quinn::ClientBuilder::new()
            .dangerous()
            .with_no_certificate_verification()
            .unwrap();
        let connecting = tokio::spawn(async move { client.connect(url).await });
        let request = backend.accept().await.unwrap();

        // Reproduce close losing try_lock after accept has already selected a ready request.
        server.close();
        assert!(server.inner.server.try_lock().is_err());
        assert!(server
            .inner
            .finish_accept(guard, Some(request))
            .await
            .is_none());
        assert!(server.inner.server.try_lock().unwrap().is_none());
        assert!(connecting.await.unwrap().is_err());
    }
}

/// A pending WebTransport session request from a client.
#[napi]
pub struct NapiRequest {
    // Option so we can take it in ok()/reject() which consume the Request.
    inner: Arc<Mutex<Option<web_transport_quinn::Request>>>,
    // Copied out of the request, so they stay readable once it is consumed.
    protocols: Vec<String>,
    remote_address: NapiSocketAddress,
}

impl NapiRequest {
    fn new(request: web_transport_quinn::Request) -> Self {
        Self {
            protocols: request.protocols.clone(),
            remote_address: request.conn().remote_address().into(),
            inner: Arc::new(Mutex::new(Some(request))),
        }
    }
}

/// Options for accepting a WebTransport session request.
#[napi(object)]
#[derive(Default)]
#[non_exhaustive]
pub struct NapiAcceptOptions {
    /// Subprotocol to select, which the client must have offered. Omitted selects none.
    pub protocol: Option<String>,
}

#[napi]
impl NapiRequest {
    /// Get the URL of the CONNECT request.
    #[napi(getter)]
    pub async fn url(&self) -> Result<String> {
        let inner = self.inner.clone();
        let guard = inner.lock().await;
        let request = guard
            .as_ref()
            .ok_or_else(|| Error::from_reason("request already consumed"))?;
        Ok(request.url.to_string())
    }

    /// The subprotocols the client offered, in its order of preference.
    #[napi(getter)]
    pub fn protocols(&self) -> Vec<String> {
        self.protocols.clone()
    }

    /// The client's address when the request arrived.
    #[napi(getter)]
    pub fn remote_address(&self) -> NapiSocketAddress {
        self.remote_address.clone()
    }

    /// Accept the session with 200 OK, selecting a subprotocol if given.
    ///
    /// Selecting a subprotocol the client did not offer fails without consuming the request.
    #[napi]
    pub async fn ok(&self, options: Option<NapiAcceptOptions>) -> Result<NapiSession> {
        let mut response = web_transport_quinn::proto::ConnectResponse::default();
        if let Some(protocol) = options.and_then(|options| options.protocol) {
            if !self.protocols.contains(&protocol) {
                return Err(Error::new(
                    Status::InvalidArg,
                    format!("protocol {protocol:?} was not offered by the client"),
                ));
            }
            response = response.with_protocol(protocol);
        }
        let inner = self.inner.clone();
        let request = inner
            .lock()
            .await
            .take()
            .ok_or_else(|| Error::from_reason("request already consumed"))?;
        let session = request.respond(response).await.map_err(reason)?;
        Ok(NapiSession::new(session))
    }

    /// Reject the session with the given HTTP status code.
    #[napi]
    pub async fn reject(&self, status: u16) -> Result<()> {
        let inner = self.inner.clone();
        let request = inner
            .lock()
            .await
            .take()
            .ok_or_else(|| Error::from_reason("request already consumed"))?;
        let status = http::StatusCode::from_u16(status)
            .map_err(|e| Error::from_reason(format!("invalid status code: {e}")))?;
        request.reject(status).await.map_err(reason)?;
        Ok(())
    }
}

/// An established WebTransport session; call close explicitly because pending async methods own handles.
#[napi]
pub struct NapiSession {
    inner: web_transport_quinn::Session,
    // The backend reports local closes as LocallyClosed, without their application details.
    closed: Arc<std::sync::Mutex<Option<NapiCloseInfo>>>,
}

impl NapiSession {
    fn new(inner: web_transport_quinn::Session) -> Self {
        Self {
            inner,
            closed: Arc::default(),
        }
    }
}

/// Info about why a session was closed, matching W3C WebTransportCloseInfo.
#[derive(Clone)]
#[napi(object)]
pub struct NapiCloseInfo {
    /// Application code sent when closing the session.
    pub close_code: u32,
    /// Explanation supplied by the closing endpoint.
    pub reason: String,
}

/// QUIC connection statistics, holding the members of W3C `WebTransportConnectionStats` this backend
/// measures with the spec's meaning.
#[napi(object)]
pub struct NapiStats {
    /// QUIC packets sent, including retransmissions.
    pub packets_sent: f64,
    /// QUIC packets declared lost, including lost path MTU probes.
    pub packets_lost: f64,
    /// Smoothed round-trip time in milliseconds.
    pub smoothed_rtt: f64,
    /// Minimum observed round-trip time in milliseconds.
    pub min_rtt: f64,
    /// Estimated send rate in bits per second, omitted before the congestion controller has one.
    pub estimated_send_rate: Option<f64>,
}

impl NapiStats {
    // quinn counts received UDP datagrams, which can each coalesce several QUIC packets, and its
    // byte totals include framing and retransmissions, so packetsReceived and bytes are left out.
    fn new(stats: &quinn::ConnectionStats, estimated_send_rate: Option<u64>) -> Self {
        let path = &stats.path;
        Self {
            packets_sent: path.sent_packets as f64,
            packets_lost: path.lost_packets.saturating_add(path.lost_plpmtud_probes) as f64,
            smoothed_rtt: path.rtt.as_secs_f64() * 1000.0,
            min_rtt: path.min_rtt.as_secs_f64() * 1000.0,
            estimated_send_rate: estimated_send_rate.map(|rate| rate as f64),
        }
    }
}

/// A bidirectional stream pair.
#[napi]
pub struct NapiBiStream {
    send: Option<NapiSendStream>,
    recv: Option<NapiRecvStream>,
}

impl NapiBiStream {
    fn new(send: web_transport_quinn::SendStream, recv: web_transport_quinn::RecvStream) -> Self {
        Self {
            send: Some(NapiSendStream::new(send)),
            recv: Some(NapiRecvStream::new(recv)),
        }
    }
}

#[napi]
impl NapiBiStream {
    /// Take the send stream. Can only be called once.
    #[napi]
    pub fn take_send(&mut self) -> Result<NapiSendStream> {
        self.send
            .take()
            .ok_or_else(|| Error::from_reason("send stream already taken"))
    }

    /// Take the recv stream. Can only be called once.
    #[napi]
    pub fn take_recv(&mut self) -> Result<NapiRecvStream> {
        self.recv
            .take()
            .ok_or_else(|| Error::from_reason("recv stream already taken"))
    }
}

#[napi]
impl NapiSession {
    /// The subprotocol selected by the server during WT-Available-Protocols negotiation.
    #[napi(getter)]
    pub fn protocol(&self) -> Option<String> {
        self.inner.protocol().map(str::to_string)
    }

    /// The peer's current address, which changes if the connection migrates.
    #[napi(getter)]
    pub fn remote_address(&self) -> NapiSocketAddress {
        self.inner.remote_address().into()
    }

    /// Accept an incoming unidirectional stream.
    #[napi]
    pub async fn accept_uni(&self) -> Result<NapiRecvStream> {
        // Own the session handle for the duration of the future (see module note).
        let session = self.inner.clone();
        let recv = session.accept_uni().await.map_err(reason)?;
        Ok(NapiRecvStream::new(recv))
    }

    /// Accept an incoming bidirectional stream.
    #[napi]
    pub async fn accept_bi(&self) -> Result<NapiBiStream> {
        let session = self.inner.clone();
        let (send, recv) = session.accept_bi().await.map_err(reason)?;
        Ok(NapiBiStream::new(send, recv))
    }

    /// Open a new unidirectional stream.
    #[napi]
    pub async fn open_uni(&self) -> Result<NapiSendStream> {
        let session = self.inner.clone();
        let send = session.open_uni().await.map_err(reason)?;
        Ok(NapiSendStream::new(send))
    }

    /// Open a new bidirectional stream.
    #[napi]
    pub async fn open_bi(&self) -> Result<NapiBiStream> {
        let session = self.inner.clone();
        let (send, recv) = session.open_bi().await.map_err(reason)?;
        Ok(NapiBiStream::new(send, recv))
    }

    /// Send a datagram.
    #[napi]
    pub fn send_datagram(&self, data: Buffer) -> Result<()> {
        within_runtime_if_available(|| {
            self.inner
                .send_datagram(bytes::Bytes::from(data.to_vec()))
                .map_err(reason)
        })
    }

    /// Receive a datagram.
    #[napi]
    pub async fn recv_datagram(&self) -> Result<Buffer> {
        let session = self.inner.clone();
        let data = session.read_datagram().await.map_err(reason)?;
        Ok(Buffer::from(data.to_vec()))
    }

    /// Get the maximum datagram size.
    #[napi]
    pub fn max_datagram_size(&self) -> u32 {
        within_runtime_if_available(|| self.inner.max_datagram_size() as u32)
    }

    /// The connection's statistics, which stay readable after it closes.
    #[napi]
    pub fn stats(&self) -> NapiStats {
        use web_transport_quinn::generic::Stats;

        // The inherent Session::stats shadows quinn's, whose fields it keeps private.
        let conn: &quinn::Connection = &self.inner;
        NapiStats::new(&conn.stats(), self.inner.stats().estimated_send_rate())
    }

    /// Close the session with a code and reason.
    #[napi]
    pub fn close(&self, code: u32, reason: String) {
        within_runtime_if_available(|| {
            let mut closed = self.closed.lock().unwrap();
            if closed.is_none() && self.inner.close_reason().is_none() {
                *closed = Some(NapiCloseInfo {
                    close_code: code,
                    reason: reason.clone(),
                });
            }
            self.inner.close(code, reason.as_bytes());
        });
    }

    /// Wait for normal closure with its application details, or reject on a connection failure.
    #[napi]
    pub async fn closed(&self) -> Result<NapiCloseInfo> {
        // Own both handles for the duration of the future (see module note).
        let session = self.inner.clone();
        let cache = self.closed.clone();
        let err = session.closed().await;
        // Only LocallyClosed uses these details. A peer close or connection failure can
        // win the backend's first-close race before the native connection is closed.
        let local = cache.lock().unwrap().clone();
        session_error_to_close_info(&err, local)
    }
}

/// A send stream for writing data.
#[napi]
pub struct NapiSendStream {
    inner: Arc<Mutex<web_transport_quinn::SendStream>>,
}

impl NapiSendStream {
    fn new(send: web_transport_quinn::SendStream) -> Self {
        Self {
            inner: Arc::new(Mutex::new(send)),
        }
    }
}

#[napi]
impl NapiSendStream {
    /// Write data to the stream, returning the error if the peer stopped it or the session failed.
    #[napi]
    pub async fn write(&self, data: Buffer) -> Result<Option<NapiStreamError>> {
        use web_transport_quinn::WriteError;

        // Own the shared stream for the duration of the future (see module note).
        let inner = self.inner.clone();
        let mut stream = inner.lock().await;
        let err = match stream.write_all(&data).await {
            Ok(()) => return Ok(None),
            Err(err @ WriteError::Stopped(code)) => {
                NapiStreamError::stream(Some(code), err.to_string())
            }
            Err(err @ WriteError::InvalidStopped(_)) => {
                NapiStreamError::stream(None, err.to_string())
            }
            Err(WriteError::SessionError(err)) => NapiStreamError::session(err),
            Err(err @ WriteError::ClosedStream) => return Err(Error::from_reason(err.to_string())),
        };
        Ok(Some(err))
    }

    /// Watch for the stream to close. Call before any write, since it takes the stream lock.
    ///
    /// The watch is its own object because a pending call keeps its receiver alive: awaiting
    /// on this stream would keep an abandoned one from dropping and sending its implicit FIN.
    #[napi]
    pub fn closed(&self) -> Result<NapiSendClosed> {
        let stream = self
            .inner
            .try_lock()
            .map_err(|_| Error::from_reason("send stream busy"))?;
        Ok(NapiSendClosed {
            stopped: Arc::new(Mutex::new(Some(Box::pin(stream.stopped())))),
        })
    }

    /// Signal that no more data will be written.
    #[napi]
    pub async fn finish(&self) -> Result<()> {
        let inner = self.inner.clone();
        let mut stream = inner.lock().await;
        stream.finish().map_err(reason)
    }

    /// Abruptly reset the stream with an error code.
    #[napi]
    pub async fn reset(&self, code: u32) -> Result<()> {
        let inner = self.inner.clone();
        let mut stream = inner.lock().await;
        stream.reset(code).map_err(reason)
    }
}

type Stopped = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = std::result::Result<Option<u32>, web_transport_quinn::StoppedError>,
            > + Send,
    >,
>;

/// A watch on a send stream, holding only the connection rather than the stream.
#[napi]
pub struct NapiSendClosed {
    stopped: Arc<Mutex<Option<Stopped>>>,
}

#[napi]
impl NapiSendClosed {
    /// Wait until the peer has read the whole stream (null), stopped it, or the session failed.
    /// Can only be called once.
    #[napi]
    pub async fn wait(&self) -> Result<Option<NapiStreamError>> {
        use web_transport_quinn::StoppedError;

        // Own the shared state for the duration of the future (see module note).
        let stopped = self.stopped.clone();
        let stopped = stopped
            .lock()
            .await
            .take()
            .ok_or_else(|| Error::from_reason("already waited"))?;
        Ok(match stopped.await {
            Ok(None) => None,
            Ok(Some(code)) => Some(NapiStreamError::stream(
                Some(code),
                format!("STOP_SENDING: {code}"),
            )),
            Err(StoppedError::SessionError(err)) => Some(NapiStreamError::session(err)),
            Err(err @ StoppedError::InvalidCode(_)) => {
                Some(NapiStreamError::stream(None, err.to_string()))
            }
        })
    }
}

/// A receive stream for reading data.
#[napi]
pub struct NapiRecvStream {
    inner: Arc<Mutex<web_transport_quinn::RecvStream>>,
    // Signal cancellation before stop waits for the receive-stream mutex.
    stopped: watch::Sender<bool>,
}

impl NapiRecvStream {
    fn new(recv: web_transport_quinn::RecvStream) -> Self {
        let (stopped, _) = watch::channel(false);
        Self {
            inner: Arc::new(Mutex::new(recv)),
            stopped,
        }
    }
}

#[napi]
impl NapiRecvStream {
    /// Read up to `max_size` bytes from the stream. Returns null on FIN, or the error if the
    /// peer reset the stream or the session failed. Local cancellation rejects the read.
    #[napi]
    pub async fn read(&self, max_size: u32) -> Result<Option<Either<Buffer, NapiStreamError>>> {
        use web_transport_quinn::ReadError;

        // Own the shared stream and cancellation receiver for the future (see module note).
        let inner = self.inner.clone();
        let mut stopped = self.stopped.subscribe();
        let mut stream = inner.lock().await;
        if *stopped.borrow() {
            return Err(Error::from_reason(ReadError::ClosedStream.to_string()));
        }
        let result = tokio::select! {
            biased;
            _ = stopped.changed() => return Err(Error::from_reason(ReadError::ClosedStream.to_string())),
            result = stream.read_chunk(max_size as usize, true) => result,
        };
        let err = match result {
            Ok(chunk) => {
                return Ok(chunk.map(|chunk| Either::A(Buffer::from(chunk.bytes.to_vec()))))
            }
            Err(err @ ReadError::Reset(code)) => {
                NapiStreamError::stream(Some(code), err.to_string())
            }
            Err(err @ ReadError::InvalidReset(_)) => NapiStreamError::stream(None, err.to_string()),
            Err(ReadError::SessionError(err)) => NapiStreamError::session(err),
            Err(err @ (ReadError::ClosedStream | ReadError::IllegalOrderedRead)) => {
                return Err(Error::from_reason(err.to_string()))
            }
        };
        Ok(Some(Either::B(err)))
    }

    /// Tell the peer to stop sending with the given code; an already terminal stream is a no-op.
    #[napi]
    pub async fn stop(&self, code: u32) -> Result<()> {
        let inner = self.inner.clone();
        self.stopped.send_replace(true);
        let mut stream = inner.lock().await;
        // ClosedStream only means FIN, reset, or an earlier stop already made this terminal.
        let _ = stream.stop(code);
        Ok(())
    }
}

#[cfg(test)]
mod test;
