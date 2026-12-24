use crate::{ez, h3, waiters::Parked, ClientError, RecvStream, SendStream, SessionError};

use bytes::{Bytes, BytesMut};
use futures::{stream::FuturesUnordered, Stream, StreamExt};
use kio::{Fan, Waiter};
use web_transport_proto::{ConnectRequest, ConnectResponse, Frame, StreamUni, VarInt};

use std::{
    future::Future,
    io::Cursor,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    task::{ready, Context, Poll, Waker},
};

// "cnno" in ascii; if you see this then close(code)
// hex: 0x636E6E6F, or 0x52E50ACE926F as an HTTP error code
// decimal: 1668181615, or 91143682298479 as an HTTP error code
const DROP_CODE: u64 = web_transport_proto::error_to_http3(0x636E6E6F);

struct ConnectionDrop {
    conn: ez::Connection,
    reader: Option<tokio::task::AbortHandle>,
}

impl Drop for ConnectionDrop {
    fn drop(&mut self) {
        if !self.conn.is_closed() {
            tracing::warn!("connection dropped without calling `close`");
            self.conn.close(DROP_CODE, "connection dropped");
        }

        if let Some(reader) = &self.reader {
            reader.abort();
        }
    }
}

/// An established WebTransport session, acting like a full QUIC connection.
///
/// It is important to remember that WebTransport is layered on top of QUIC:
///   1. Each stream starts with a few bytes identifying the stream type and session ID.
///   2. Error codes are encoded with the session ID, so they aren't full QUIC error codes.
///   3. Stream IDs may have gaps in them, used by HTTP/3 transparent to the application.
///
/// Clones share ownership of the session. Dropping the final `Connection` initiates
/// immediate closure, including raw QUIC sessions. Streams and underlying
/// [`ez::Connection`] handles do not keep the session alive. Call
/// [`close`](Self::close) first to choose the close code and reason.
#[derive(Clone)]
pub struct Connection {
    conn: ez::Connection,

    // Shared only by frontend clones, never by background tasks or streams.
    #[allow(dead_code)]
    drop: Arc<ConnectionDrop>,

    // The session ID, as determined by the stream ID of the connect request.
    session_id: Option<VarInt>,

    // The accept logic is stateful, so use an Arc<Mutex> to share it.
    accept: Option<Arc<Mutex<SessionAccept>>>,

    // Cache the headers in front of each stream we open.
    header_uni: Vec<u8>,
    header_bi: Vec<u8>,
    #[allow(unused)]
    header_datagram: Vec<u8>,

    // Held only so our control stream stays open until dropped.
    #[allow(dead_code)]
    control: Option<Arc<ez::SendStream>>,

    // The request and response that were sent and received.
    // Both are None for a raw QUIC session.
    request: Option<ConnectRequest>,
    response: Option<ConnectResponse>,

    // The ALPN negotiated by the QUIC handshake, for raw QUIC sessions. Quiche only
    // exposes it as an allocating `alpn()` call, so `protocol()` has nothing in the
    // connection to borrow from and needs somewhere to keep the result.
    //
    // Resolved on first read rather than at construction: `raw()` accepts any
    // connection, including one whose handshake has not completed and so has no ALPN
    // yet. Only a successful read is latched, so an early call cannot pin `None` for
    // the life of the session. Shared across clones.
    //
    // Unused by HTTP/3 sessions, which read the subprotocol out of the response.
    alpn: Arc<OnceLock<String>>,

    // Opening a stream is two steps — take the stream, then write the WebTransport
    // header — so a `Pending` in the middle has to resume rather than start over.
    //
    // A plain state machine, not a retained future: `ez` exposes every step as a
    // `poll_*`, so there is nothing to box. Per-clone, matching the poll trait's
    // "clone the session for concurrency".
    open_uni: OpenUni,
    open_bi: OpenBi,

    // Both `SessionAccept` and `ez` hold their waiters weakly, so the handle this clone
    // registered with has to outlive the poll that made it: one cell per operation,
    // per-clone, like the state above.
    parked_accept_uni: Parked,
    parked_accept_bi: Parked,
    parked_open_uni: Parked,
    parked_open_bi: Parked,
    parked_recv_datagram: Parked,
    parked_closed: Parked,
}

/// Where an in-progress `poll_open_uni` got to.
#[derive(Default)]
enum OpenUni {
    #[default]
    Idle,
    /// Stream taken, header partially written.
    Header { send: ez::SendStream, offset: usize },
}

/// Where an in-progress `poll_open_bi` got to.
#[derive(Default)]
enum OpenBi {
    #[default]
    Idle,
    /// Streams taken, header partially written. Boxed because a stream pair is
    /// several times larger than `Idle`, which every session clone carries.
    Header(Box<OpenBiHeader>),
}

struct OpenBiHeader {
    send: ez::SendStream,
    recv: ez::RecvStream,
    offset: usize,
}

impl Clone for OpenUni {
    /// A clone starts idle; the operation in flight stays with the handle that
    /// started it.
    fn clone(&self) -> Self {
        Self::Idle
    }
}

impl Clone for OpenBi {
    fn clone(&self) -> Self {
        Self::Idle
    }
}

