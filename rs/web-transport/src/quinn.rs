use bytes::{Buf, BufMut, Bytes};
use url::Url;

// Export the Quinn implementation to simplify Cargo.toml
pub use web_transport_quinn as quinn;

pub use web_transport_quinn::CongestionControl;

/// Create a [Client] that can be used to dial multiple [Session]s.
/// Build a client before cloning it to share its endpoints and configuration.
#[derive(Default)]
pub struct ClientBuilder {
    inner: quinn::ClientBuilder,
    protocols: Vec<String>,
}

impl ClientBuilder {
    /// Start with the default Quinn client options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Use the supplied QUIC transport configuration instead of
    /// [`quinn::default_transport_config`].
    ///
    /// Explicit congestion control overrides only its controller, regardless of
    /// the order this method and [`Self::with_congestion_control`] are called.
    pub fn with_transport_config(self, transport: quinn::quinn::TransportConfig) -> Self {
        Self {
            inner: self.inner.with_transport_config(transport),
            ..self
        }
    }

    /// Allow a lower latency congestion controller.
    pub fn with_congestion_control(self, cc: CongestionControl) -> Self {
        Self {
            inner: self.inner.with_congestion_control(cc),
            ..self
        }
    }

    /// Advertise the application protocols (subprotocols) offered for negotiation.
    ///
    /// The server selects one of these, available afterwards via [`Session::protocol`].
    pub fn with_protocols<I, S>(mut self, protocols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.protocols = protocols
            .into_iter()
            .map(|p| p.as_ref().to_string())
            .collect();
        self
    }

    /// Accept the server's certificate hashes (sha256) instead of using a root CA.
    pub fn with_server_certificate_hashes(self, hashes: Vec<Vec<u8>>) -> Result<Client, Error> {
        Ok(Client {
            inner: self.inner.with_server_certificate_hashes(hashes)?,
            protocols: self.protocols,
        })
    }

    /// Verify the server certificate with the operating system's trust store.
    ///
    /// See [`web_transport_quinn::ClientBuilder::with_system_roots`].
    pub fn with_system_roots(self) -> Result<Client, Error> {
        Ok(Client {
            inner: self.inner.with_system_roots()?,
            protocols: self.protocols,
        })
    }
}

/// Used to dial multiple [Session]s.
///
/// On native targets, convert a configured [`quinn::Client`] with [`Client::from`]
/// to preserve its endpoints, TLS and transport configuration.
#[derive(Clone, Debug)]
pub struct Client {
    inner: quinn::Client,
    protocols: Vec<String>,
}

/// Wrap a configured native client without changing its endpoints or configuration.
impl From<quinn::Client> for Client {
    fn from(inner: quinn::Client) -> Self {
        Self {
            inner,
            protocols: Vec::new(),
        }
    }
}

impl Client {
    /// Replace the application protocols (subprotocols) offered by this native client.
    ///
    /// Conversion starts with no offers; an empty iterator clears them. Clones share
    /// the native client, but retain independent offers. The server's selection is
    /// available through [`Session::protocol`].
    pub fn with_protocols<I, S>(mut self, protocols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.protocols = protocols
            .into_iter()
            .map(|p| p.as_ref().to_string())
            .collect();
        self
    }

    /// Connect to the server.
    pub async fn connect(&self, url: Url) -> Result<Session, Error> {
        let request =
            quinn::proto::ConnectRequest::new(url).with_protocols(self.protocols.iter().cloned());
        Ok(self.inner.connect(request).await?.into())
    }
}

/// Used to accept incoming connections and create [Session]s. (native only)
///
/// NOTE: This is not supported in the WASM runtime, as browsers are clients.
///
/// Use a [web_transport_quinn::ServerBuilder] to create a [web_transport_quinn::Server] and then `Into<Server>`.
/// Alternatively, establish a [web_transport_quinn::Session] directly and then `Into<Session>`.
pub struct Server {
    inner: quinn::Server,
}

impl From<quinn::Server> for Server {
    fn from(server: quinn::Server) -> Self {
        Self { inner: server }
    }
}

impl Server {
    /// Accept an incoming connection.
    pub async fn accept(&mut self) -> Result<Option<Session>, Error> {
        match self.inner.accept().await {
            // TODO add sub-protocol support
            Some(session) => Ok(Some(session.ok().await?.into())),
            None => Ok(None),
        }
    }
}

/// A WebTransport Session, able to accept/create streams and send/recv datagrams.
///
/// Clones share the connection. Dropping the final Session handle closes it immediately,
/// even if streams remain. An explicit [`Self::close`] already in progress retains its
/// bounded graceful close.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    inner: quinn::Session,
}

