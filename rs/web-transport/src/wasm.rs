use bytes::{Buf, BufMut, Bytes};
use url::Url;

pub use web_transport_wasm::CongestionControl;

// Export the Wasm implementation to simplify Cargo.toml
pub use web_transport_wasm as wasm;

/// Configure browser WebTransport sessions before choosing a certificate policy.
pub struct ClientBuilder {
    inner: web_transport_wasm::ClientBuilder,
}

impl Default for ClientBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientBuilder {
    /// Start with the default browser options.
    pub fn new() -> Self {
        Self {
            inner: web_transport_wasm::ClientBuilder::new(),
        }
    }

    /// Suggest a congestion control strategy to the browser.
    pub fn with_congestion_control(self, cc: CongestionControl) -> Self {
        Self {
            inner: self.inner.with_congestion_control(cc),
        }
    }

    /// Advertise the application protocols (subprotocols) offered for negotiation.
    ///
    /// The server selects one of these, available afterwards via [`Session::protocol`].
    pub fn with_protocols<I, S>(self, protocols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            inner: self.inner.with_protocols(protocols),
        }
    }

    /// Accept server certificates matching one of these SHA-256 fingerprints.
    pub fn with_server_certificate_hashes(self, hashes: Vec<Vec<u8>>) -> Result<Client, Error> {
        Ok(Client {
            inner: self.inner.with_server_certificate_hashes(hashes),
        })
    }

    /// Use the browser’s trust store to authenticate the server.
    pub fn with_system_roots(self) -> Result<Client, Error> {
        Ok(Client {
            inner: self.inner.with_system_roots(),
        })
    }
}

/// Reusable options for opening browser WebTransport sessions.
#[derive(Clone, Debug)]
pub struct Client {
    inner: web_transport_wasm::Client,
}

impl Client {
    /// Open a session and wait for the browser to complete the handshake.
    pub async fn connect(&self, url: Url) -> Result<Session, Error> {
        Ok(self.inner.connect(url).await?.into())
    }
}

/// A WebTransport session managed by the browser.
#[derive(Clone, PartialEq, Eq)]
pub struct Session(web_transport_wasm::Session);

impl Session {
    /// Wait for the next unidirectional stream from the peer.
    pub async fn accept_uni(&self) -> Result<RecvStream, Error> {
        let stream = self.0.accept_uni().await?;
        Ok(RecvStream(stream))
    }

    /// Accept the next bidirectional stream as writable and readable halves.
    pub async fn accept_bi(&self) -> Result<(SendStream, RecvStream), Error> {
        let (s, r) = self.0.accept_bi().await?;
        Ok((SendStream(s), RecvStream(r)))
    }

    /// Open a bidirectional stream and return its writable and readable halves.
    pub async fn open_bi(&self) -> Result<(SendStream, RecvStream), Error> {
        let (s, r) = self.0.open_bi().await?;
        Ok((SendStream(s), RecvStream(r)))
    }

    /// Open a send-only stream to the peer.
    pub async fn open_uni(&self) -> Result<SendStream, Error> {
        self.0.open_uni().await.map(SendStream)
    }

    /// Close the connection immediately
    pub fn close(&self, code: u32, reason: &str) {
        self.0.close(code, reason)
    }

    /// Wait for the session to end and return the reason.
    pub async fn closed(&self) -> Error {
        self.0.closed().await
    }

    /// Send a datagram.
    pub async fn send_datagram(&self, payload: Bytes) -> Result<(), Error> {
        self.0.send_datagram(payload).await
    }

    /// Wait for the next incoming datagram.
    pub async fn recv_datagram(&self) -> Result<Bytes, Error> {
        self.0.recv_datagram().await
    }

    /// Return the URL used to create the session.
    ///
    /// Always `Some` on this platform; the browser API has no raw QUIC session.
    /// Matches the native signature so callers compile on both targets.
    pub fn url(&self) -> Option<&Url> {
        Some(self.0.url())
    }

    /// Return the application protocol used to create the session.
    ///
    /// This is the negotiated subprotocol, or `None` when none was negotiated.
    pub fn protocol(&self) -> Option<&str> {
        self.0.protocol()
    }
}

impl From<web_transport_wasm::Session> for Session {
    fn from(session: web_transport_wasm::Session) -> Self {
        Session(session)
    }
}

/// The writable direction of a browser WebTransport stream.
pub struct SendStream(web_transport_wasm::SendStream);

impl SendStream {
    /// Write some of the given data to the stream.
    pub async fn write(&mut self, buf: &[u8]) -> Result<usize, Error> {
        // NOTE: web-transport-wasm writes the entire buffer.
        self.0.write(buf).await?;
        Ok(buf.len())
    }

    /// Write some of the given buffer to the stream.
    pub async fn write_buf<B: Buf>(&mut self, buf: &mut B) -> Result<usize, Error> {
        self.0.write_buf(buf).await
    }

    /// Set the send order. Higher values take precedence.
    pub fn set_priority(&mut self, order: i32) {
        self.0.set_priority(order)
    }

    /// Send a QUIC reset code.
    pub fn reset(&mut self, code: u32) {
        self.0.reset(code)
    }

    /// Mark the stream as finished.
    ///
    /// This is automatically called on Drop, but can be called manually.
    pub fn finish(&mut self) -> Result<(), Error> {
        self.0.finish()?;
        Ok(())
    }

    /// Block until the stream has been closed and return the error code, if any.
    pub async fn closed(&mut self) -> Result<Option<u32>, Error> {
        self.0.closed().await
    }
}

/// The readable direction of a browser WebTransport stream.
pub struct RecvStream(web_transport_wasm::RecvStream);

impl RecvStream {
    /// Attempt to read a chunk of unbuffered data.
    pub async fn read(&mut self, max: usize) -> Result<Option<Bytes>, Error> {
        self.0.read(max).await
    }

    /// Attempt to read from the stream into the given buffer.
    pub async fn read_buf<B: BufMut>(&mut self, buf: &mut B) -> Result<Option<usize>, Error> {
        self.0.read_buf(buf).await
    }

    /// Send a `STOP_SENDING` QUIC code.
    pub fn stop(&mut self, code: u32) {
        self.0.stop(code)
    }

    /// Block until the stream has been closed and return the error code, if any.
    pub async fn closed(&mut self) -> Result<Option<u32>, Error> {
        self.0.closed().await
    }
}

/// A browser WebTransport session or stream error.
pub type Error = web_transport_wasm::Error;