impl Connection {
    pub(super) fn new(
        conn: ez::Connection,
        settings: h3::Settings,
        connect: h3::Connected,
    ) -> Self {
        // The session ID is the stream ID of the CONNECT request.
        let session_id = connect.session_id();

        // Cache the tiny header we write in front of each stream we open.
        let mut header_uni = Vec::new();
        StreamUni::WEBTRANSPORT.encode(&mut header_uni);
        session_id.encode(&mut header_uni);

        let mut header_bi = Vec::new();
        Frame::WEBTRANSPORT.encode(&mut header_bi);
        session_id.encode(&mut header_bi);

        let mut header_datagram = Vec::new();
        session_id.encode(&mut header_datagram);

        // Accept logic is stateful, so use an Arc<Mutex> to share it.
        let accept = SessionAccept::new(conn.clone(), session_id);

        tracing::debug!(request = ?connect.request, "WebTransport connection established");
        let request = connect.request.clone();
        let response = connect.response.clone();

        // The capsule reader owns transport handles, never frontend ownership.
        // Every end of the capsule reader closes the connection, which ends the discard too.
        let reader = tokio::spawn(futures::future::join(
            Self::run_closed(conn.clone(), connect),
            discard(settings.recv),
        ));
        let drop = Arc::new(ConnectionDrop {
            conn: conn.clone(),
            reader: Some(reader.abort_handle()),
        });

        Self {
            conn,
            drop,
            accept: Some(Arc::new(Mutex::new(accept))),
            session_id: Some(session_id),
            header_uni,
            header_bi,
            header_datagram,
            request: Some(request),
            response: Some(response),
            alpn: Default::default(),
            control: Some(Arc::new(settings.send)),
            open_uni: OpenUni::Idle,
            open_bi: OpenBi::Idle,
            parked_accept_uni: Parked::default(),
            parked_accept_bi: Parked::default(),
            parked_open_uni: Parked::default(),
            parked_open_bi: Parked::default(),
            parked_recv_datagram: Parked::default(),
            parked_closed: Parked::default(),
        }
    }

    // Keep reading from the control stream until it's closed.
    async fn run_closed(conn: ez::Connection, mut connect: h3::Connected) {
        let mut reader = web_transport_proto::Http3CapsuleReader::new(&mut connect.recv);
        loop {
            match reader.read().await {
                Ok(Some(web_transport_proto::Capsule::CloseWebTransportSession {
                    code,
                    reason,
                })) => {
                    // TODO We shouldn't be closing the QUIC connection with the same error.
                    // Instead, we should return it to the application.
                    conn.close(web_transport_proto::error_to_http3(code), &reason);
                    return;
                }
                Ok(Some(web_transport_proto::Capsule::Grease { .. })) => {}
                Ok(Some(web_transport_proto::Capsule::Unknown { typ, payload })) => {
                    tracing::warn!("unknown capsule: type={typ} size={}", payload.len());
                }
                Ok(None) => {
                    conn.close(web_transport_proto::error_to_http3(0), "");
                    return;
                }
                Err(_) => {
                    if !conn.is_closed() {
                        // H3_MESSAGE_ERROR: the CONNECT stream did not contain valid capsules.
                        conn.close(0x10e, "invalid CONNECT capsule stream");
                    }
                    return;
                }
            }
        }
    }

    /// Connect using an established QUIC connection if you want to create the connection yourself.
    ///
    /// This will only work with a brand new QUIC connection using the HTTP/3 ALPN.
    pub async fn connect(
        conn: ez::Connection,
        request: impl Into<ConnectRequest>,
    ) -> Result<Connection, ClientError> {
        // Perform the H3 handshake by sending/reciving SETTINGS frames.
        let settings = h3::Settings::connect(&conn).await?;

        // Send the HTTP/3 CONNECT request.
        let connect = h3::Connected::open(&conn, request).await?;

        // Return the resulting session with a reference to the control/connect streams.
        // If either stream is closed, then the session will be closed, so we need to keep them around.
        let session = Connection::new(conn, settings, connect);

        Ok(session)
    }

    /// Accept a new unidirectional stream.
    ///
    /// Waits for a new incoming unidirectional stream from the remote peer.
    /// Returns a [RecvStream] that can be used to read data from the stream.
    pub async fn accept_uni(&self) -> Result<RecvStream, SessionError> {
        if let Some(accept) = &self.accept {
            // `kio::wait` owns the waiter, so dropping this future — a `timeout` that
            // expires, say — also drops its registration in `SessionAccept`.
            kio::wait(|waiter| poll_accept_uni_shared(accept, waiter)).await
        } else {
            self.conn
                .accept_uni()
                .await
                .map(RecvStream::new)
                .map_err(Into::into)
        }
    }