impl Session {
    /// Block until the peer creates a new unidirectional stream.
    ///
    /// Won't return None unless the connection is closed.
    pub async fn accept_uni(&self) -> Result<RecvStream, Error> {
        let stream = self.inner.accept_uni().await?;
        Ok(RecvStream::new(stream))
    }

    /// Block until the peer creates a new bidirectional stream.
    pub async fn accept_bi(&self) -> Result<(SendStream, RecvStream), Error> {
        let (s, r) = self.inner.accept_bi().await?;
        Ok((SendStream::new(s), RecvStream::new(r)))
    }

    /// Open a new bidirectional stream, which may block when there are too many concurrent streams.
    pub async fn open_bi(&self) -> Result<(SendStream, RecvStream), Error> {
        Ok(self
            .inner
            .open_bi()
            .await
            .map(|(s, r)| (SendStream::new(s), RecvStream::new(r)))?)
    }

    /// Open a new unidirectional stream, which may block when there are too many concurrent streams.
    pub async fn open_uni(&self) -> Result<SendStream, Error> {
        Ok(self.inner.open_uni().await.map(SendStream::new)?)
    }

    /// Send a datagram over the network.
    ///
    /// QUIC datagrams may be dropped for any reason:
    /// - Network congestion.
    /// - Random packet loss.
    /// - Payload is larger than `max_datagram_size()`
    /// - Peer is not receiving datagrams.
    /// - Peer has too many outstanding datagrams.
    /// - ???
    pub async fn send_datagram(&self, payload: Bytes) -> Result<(), Error> {
        // NOTE: This is not async, but we need to make it async to match the wasm implementation.
        Ok(self.inner.send_datagram(payload)?)
    }

    /// The maximum size of a datagram that can be sent.
    pub async fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    /// Receive a datagram over the network.
    pub async fn recv_datagram(&self) -> Result<Bytes, Error> {
        Ok(self.inner.read_datagram().await?)
    }

    /// Close with a code and reason, attempting graceful capsule delivery within a bounded timeout.
    pub fn close(&self, code: u32, reason: &str) {
        self.inner.close(code, reason.as_bytes())
    }

    /// Block until the connection is closed.
    pub async fn closed(&self) -> Error {
        self.inner.closed().await.into()
    }

    /// Return the URL used to create the session, or `None` for a raw QUIC
    /// session established without an HTTP/3 CONNECT request.
    pub fn url(&self) -> Option<&Url> {
        self.inner.request().map(|request| &request.url)
    }

    /// Return the HTTP/3 CONNECT response and its headers, or `None` for raw QUIC.
    pub fn response(&self) -> Option<&quinn::proto::ConnectResponse> {
        self.inner.response()
    }

    /// Return the application protocol used to create the session.
    ///
    /// For a WebTransport session this is the negotiated subprotocol; for a raw QUIC
    /// session it is the negotiated ALPN.
    pub fn protocol(&self) -> Option<&str> {
        self.inner.protocol()
    }
}

/// Convert a `web_transport_quinn::Session` into a `web_transport::Session`.
impl From<quinn::Session> for Session {
    fn from(session: quinn::Session) -> Self {
        Session { inner: session }
    }
}

/// An outgoing stream of bytes to the peer.
///
/// QUIC streams have flow control, which means the send rate is limited by the peer's receive window.
/// The stream will be closed with a graceful FIN when dropped.
pub struct SendStream {
    inner: quinn::SendStream,
}

impl SendStream {
    fn new(inner: quinn::SendStream) -> Self {
        Self { inner }
    }

    /// Write some of the buffer to the stream.
    #[must_use = "returns the number of bytes written"]
    pub async fn write(&mut self, buf: &[u8]) -> Result<usize, Error> {
        self.inner.write(buf).await.map_err(Into::into)
    }

    /// Write some of the buffer to the stream, advancing the internal position.
    pub async fn write_buf<B: Buf>(&mut self, buf: &mut B) -> Result<usize, Error> {
        // We use copy_to_bytes+write_chunk so if Bytes is provided, we can avoid allocating.
        let size = buf.chunk().len();
        let chunk = buf.copy_to_bytes(size);
        self.inner.write_chunk(chunk).await?;
        Ok(size)
    }

    /// Set the stream's priority.
    ///
    /// Streams with higher values will be sent first, but are not guaranteed to arrive first.
    pub fn set_priority(&mut self, order: i32) {
        self.inner.set_priority(order).ok();
    }

    /// Send an immediate reset code, closing the stream.
    pub fn reset(&mut self, code: u32) {
        self.inner.reset(code).ok();
    }