    /// Accept a new bidirectional stream.
    ///
    /// Waits for a new incoming bidirectional stream from the remote peer.
    /// Returns a ([SendStream], [RecvStream]) pair for sending and receiving data.
    pub async fn accept_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        if let Some(accept) = &self.accept {
            kio::wait(|waiter| poll_accept_bi_shared(accept, waiter)).await
        } else {
            self.conn
                .accept_bi()
                .await
                .map(|(send, recv)| (SendStream::new(send), RecvStream::new(recv)))
                .map_err(Into::into)
        }
    }

    /// Open a new unidirectional stream.
    ///
    /// Creates a new outgoing unidirectional stream to the remote peer.
    /// Returns a [SendStream] that can be used to send data.
    pub async fn open_uni(&self) -> Result<SendStream, SessionError> {
        let mut send = self.conn.open_uni().await?;

        send.write_all(&self.header_uni)
            .await
            .map_err(SessionError::Header)?;

        Ok(SendStream::new(send))
    }

    /// Open a new bidirectional stream.
    ///
    /// Creates a new outgoing bidirectional stream to the remote peer.
    /// Returns a ([SendStream], [RecvStream]) pair for sending and receiving data.
    pub async fn open_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        let (mut send, recv) = self.conn.open_bi().await?;

        send.write_all(&self.header_bi)
            .await
            .map_err(SessionError::Header)?;

        Ok((SendStream::new(send), RecvStream::new(recv)))
    }

    /// Asynchronously receives an application datagram from the remote peer.
    ///
    /// This method is used to receive an application datagram sent by the remote
    /// peer over the connection.
    /// It waits for a datagram to become available and returns the received bytes.
    pub async fn read_datagram(&self) -> Result<Bytes, SessionError> {
        let datagram = self
            .conn
            .read_datagram()
            .await
            .map_err(SessionError::from)?;

        self.strip_datagram_header(datagram)
    }

    /// Validate and remove the session ID a WebTransport datagram carries.
    fn strip_datagram_header(&self, mut datagram: Bytes) -> Result<Bytes, SessionError> {
        let mut cursor = Cursor::new(&datagram);

        if let Some(session_id) = self.session_id {
            // We have to check and strip the session ID from the datagram.
            let actual_id = VarInt::decode(&mut cursor).map_err(|_| SessionError::Unknown)?;
            if actual_id != session_id {
                return Err(SessionError::Unknown);
            }
        }

        // Return the datagram without the session ID.
        Ok(datagram.split_off(cursor.position() as usize))
    }

    /// Sends an application datagram to the remote peer.
    ///
    /// Datagrams are unreliable and may be dropped or delivered out of order.
    /// The data must be smaller than [`max_datagram_size`](Self::max_datagram_size).
    pub fn send_datagram(&self, data: Bytes) -> Result<(), SessionError> {
        if !self.header_datagram.is_empty() {
            // Unfortunately, we need to allocate/copy each datagram because of the quiche API.
            // Pls go +1 if you care: https://github.com/quiche-rs/quiche/issues/1724
            let mut buf = BytesMut::with_capacity(self.header_datagram.len() + data.len());

            // Prepend the datagram with the header indicating the session ID.
            buf.extend_from_slice(&self.header_datagram);
            buf.extend_from_slice(&data);

            self.conn.send_datagram(buf.into())?;
        } else {
            self.conn.send_datagram(data)?;
        }

        Ok(())
    }

    /// Computes the maximum size of datagrams that may be passed to
    /// [`send_datagram`](Self::send_datagram).
    ///
    /// Returns `0` when the peer did not negotiate the QUIC datagram extension
    /// (or the value is otherwise unavailable) — in that case
    /// [`send_datagram`](Self::send_datagram) will drop everything.
    pub fn max_datagram_size(&self) -> usize {
        match self.conn.max_datagram_size() {
            Some(mtu) => mtu.saturating_sub(self.header_datagram.len()),
            None => 0,
        }
    }

    /// Immediately close the connection with an error code and reason.
    ///
    /// The error code is a u32 with WebTransport since it shares the error space with HTTP/3.
    pub fn close(&self, code: u32, reason: &str) {
        let code = if self.session_id.is_some() {
            web_transport_proto::error_to_http3(code)
        } else {
            code.into()
        };

        self.conn.close(code, reason)
    }

    /// Wait until the session is closed, returning the error.
    ///
    /// This method will block until the connection is closed by either the remote peer or locally.
    pub async fn closed(&self) -> SessionError {
        self.conn.closed().await.into()
    }

    /// Create a new session from a raw QUIC connection.
    ///
    /// This is used to pretend like a QUIC connection is a WebTransport session,
    /// making it easier to support WebTransport and raw QUIC simultaneously.
    ///
    /// There is no HTTP/3 exchange, so [`Self::request`] and [`Self::response`] both
    /// return `None`. [`Self::protocol`] reports the ALPN negotiated by the QUIC
    /// handshake, read from `conn` on demand.
    pub fn raw(conn: ez::Connection) -> Self {
        let drop = Arc::new(ConnectionDrop {
            conn: conn.clone(),
            reader: None,
        });

        Self {
            conn,
            drop,
            session_id: None,
            header_uni: Default::default(),
            header_bi: Default::default(),
            header_datagram: Default::default(),
            accept: None,
            control: None,
            request: None,
            response: None,
            alpn: Default::default(),
            open_uni: OpenUni::Idle,
            open_bi: OpenBi::Idle,
            parked_accept_uni: Parked::default(),
            parked_accept_bi: Parked::default(),
            parked_open_uni: Parked::default(),
            parked_open_bi: Parked::default(),
            parked_recv_datagram: Parked::default(),
            parked_closed: Parked::default(),
        }
    }

    /// Returns the [`ConnectRequest`] if this session was established over HTTP/3,
    /// or `None` for a raw QUIC session.
    pub fn request(&self) -> Option<&ConnectRequest> {
        self.request.as_ref()
    }

    /// Returns the [`ConnectResponse`] if this session was established over HTTP/3,
    /// or `None` for a raw QUIC session.
    pub fn response(&self) -> Option<&ConnectResponse> {
        self.response.as_ref()
    }

    /// Returns the application protocol negotiated for this session.
    ///
    /// For an HTTP/3 session this is the subprotocol the server selected via
    /// `WT-Available-Protocols`; for a raw QUIC session it is the negotiated ALPN.
    /// `None` if neither was negotiated, the ALPN is not valid UTF-8, or the raw
    /// connection is still handshaking.
    pub fn protocol(&self) -> Option<&str> {
        if let Some(response) = &self.response {
            return response.protocol.as_deref();
        }

        if let Some(alpn) = self.alpn.get() {
            return Some(alpn);
        }

        // Latch only a successful read, so a call made while the connection is still
        // handshaking cannot pin `None` for the life of the session.
        let alpn = String::from_utf8(self.conn.alpn()?).ok()?;
        Some(self.alpn.get_or_init(|| alpn))
    }

    /// Returns the most recent connection statistics snapshot.
    pub fn stats(&self) -> ez::ConnectionStats {
        self.conn.stats()
    }
}

impl web_transport_trait::Stats for ez::ConnectionStats {
    fn bytes_sent(&self) -> Option<u64> {
        Some(self.bytes_sent)
    }

    fn bytes_received(&self) -> Option<u64> {
        Some(self.bytes_received)
    }

    fn bytes_lost(&self) -> Option<u64> {
        Some(self.bytes_lost)
    }

    fn packets_sent(&self) -> Option<u64> {
        Some(self.packets_sent)
    }

    fn packets_received(&self) -> Option<u64> {
        Some(self.packets_received)
    }

    fn packets_lost(&self) -> Option<u64> {
        Some(self.packets_lost)
    }

    fn rtt(&self) -> Option<std::time::Duration> {
        self.rtt
    }

    /// Returns [`ez::ConnectionStats::send_rate`], with its controller-specific limits.
    fn estimated_send_rate(&self) -> Option<u64> {
        self.send_rate
    }
}

impl web_transport_trait::Session for Connection {
    type SendStream = SendStream;
    type RecvStream = RecvStream;
    type Error = SessionError;

    async fn accept_uni(&self) -> Result<RecvStream, SessionError> {
        self.accept_uni().await
    }

    async fn accept_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        self.accept_bi().await
    }

    async fn open_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        self.open_bi().await
    }

    async fn open_uni(&self) -> Result<SendStream, SessionError> {
        self.open_uni().await
    }

    fn send_datagram(&self, payload: bytes::Bytes) -> Result<(), Self::Error> {
        self.send_datagram(payload)
    }

    async fn recv_datagram(&self) -> Result<bytes::Bytes, SessionError> {
        self.read_datagram().await
    }

    fn max_datagram_size(&self) -> usize {
        self.max_datagram_size()
    }

    fn protocol(&self) -> Option<&str> {
        Self::protocol(self)
    }

    fn close(&self, code: u32, reason: &str) {
        self.close(code, reason)
    }

    async fn closed(&self) -> SessionError {
        self.closed().await
    }

    fn stats(&self) -> impl web_transport_trait::Stats {
        self.conn.stats()
    }
}

// Poll the shared accept state, then wake the *other* accepters once the lock is
// released.
//
// `SessionAccept` does not wake them itself: a waker is free to resume its task
// inline, and the first thing a resumed accepter does is take this same lock. An
// arrival or a failure is exactly what the others are parked waiting to retry
// after, so `Ready` is the signal.
fn poll_accept_uni_shared(
    accept: &Mutex<SessionAccept>,
    waiter: &Waiter,
) -> Poll<Result<RecvStream, SessionError>> {
    let (result, waiters, hold) = {
        let mut accept = accept.lock().unwrap();
        let waiters = accept.uni_waiters.clone();

        // The poll below drives the shared accept futures with this list's waker, and one
        // of them may wake it inline. `Fan` holds those back while this guard is alive.
        let hold = waiters.hold();
        let result = accept.poll_accept_uni(waiter);

        (result, waiters, hold)
    };

    // Dropped after the accept lock, never before: that is where a held-back wake is
    // delivered, and delivering it under the lock is the hazard the hold exists for.
    drop(hold);

    if result.is_ready() {
        waiters.wake();
    }

    result
}

fn poll_accept_bi_shared(
    accept: &Mutex<SessionAccept>,
    waiter: &Waiter,
) -> Poll<Result<(SendStream, RecvStream), SessionError>> {
    let (result, waiters, hold) = {
        let mut accept = accept.lock().unwrap();
        let waiters = accept.bi_waiters.clone();

        // The poll below drives the shared accept futures with this list's waker, and one
        // of them may wake it inline. `Fan` holds those back while this guard is alive.
        let hold = waiters.hold();
        let result = accept.poll_accept_bi(waiter);

        (result, waiters, hold)
    };

    // Dropped after the accept lock, never before: that is where a held-back wake is
    // delivered, and delivering it under the lock is the hazard the hold exists for.
    drop(hold);

    if result.is_ready() {
        waiters.wake();
    }

    result
}

// Type aliases just so clippy doesn't complain about the complexity.
type AcceptUni = dyn Stream<Item = Result<ez::RecvStream, ez::ConnectionError>> + Send;
type AcceptBi =
    dyn Stream<Item = Result<(ez::SendStream, ez::RecvStream), ez::ConnectionError>> + Send;
type PendingUni = dyn Future<Output = Result<Option<ez::RecvStream>, SessionError>> + Send;
type PendingBi =
    dyn Future<Output = Result<Option<(ez::SendStream, ez::RecvStream)>, SessionError>> + Send;

// Logic just for accepting streams, which is annoying because of the stream header.
pub struct SessionAccept {
    session_id: VarInt,

    accept_uni: Pin<Box<AcceptUni>>,
    accept_bi: Pin<Box<AcceptBi>>,

    // Keep track of work being done to read/write the WebTransport stream header.
    pending_uni: FuturesUnordered<Pin<Box<PendingUni>>>,
    pending_bi: FuturesUnordered<Pin<Box<PendingBi>>>,

    // Waiters from concurrent callers of accept_bi / accept_uni.
    // Every clone of the session polls this one struct, so an arrival has to be fanned
    // out: each caller registers here and all of them are woken when a stream lands —
    // by the caller that saw it, once it has released the lock on this struct.
    bi_waiters: Fan,
    uni_waiters: Fan,

    // `Waker::from(waiters.clone())`, cached so `ez` is polled with the same waker every
    // time. That waker outlives every caller, so an accepter that drops its future
    // cannot take the wakeup path with it, and `ez` holds one registration rather than
    // one per caller.
    bi_waker: Waker,
    uni_waker: Waker,
}