    /// Mark the stream as finished.
    ///
    /// This is automatically called on Drop, but can be called manually.
    pub fn finish(&mut self) -> Result<(), Error> {
        self.inner
            .finish()
            .map_err(|_| Error::Write(quinn::WriteError::ClosedStream))?;
        Ok(())
    }

    /// Return the peer's stop code, `None` on completion, or an error for an invalid code.
    pub async fn closed(&mut self) -> Result<Option<u32>, Error> {
        Ok(self
            .inner
            .stopped()
            .await
            .map_err(quinn::WriteError::from)?)
    }
}

/// An incoming stream of bytes from the peer.
///
/// All bytes are flushed in order and the stream is flow controlled.
/// The stream will be closed with STOP_SENDING code=0 when dropped.
pub struct RecvStream {
    inner: quinn::RecvStream,
}

impl RecvStream {
    fn new(inner: quinn::RecvStream) -> Self {
        Self { inner }
    }

    /// Read the next chunk of data with the provided maximum size.
    ///
    /// This returns a chunk of data instead of copying, which may be more efficient.
    pub async fn read(&mut self, max: usize) -> Result<Option<Bytes>, Error> {
        Ok(self
            .inner
            .read_chunk(max, true)
            .await?
            .map(|chunk| chunk.bytes))
    }

    /// Read some data into the provided buffer.
    ///
    /// The number of bytes read is returned, or None if the stream is closed.
    /// The buffer will be advanced by the number of bytes read.
    pub async fn read_buf<B: BufMut>(&mut self, buf: &mut B) -> Result<Option<usize>, Error> {
        let dst = buf.chunk_mut();
        let dst = unsafe { &mut *(dst as *mut _ as *mut [u8]) };

        let size = match self.inner.read(dst).await? {
            Some(size) if size > 0 => size,
            _ => return Ok(None),
        };

        unsafe { buf.advance_mut(size) };

        Ok(Some(size))
    }

    /// Send a `STOP_SENDING` QUIC code.
    pub fn stop(&mut self, code: u32) {
        self.inner.stop(code).ok();
    }

    /// Return the peer's reset code or an error for an invalid code.
    /// A clean finish or local [`Self::stop`] can return `None`.
    pub async fn closed(&mut self) -> Result<Option<u32>, Error> {
        Ok(self
            .inner
            .received_reset()
            .await
            .map_err(quinn::ReadError::from)?)
    }
}

/// A WebTransport error.
///
/// The source can either be a session error or a stream error.
/// TODO This interface is currently not generic.
#[derive(Debug, thiserror::Error, Clone)]
pub enum Error {
    /// An operation on an established session failed.
    #[error("session error")]
    Session(#[from] quinn::SessionError),

    /// The server could not establish or respond to a session request.
    #[error("server error")]
    Server(#[from] quinn::ServerError),

    /// Client configuration or connection setup failed.
    #[error("client error")]
    Client(#[from] quinn::ClientError),

    /// Writing to a stream failed.
    #[error("write error")]
    Write(#[source] quinn::WriteError),

    /// Reading from a stream failed.
    #[error("read error")]
    Read(#[source] quinn::ReadError),
}

impl From<quinn::WriteError> for Error {
    fn from(e: quinn::WriteError) -> Self {
        match e {
            quinn::WriteError::SessionError(e) => Error::Session(e),
            e => Error::Write(e),
        }
    }
}
impl From<quinn::ReadError> for Error {
    fn from(e: quinn::ReadError) -> Self {
        match e {
            quinn::ReadError::SessionError(e) => Error::Session(e),
            e => Error::Read(e),
        }
    }
}

impl Error {
    /// Return the peer's CONNECT rejection response, including repeated headers (native only).
    pub fn response(&self) -> Option<&quinn::proto::ConnectResponse> {
        match self {
            Self::Client(quinn::ClientError::HttpError(quinn::ConnectError::ErrorStatus(
                response,
            ))) => Some(response),
            _ => None,
        }
    }
}

#[cfg(test)]
mod response_tests {
    use super::*;

    #[test]
    fn rejection_response_survives_router_error() {
        let response = quinn::proto::ConnectResponse::new(quinn::http::StatusCode::FORBIDDEN)
            .with_header(
                quinn::http::header::SET_COOKIE,
                quinn::http::HeaderValue::from_static("a=1"),
            )
            .with_header(
                quinn::http::header::SET_COOKIE,
                quinn::http::HeaderValue::from_static("b=2"),
            );
        let error = Error::from(quinn::ClientError::HttpError(
            quinn::ConnectError::ErrorStatus(Box::new(response)),
        ));
        let response = error.response().unwrap();
        assert_eq!(response.status, quinn::http::StatusCode::FORBIDDEN);
        assert_eq!(response.headers.get_all("set-cookie").iter().count(), 2);
    }
}