impl SessionAccept {
    pub(super) fn new(conn: ez::Connection, session_id: VarInt) -> Self {
        // Create a stream that just outputs new streams, so it's easy to call from poll.
        let accept_uni = Box::pin(futures::stream::unfold(conn.clone(), |conn| async {
            Some((conn.accept_uni().await, conn))
        }));

        let accept_bi = Box::pin(futures::stream::unfold(conn, |conn| async {
            Some((conn.accept_bi().await, conn))
        }));

        let bi_waiters = Fan::new();
        let uni_waiters = Fan::new();
        let bi_waker = bi_waiters.waker();
        let uni_waker = uni_waiters.waker();

        Self {
            session_id,

            accept_uni,
            accept_bi,

            pending_uni: FuturesUnordered::new(),
            pending_bi: FuturesUnordered::new(),

            bi_waiters,
            uni_waiters,
            bi_waker,
            uni_waker,
        }
    }

    /// Poll for the next unidirectional WebTransport stream.
    ///
    /// `waiter` is parked until a stream arrives, the accept fails, or the caller drops
    /// it. The registration is weak and owned by the caller: keep the [`Waiter`] alive
    /// until it is woken, or it will be reclaimed and nothing will wake you. Drive this
    /// with [`kio::wait`], which holds the waiter inside the future it builds.
    ///
    /// A `Ready` here means every *other* parked accepter should be woken so it can
    /// retry. This does not do that itself — see `poll_accept_uni_shared`, which wakes
    /// them once the lock on this struct is released.
    //
    // Poll-based because we accept and decode streams in parallel. In async land this
    // would be a `tokio::JoinSet`, but that needs a runtime; `FuturesUnordered` is
    // runtime-agnostic.
    pub fn poll_accept_uni(&mut self, waiter: &Waiter) -> Poll<Result<RecvStream, SessionError>> {
        // Register before polling, not on the way out: the shared waker can fire from
        // the `ez` driver at any point below, and a wake that lands before the caller
        // is on the list would be lost.
        self.uni_waiters.register(waiter);

        let waker = self.uni_waker.clone();
        let cx = &mut Context::from_waker(&waker);

        loop {
            // Accept any new streams.
            if let Poll::Ready(Some(res)) = self.accept_uni.poll_next_unpin(cx) {
                // Start decoding the header and add the future to the list of pending streams.
                let recv = match res {
                    Ok(recv) => recv,
                    Err(e) => {
                        return Poll::Ready(Err(e.into()));
                    }
                };
                let pending = Self::decode_uni(recv, self.session_id);
                self.pending_uni.push(Box::pin(pending));

                continue;
            }

            // Poll the list of pending streams.
            let res = match self.pending_uni.poll_next_unpin(cx) {
                Poll::Ready(Some(Ok(res))) => res,
                Poll::Ready(Some(Err(err))) => {
                    // Ignore the error, the stream was probably reset early.
                    tracing::warn!(?err, "failed to decode unidirectional stream");
                    continue;
                }
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            };

            if let Some(recv) = res {
                let recv = RecvStream::new(recv);
                return Poll::Ready(Ok(recv));
            }

            // Keep looping if it's a stream we want to ignore.
        }
    }

    // Reads the stream header, returning Some if it's a WebTransport stream. The peer's QPACK
    // streams are discarded until they end, so they stay pending for the session's life.
    async fn decode_uni(
        mut recv: ez::RecvStream,
        expected_session: VarInt,
    ) -> Result<Option<ez::RecvStream>, SessionError> {
        // Read the VarInt at the start of the stream.
        let typ = VarInt::read(&mut recv)
            .await
            .map_err(|_| SessionError::Unknown)?;
        let typ = StreamUni(typ);

        match typ {
            StreamUni::WEBTRANSPORT => {}
            StreamUni::QPACK_ENCODER | StreamUni::QPACK_DECODER => {
                discard(recv).await;
                return Ok(None);
            }
            _ => {
                tracing::debug!("ignoring unknown unidirectional stream: {typ:?}");
                return Ok(None);
            }
        }

        // Read the session ID and validate it.
        let session_id = VarInt::read(&mut recv)
            .await
            .map_err(|_| SessionError::Unknown)?;
        if session_id != expected_session {
            return Err(SessionError::Unknown);
        }

        Ok(Some(recv))
    }

    /// Poll for the next bidirectional WebTransport stream.
    ///
    /// The same contract as [`poll_accept_uni`](Self::poll_accept_uni): the `waiter`
    /// registration is weak and owned by the caller, and a `Ready` is what the other
    /// parked accepters need to be woken for.
    pub fn poll_accept_bi(
        &mut self,
        waiter: &Waiter,
    ) -> Poll<Result<(SendStream, RecvStream), SessionError>> {
        // Register before polling; see `poll_accept_uni`.
        self.bi_waiters.register(waiter);

        let waker = self.bi_waker.clone();
        let cx = &mut Context::from_waker(&waker);

        loop {
            // Accept any new streams.
            if let Poll::Ready(Some(res)) = self.accept_bi.poll_next_unpin(cx) {
                // Start decoding the header and add the future to the list of pending streams.
                let (send, recv) = match res {
                    Ok(pair) => pair,
                    Err(e) => {
                        return Poll::Ready(Err(e.into()));
                    }
                };
                let pending = Self::decode_bi(send, recv, self.session_id);
                self.pending_bi.push(Box::pin(pending));

                continue;
            }

            // Poll the list of pending streams.
            let res = match self.pending_bi.poll_next_unpin(cx) {
                Poll::Ready(Some(Ok(res))) => res,
                Poll::Ready(Some(Err(err))) => {
                    // Ignore the error, the stream was probably reset early.
                    tracing::warn!(?err, "failed to decode bidirectional stream");
                    continue;
                }
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            };

            if let Some((send, recv)) = res {
                // Wrap the streams in our own types for correct error codes.
                let send = SendStream::new(send);
                let recv = RecvStream::new(recv);
                return Poll::Ready(Ok((send, recv)));
            }

            // Keep looping if it's a stream we want to ignore.
        }
    }

    // Reads the stream header, returning Some if it's a WebTransport stream.
    async fn decode_bi(
        send: ez::SendStream,
        mut recv: ez::RecvStream,
        expected_session: VarInt,
    ) -> Result<Option<(ez::SendStream, ez::RecvStream)>, SessionError> {
        let typ = VarInt::read(&mut recv)
            .await
            .map_err(|_| SessionError::Unknown)?;
        if Frame(typ) != Frame::WEBTRANSPORT {
            tracing::debug!("ignoring unknown bidirectional stream: {typ:?}");
            return Ok(None);
        }

        // Read the session ID and validate it.
        let session_id = VarInt::read(&mut recv)
            .await
            .map_err(|_| SessionError::Unknown)?;
        if session_id != expected_session {
            return Err(SessionError::Unknown);
        }

        Ok(Some((send, recv)))
    }
}

// Read a critical HTTP/3 stream to its end, discarding it. We advertise no QPACK dynamic table
// and act on no control frame after SETTINGS, but dropping the stream would send STOP_SENDING,
// which the peer must treat as a connection error, and leaving it unread would hold a whole
// receive window of the peer's data for the life of the session.
async fn discard(mut recv: ez::RecvStream) {
    // The driver keeps queueing up to this much ahead of us, so it must stay finite.
    while let Ok(Some(_)) = recv.read_chunk(32 * 1024).await {}
}

impl web_transport_trait::poll::Session for Connection {
    type SendStream = SendStream;
    type RecvStream = RecvStream;
    type Error = SessionError;

    fn poll_accept_uni(&mut self, cx: &mut Context<'_>) -> Poll<Result<RecvStream, SessionError>> {
        match self.accept.clone() {
            // `SessionAccept` decodes stream headers, so it keeps its own state and
            // waiter list; forward to it, holding on to our registration.
            Some(accept) => self
                .parked_accept_uni
                .poll(cx, |waiter| poll_accept_uni_shared(&accept, waiter)),
            None => self.parked_accept_uni.poll(cx, |waiter| {
                let recv = ready!(self.conn.poll_accept_uni(waiter))?;
                Poll::Ready(Ok(RecvStream::new(recv)))
            }),
        }
    }

    fn poll_accept_bi(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(SendStream, RecvStream), SessionError>> {
        match self.accept.clone() {
            Some(accept) => self
                .parked_accept_bi
                .poll(cx, |waiter| poll_accept_bi_shared(&accept, waiter)),
            None => self.parked_accept_bi.poll(cx, |waiter| {
                let (send, recv) = ready!(self.conn.poll_accept_bi(waiter))?;
                Poll::Ready(Ok((SendStream::new(send), RecvStream::new(recv))))
            }),
        }
    }

    fn poll_open_uni(&mut self, cx: &mut Context<'_>) -> Poll<Result<SendStream, SessionError>> {
        // One waiter for the whole operation: it can be registered with the connection
        // now and the stream later, and both registrations die together.
        self.parked_open_uni.poll(cx, |waiter| loop {
            match &mut self.open_uni {
                OpenUni::Idle => {
                    let send = ready!(self.conn.poll_open_uni(waiter))?;
                    self.open_uni = OpenUni::Header { send, offset: 0 };
                }
                OpenUni::Header { send, offset } => {
                    while *offset < self.header_uni.len() {
                        let size = ready!(send.poll_write(waiter, &self.header_uni[*offset..]))
                            .map_err(SessionError::Header)?;
                        *offset += size;
                    }

                    // Header written: hand the stream over and go idle.
                    let OpenUni::Header { send, .. } =
                        std::mem::replace(&mut self.open_uni, OpenUni::Idle)
                    else {
                        unreachable!("checked above");
                    };

                    return Poll::Ready(Ok(SendStream::new(send)));
                }
            }
        })
    }

    fn poll_open_bi(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(SendStream, RecvStream), SessionError>> {
        self.parked_open_bi.poll(cx, |waiter| loop {
            match &mut self.open_bi {
                OpenBi::Idle => {
                    let (send, recv) = ready!(self.conn.poll_open_bi(waiter))?;
                    self.open_bi = OpenBi::Header(Box::new(OpenBiHeader {
                        send,
                        recv,
                        offset: 0,
                    }));
                }
                OpenBi::Header(header) => {
                    while header.offset < self.header_bi.len() {
                        let size = ready!(header
                            .send
                            .poll_write(waiter, &self.header_bi[header.offset..]))
                        .map_err(SessionError::Header)?;
                        header.offset += size;
                    }

                    let OpenBi::Header(header) = std::mem::replace(&mut self.open_bi, OpenBi::Idle)
                    else {
                        unreachable!("checked above");
                    };
                    let OpenBiHeader { send, recv, .. } = *header;

                    return Poll::Ready(Ok((SendStream::new(send), RecvStream::new(recv))));
                }
            }
        })
    }

    fn poll_send_datagram(
        &mut self,
        _cx: &mut Context<'_>,
        payload: &[u8],
    ) -> Poll<Result<(), SessionError>> {
        // `ez` queues outbound datagrams into a bounded channel and drops on full,
        // which is the unreliable contract — there is no capacity to wait for, so
        // this never parks.
        let mut buf = BytesMut::with_capacity(self.header_datagram.len() + payload.len());
        buf.extend_from_slice(&self.header_datagram);
        buf.extend_from_slice(payload);

        Poll::Ready(self.conn.send_datagram(buf.into()).map_err(Into::into))
    }

    fn poll_recv_datagram(&mut self, cx: &mut Context<'_>) -> Poll<Result<Bytes, SessionError>> {
        let datagram = ready!(self
            .parked_recv_datagram
            .poll(cx, |waiter| self.conn.poll_read_datagram(waiter)))?;

        Poll::Ready(self.strip_datagram_header(datagram))
    }

    fn max_datagram_size(&self) -> usize {
        Self::max_datagram_size(self)
    }

    fn protocol(&self) -> Option<&str> {
        Self::protocol(self)
    }

    fn close(&mut self, code: u32, reason: &str) {
        Self::close(self, code, reason);
    }

    fn poll_closed(&mut self, cx: &mut Context<'_>) -> Poll<SessionError> {
        self.parked_closed
            .poll(cx, |waiter| self.conn.poll_closed(waiter))
            .map(Into::into)
    }

    #[allow(refining_impl_trait)]
    fn stats(&self) -> ez::ConnectionStats {
        Self::stats(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context as _, Result};
    use std::{net::Ipv4Addr, time::Duration};
    use tokio::time::timeout;

    const TIMEOUT: Duration = Duration::from_secs(10);

    async fn pair() -> Result<(ez::Connection, ez::Connection)> {
        pair_with(ez::Settings::default()).await
    }

    /// [`pair`], with the client using `settings`.
    async fn pair_with(mut settings: ez::Settings) -> Result<(ez::Connection, ez::Connection)> {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let chain = vec![rustls_pki_types::CertificateDer::from(cert.der().to_vec())];
        let key = rustls_pki_types::PrivateKeyDer::Pkcs8(
            rustls_pki_types::PrivatePkcs8KeyDer::from(signing_key.serialize_der()),
        );
        let mut server = ez::ServerBuilder::default()
            .with_bind((Ipv4Addr::LOCALHOST, 0))?
            .with_single_cert(chain, key)?;
        let port = server.local_addrs()[0].port();
        settings.verify_peer = false;
        let client = ez::ClientBuilder::new()
            .with_bind((Ipv4Addr::LOCALHOST, 0))?
            .with_settings(settings);
        timeout(TIMEOUT, async {
            tokio::try_join!(
                async {
                    anyhow::Ok(
                        client
                            .connect("127.0.0.1", port)
                            .await?
                            .established()
                            .await?,
                    )
                },
                async {
                    anyhow::Ok(
                        server
                            .accept()
                            .await
                            .context("no incoming connection")?
                            .accept()
                            .await?,
                    )
                },
            )
        })
        .await?
    }

    // The peer deliberately retains CONNECT without a capsule reader or a frontend
    // wrapper. Only dropping the client's final frontend can initiate teardown.
    struct HttpPair {
        session: Connection,
        native: ez::Connection,
        peer: ez::Connection,
        _settings: h3::Settings,
        _connect: h3::Connected,
    }

    async fn http_pair() -> Result<HttpPair> {
        http_pair_with(ez::Settings::default()).await
    }

    async fn http_pair_with(settings: ez::Settings) -> Result<HttpPair> {
        let (client, peer) = pair_with(settings).await?;
        let url = url::Url::parse("https://localhost/")?;
        let (session, (settings, connect)) = timeout(TIMEOUT, async {
            tokio::try_join!(Connection::connect(client.clone(), url), async {
                let settings = h3::Settings::connect(&peer).await?;
                let connect = h3::Connecting::accept(&peer).await?.ok().await?;
                Ok((settings, connect))
            },)
        })
        .await??;
        Ok(HttpPair {
            session,
            native: client,
            peer,
            _settings: settings,
            _connect: connect,
        })
    }

    // Quiche grows a stream's window as it is read, but never past this.
    const WINDOW: u64 = 4096;

    fn small_window() -> ez::Settings {
        let mut settings = ez::Settings::default();
        settings.initial_max_stream_data_uni = WINDOW;
        settings.max_stream_window = WINDOW;
        settings
    }

    /// Write several windows, which only completes if the session keeps reading. More than
    /// the send buffer, so buffered bytes cannot pass for delivered ones.
    async fn flood(stream: &mut ez::SendStream, name: &str) -> Result<()> {
        let mut written = 0;
        while written < 256 * WINDOW as usize {
            written += timeout(TIMEOUT, stream.write(&[0; 1024]))
                .await
                .with_context(|| format!("{name} stream held unread after {written} bytes"))??;
        }
        Ok(())
    }

    /// The session reads the peer's control stream for its whole life, even while the
    /// application accepts nothing.
    #[tokio::test]
    async fn drains_peer_control_stream() -> Result<()> {
        let mut pair = http_pair_with(small_window()).await?;
        flood(&mut pair._settings.send, "control").await?;
        assert!(!pair.native.is_closed());
        Ok(())
    }

    /// An application that accepts streams also drains the QPACK streams it never sees.
    #[tokio::test]
    async fn drains_peer_qpack_streams() -> Result<()> {
        let pair = http_pair_with(small_window()).await?;
        let mut streams = Vec::new();
        for typ in [0x02, 0x03] {
            let mut stream = pair.peer.open_uni().await?;
            stream.write_all(&[typ]).await?;
            streams.push(stream);
        }
        let writes = async {
            for stream in &mut streams {
                flood(stream, "QPACK").await?;
            }
            anyhow::Ok(())
        };
        tokio::select! {
            biased;
            res = writes => res?,
            res = pair.session.accept_uni() => anyhow::bail!("accepted a QPACK stream: {:?}", res.map(drop)),
        }
        assert!(!pair.native.is_closed());
        Ok(())
    }

    #[tokio::test]
    async fn clean_connect_fin_is_a_default_close() -> Result<()> {
        let mut pair = http_pair().await?;
        pair._connect.send.finish()?;
        let closed = timeout(TIMEOUT, pair.session.closed()).await?;
        assert!(matches!(closed, SessionError::Local(0, reason) if reason.is_empty()));
        Ok(())
    }

    #[tokio::test]
    async fn data_framed_close_capsule_preserves_application_details() -> Result<()> {
        let mut pair = http_pair().await?;
        let mut capsule = BytesMut::new();
        web_transport_proto::Capsule::CloseWebTransportSession {
            code: 7,
            reason: "done".into(),
        }
        .encode(&mut capsule);
        let mut frame = BytesMut::new();
        web_transport_proto::Frame::DATA.encode(&mut frame);
        VarInt::try_from(capsule.len())?.encode(&mut frame);
        frame.extend_from_slice(&capsule);
        pair._connect.send.write_all(&frame).await?;
        pair._connect.send.finish()?;
        let closed = timeout(TIMEOUT, pair.session.closed()).await?;
        assert!(matches!(closed, SessionError::Local(7, reason) if reason == "done"));
        Ok(())
    }

    #[tokio::test]
    async fn truncated_capsule_is_a_protocol_error() -> Result<()> {
        let mut pair = http_pair().await?;
        // A DATA frame carrying the first byte of a two-byte capsule type, with no second byte.
        let mut frame = BytesMut::new();
        web_transport_proto::Frame::DATA.encode(&mut frame);
        VarInt::from_u32(1).encode(&mut frame);
        frame.extend_from_slice(&[0x68]);
        pair._connect.send.write_all(&frame).await?;
        pair._connect.send.finish()?;
        let closed = timeout(TIMEOUT, pair.session.closed()).await?;
        assert!(matches!(
            closed,
            SessionError::Connection(ez::ConnectionError::Local(0x10e, _))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn final_http_frontend_drop_closes_with_connect_held_open() -> Result<()> {
        let HttpPair {
            session,
            native,
            peer,
            _settings,
            _connect,
        } = http_pair().await?;
        let guard = Arc::downgrade(&session.drop);
        let reader = session.drop.reader.clone().expect("HTTP/3 reader");
        let streams = session.open_bi().await?;
        drop(session);
        assert!(
            native.is_closed(),
            "capsule task retained the frontend drop guard"
        );
        assert!(guard.upgrade().is_none());
        timeout(TIMEOUT, async {
            while !reader.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .context("capsule reader did not terminate")?;
        assert!(matches!(
            timeout(TIMEOUT, peer.closed()).await?,
            ez::ConnectionError::Remote(DROP_CODE, _)
        ));
        drop(streams);
        Ok(())
    }

    #[tokio::test]
    async fn http_clone_keeps_session_usable() -> Result<()> {
        let HttpPair {
            session,
            native,
            peer,
            _settings,
            _connect,
        } = http_pair().await?;
        let survivor = session.clone();
        drop(session);
        assert!(!native.is_closed());
        survivor.send_datagram(Bytes::from_static(b"still open"))?;
        assert!(timeout(TIMEOUT, peer.read_datagram())
            .await??
            .ends_with(b"still open"));
        drop(survivor);
        assert!(native.is_closed());
        Ok(())
    }

    #[tokio::test]
    async fn cached_open_operations_do_not_keep_frontend_alive() -> Result<()> {
        let HttpPair {
            mut session,
            native,
            peer: _peer,
            _settings,
            _connect,
        } = http_pair().await?;
        let (send, recv) = native.open_bi().await?;
        session.open_bi = OpenBi::Header(Box::new(OpenBiHeader {
            send,
            recv,
            offset: 0,
        }));
        session.open_uni = OpenUni::Header {
            send: native.open_uni().await?,
            offset: 0,
        };
        drop(session);
        assert!(native.is_closed());
        Ok(())
    }

    #[tokio::test]
    async fn raw_frontend_clones_own_lifetime_independently_of_native_handles() -> Result<()> {
        let (native, peer) = pair().await?;
        let session = Connection::raw(native.clone());
        let survivor = session.clone();
        drop(session);
        assert!(!native.is_closed());
        let mut send = survivor.open_uni().await?;
        send.write_all(b"still open").await?;
        let mut recv = timeout(TIMEOUT, peer.accept_uni()).await??;
        let mut buf = [0; 10];
        assert_eq!(timeout(TIMEOUT, recv.read(&mut buf)).await??, Some(10));
        assert_eq!(&buf, b"still open");
        drop(survivor);
        assert!(
            native.is_closed(),
            "streams and native handles must not own the frontend"
        );
        assert!(matches!(
            timeout(TIMEOUT, peer.closed()).await?,
            ez::ConnectionError::Remote(DROP_CODE, _)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn explicit_http_close_reason_survives_final_drop() -> Result<()> {
        let HttpPair {
            session,
            native,
            peer,
            _settings,
            _connect,
        } = http_pair().await?;
        session.close(42, "explicit close");
        drop(session);
        let code = web_transport_proto::error_to_http3(42);
        assert!(
            matches!(timeout(TIMEOUT, native.closed()).await?, ez::ConnectionError::Local(c, reason) if c == code && reason == "explicit close")
        );
        assert!(
            matches!(timeout(TIMEOUT, peer.closed()).await?, ez::ConnectionError::Remote(c, reason) if c == code && reason == "explicit close")
        );
        Ok(())
    }

    #[tokio::test]
    async fn explicit_raw_close_reason_survives_final_drop() -> Result<()> {
        let (native, peer) = pair().await?;
        let session = Connection::raw(native.clone());
        session.close(42, "explicit raw close");
        drop(session);
        assert!(
            matches!(timeout(TIMEOUT, native.closed()).await?, ez::ConnectionError::Local(42, reason) if reason == "explicit raw close")
        );
        assert!(
            matches!(timeout(TIMEOUT, peer.closed()).await?, ez::ConnectionError::Remote(42, reason) if reason == "explicit raw close")
        );
        Ok(())
    }
}
