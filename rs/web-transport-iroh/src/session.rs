use std::{
    fmt,
    future::Future,
    io::Cursor,
    ops::Deref,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

use bytes::{Bytes, BytesMut};
use iroh::endpoint::{self, Connection, PathStats};
use kio::{Fan, Waiter};
use n0_future::{
    FuturesUnordered,
    stream::{Stream, StreamExt},
};
use tokio::{sync::watch, task::AbortHandle};
use web_transport_proto::{ConnectRequest, ConnectResponse, Frame, StreamUni, VarInt};

use crate::{
    ClientError, Connected, RecvStream, SendStream, SessionError, Settings, WebTransportError,
};

/// An established WebTransport session, acting like a full QUIC connection. See [`iroh::endpoint::Connection`].
///
/// It is important to remember that WebTransport is layered on top of QUIC:
///   1. Each stream starts with a few bytes identifying the stream type and session ID.
///   2. Errors codes are encoded with the session ID, so they aren't full QUIC error codes.
///   3. Stream IDs may have gaps in them, used by HTTP/3 transparent to the application.
///
/// Deref is used to expose non-overloaded methods on [`iroh::endpoint::Connection`].
/// These should be safe to use with WebTransport, but file a PR if you find one that isn't.
///
/// Clones share ownership of the session. Dropping the last one closes the connection
/// immediately with code 0, even if streams or [`Connection`] handles remain, for
/// [`Session::raw`] too. Call [`close`](Self::close) first to choose the code and reason.
#[derive(Clone)]
pub struct Session {
    conn: Connection,
    // Declared before `h3`, so the close precedes the end of our control stream.
    _owner: Arc<SessionOwner>,
    h3: Option<H3SessionState>,
}

/// Closes the connection with the last [`Session`]. Background tasks and streams never hold it.
struct SessionOwner {
    conn: Connection,
    // The task reading the peer's CONNECT and control streams, unless the session is raw.
    reader: Option<AbortHandle>,
}

impl Drop for SessionOwner {
    fn drop(&mut self) {
        // A close would replace the reason streams report for a connection that already ended.
        if self.conn.close_reason().is_none() {
            let code = crate::error::encode_stream_code(0, self.reader.is_none());
            self.conn.close(code, b"");
        }
        if let Some(reader) = &self.reader {
            reader.abort();
        }
    }
}

impl Session {
    /// Create a new session from a raw QUIC connection.
    ///
    /// This is used to pretend like a QUIC connection is a WebTransport session,
    /// making it easier to support WebTransport and raw QUIC simultaneously.
    ///
    /// There is no HTTP/3 exchange, so [`Self::request`] and [`Self::response`] both
    /// return `None`. [`Self::protocol`] reports the ALPN negotiated by the QUIC
    /// handshake instead.
    pub fn raw(conn: Connection) -> Self {
        let owner = SessionOwner {
            conn: conn.clone(),
            reader: None,
        };
        Self {
            conn,
            _owner: Arc::new(owner),
            h3: None,
        }
    }

    /// Connect using an established QUIC connection if you want to create the connection yourself.
    /// This will only work with a brand new QUIC connection using the HTTP/3 ALPN.
    pub async fn connect_h3(
        conn: Connection,
        request: impl Into<ConnectRequest>,
    ) -> Result<Session, ClientError> {
        let request = request.into();

        // Perform the H3 handshake by sending/receiving SETTINGS frames.
        let settings = Settings::connect(&conn).await?;

        // Send the HTTP/3 CONNECT request.
        let connect = Connected::open(&conn, request).await?;

        // Return the resulting session with a reference to the control/connect streams.
        // If either stream is closed, then the session will be closed, so we need to keep them around.
        let session = Session::new_h3(conn, settings, connect);

        Ok(session)
    }

    /// Creates a session from pre-established HTTP/3 handshake components.
    pub fn new_h3(conn: Connection, settings: Settings, mut connect: Connected) -> Self {
        // The sender lives in the task below, so `closed` can wait for it to finish.
        let (peer_close, peer_close_rx) = watch::channel(None);
        let h3 = H3SessionState::connect(conn.clone(), settings.send, &connect, peer_close_rx);

        // Run a background task to check if the connect stream is closed. It holds the
        // connection but never the session, whose last drop ends it.
        let task_conn = conn.clone();
        let read_connect = async move {
            let closed = connect.run_closed().await;
            let close_reason = task_conn.close_reason();
            // A peer may close the connection right after its capsule, so record the
            // capsule even then; only an earlier local close wins over it.
            if let Ok(Some((code, reason))) = &closed
                && !matches!(close_reason, Some(endpoint::ConnectionError::LocallyClosed))
            {
                let err = WebTransportError::Closed {
                    code: *code,
                    reason: reason.clone(),
                };
                peer_close.send_replace(Some(err.into()));
            }
            // A connection that is already closed has its own reason.
            if close_reason.is_some() {
                return;
            }
            let (code, reason) = match closed {
                Ok(Some(close)) => close,
                Ok(None) => {
                    peer_close.send_replace(Some(
                        WebTransportError::Closed {
                            code: 0,
                            reason: String::new(),
                        }
                        .into(),
                    ));
                    (0, String::new())
                }
                Err(err) => {
                    tracing::warn!(?err, "failed to read capsule");
                    peer_close.send_replace(Some(
                        WebTransportError::CapsuleError(err.to_string()).into(),
                    ));
                    task_conn.close(0x10eu32.into(), b"invalid CONNECT capsule stream");
                    return;
                }
            };
            // TODO We shouldn't be closing the QUIC connection with the same error.
            let code = crate::error::encode_stream_code(code, false);
            task_conn.close(code, reason.as_bytes());
        };
        // Every end of `read_connect` leaves the connection closed, which ends the discard too.
        let reader = tokio::spawn(async move {
            tokio::join!(read_connect, discard(settings.recv));
        });

        let owner = SessionOwner {
            conn: conn.clone(),
            reader: Some(reader.abort_handle()),
        };
        Self {
            conn,
            _owner: Arc::new(owner),
            h3: Some(h3),
        }
    }

    /// Returns the underlying QUIC connection.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Returns the [`ConnectRequest`] if this session was established over HTTP/3.
    pub fn request(&self) -> Option<&ConnectRequest> {
        self.h3.as_ref().map(|s| &s.request)
    }

    /// Returns the [`ConnectResponse`] if this session was established over HTTP/3.
    pub fn response(&self) -> Option<&ConnectResponse> {
        self.h3.as_ref().map(|s| &s.response)
    }

    /// Returns the application protocol negotiated for this session.
    ///
    /// For an HTTP/3 session this is the subprotocol the server selected via
    /// `WT-Protocol`; for a raw QUIC session it is the negotiated ALPN.
    /// Returns `None` if neither was negotiated or the ALPN is not valid UTF-8.
    pub fn protocol(&self) -> Option<&str> {
        match self.h3.as_ref() {
            None => std::str::from_utf8(self.conn.alpn()).ok(),
            Some(h3) => h3.response.protocol.as_deref(),
        }
    }

    /// Accept a new unidirectional stream. See [`iroh::endpoint::Connection::accept_uni`].
    pub async fn accept_uni(&self) -> Result<RecvStream, SessionError> {
        if let Some(h3) = &self.h3 {
            // `kio::wait` owns the waiter, so dropping this future — a `timeout` that
            // expires, say — also drops its registration in `H3SessionAccept`.
            kio::wait(|waiter| poll_accept_uni_shared(&h3.accept, waiter)).await
        } else {
            self.conn
                .accept_uni()
                .await
                .map(|recv| RecvStream::new(recv, true))
                .map_err(Into::into)
        }
    }

    /// Accept a new bidirectional stream. See [`iroh::endpoint::Connection::accept_bi`].
    pub async fn accept_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        if let Some(h3) = &self.h3 {
            kio::wait(|waiter| poll_accept_bi_shared(&h3.accept, waiter)).await
        } else {
            self.conn
                .accept_bi()
                .await
                .map(|(send, recv)| (SendStream::new(send, true), RecvStream::new(recv, true)))
                .map_err(Into::into)
        }
    }

    /// Open a new unidirectional stream. See [`iroh::endpoint::Connection::open_uni`].
    pub async fn open_uni(&self) -> Result<SendStream, SessionError> {
        let mut send = self.conn.open_uni().await?;

        if let Some(h3) = self.h3.as_ref() {
            write_full_with_max_prio(&mut send, &h3.header_uni).await?;
        }

        Ok(SendStream::new(send, self.h3.is_none()))
    }

    /// Open a new bidirectional stream. See [`iroh::endpoint::Connection::open_bi`].
    pub async fn open_bi(&self) -> Result<(SendStream, RecvStream), SessionError> {
        let (mut send, recv) = self.conn.open_bi().await?;

        if let Some(h3) = self.h3.as_ref() {
            write_full_with_max_prio(&mut send, &h3.header_bi).await?;
        }

        let raw = self.h3.is_none();
        Ok((SendStream::new(send, raw), RecvStream::new(recv, raw)))
    }

    /// Asynchronously receives an application datagram from the remote peer.
    ///
    /// This method is used to receive an application datagram sent by the remote
    /// peer over the connection.
    /// It waits for a datagram to become available and returns the received bytes.
    pub async fn read_datagram(&self) -> Result<Bytes, SessionError> {
        let mut datagram = self
            .conn
            .read_datagram()
            .await
            .map_err(SessionError::from)?;

        let datagram = if let Some(h3) = self.h3.as_ref() {
            let mut cursor = Cursor::new(&datagram);

            // We have to check and strip the session ID from the datagram.
            let actual_id =
                VarInt::decode(&mut cursor).map_err(|_| WebTransportError::UnknownSession)?;
            if actual_id != h3.session_id {
                return Err(WebTransportError::UnknownSession.into());
            }

            // Return the datagram without the session ID.

            datagram.split_off(cursor.position() as usize)
        } else {
            datagram
        };

        Ok(datagram)
    }

    /// Sends an application datagram to the remote peer.
    ///
    /// Datagrams are unreliable and may be dropped or delivered out of order.
    /// The data must be smaller than [`max_datagram_size`](Self::max_datagram_size).
    pub fn send_datagram(&self, data: Bytes) -> Result<(), SessionError> {
        let datagram = if let Some(h3) = self.h3.as_ref() {
            // Unfortunately, we need to allocate/copy each datagram because of the Quinn API.
            // https://github.com/quinn-rs/quinn/issues/1724
            let mut buf = BytesMut::with_capacity(h3.header_datagram.len() + data.len());
            // Prepend the datagram with the header indicating the session ID.
            buf.extend_from_slice(&h3.header_datagram);
            buf.extend_from_slice(&data);
            buf.into()
        } else {
            data
        };

        self.conn.send_datagram(datagram)?;

        Ok(())
    }

    /// Computes the maximum size of datagrams that may be passed to
    /// [`send_datagram`](Self::send_datagram), or 0 when the peer does not accept datagrams.
    pub fn max_datagram_size(&self) -> usize {
        let mtu = self.conn.max_datagram_size().unwrap_or(0);
        if let Some(h3) = self.h3.as_ref() {
            mtu.saturating_sub(h3.header_datagram.len())
        } else {
            mtu
        }
    }

    /// Immediately close the connection with an error code and reason. See [`iroh::endpoint::Connection::close`].
    pub fn close(&self, code: u32, reason: &[u8]) {
        let code = if self.h3.is_some() {
            web_transport_proto::error_to_http3(code)
                .try_into()
                .unwrap()
        } else {
            code.into()
        };

        self.conn.close(code, reason)
    }

    /// Wait until the session is closed, returning the error. See [`iroh::endpoint::Connection::closed`].
    ///
    /// A peer's `CloseWebTransportSession` capsule, or a clean CONNECT FIN without a
    /// capsule, is reported as [`WebTransportError::Closed`]. Malformed capsule data
    /// returns [`WebTransportError::CapsuleError`].
    pub async fn closed(&self) -> SessionError {
        let err = self.conn.closed().await;
        if let Some(h3) = &self.h3 {
            // The CONNECT stream may still hold the peer's capsule; its reader ends
            // promptly once the connection is closed.
            let mut peer_close = h3.peer_close.clone();
            while peer_close.changed().await.is_ok() {}
        }
        self.peer_close().unwrap_or_else(|| err.into())
    }

    /// Return why the session was closed, or None if it's not closed. See [`iroh::endpoint::Connection::close_reason`].
    pub fn close_reason(&self) -> Option<SessionError> {
        let err = self.conn.close_reason()?;
        let Some(h3) = &self.h3 else {
            return Some(err.into());
        };
        // Checked before reading, so a finished reader's value is final.
        let finished = h3.peer_close.has_changed().is_err();
        if let Some(peer_close) = h3.peer_close.borrow().clone() {
            return Some(peer_close);
        }
        // A remote close is unsettled until the CONNECT stream reader finishes, since it
        // may still hold the peer's capsule. A local close wins over the capsule.
        if !finished && !matches!(err, endpoint::ConnectionError::LocallyClosed) {
            return None;
        }
        Some(err.into())
    }

    fn peer_close(&self) -> Option<SessionError> {
        self.h3.as_ref()?.peer_close.borrow().clone()
    }
}

async fn write_full_with_max_prio(
    send: &mut endpoint::SendStream,
    buf: &[u8],
) -> Result<(), SessionError> {
    // Set the stream priority to max and then write the stream header.
    // Otherwise the application could write data with lower priority than the header, resulting in queuing.
    // Also the header is very important for determining the session ID without reliable reset.
    send.set_priority(i32::MAX).ok();
    let res = match send.write_all(buf).await {
        Ok(_) => Ok(()),
        Err(endpoint::WriteError::ConnectionLost(err)) => Err(err.into()),
        Err(err) => Err(WebTransportError::WriteError(err).into()),
    };
    // Reset the stream priority back to the default of 0.
    send.set_priority(0).ok();
    res
}

impl Deref for Session {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.conn.fmt(f)
    }
}

impl PartialEq for Session {
    fn eq(&self, other: &Self) -> bool {
        self.conn.stable_id() == other.conn.stable_id()
    }
}

impl Eq for Session {}

#[derive(Clone)]
struct H3SessionState {
    // The session ID, as determined by the stream ID of the connect request.
    session_id: VarInt,
    // Cache the headers in front of each stream we open.
    header_uni: Vec<u8>,
    header_bi: Vec<u8>,
    header_datagram: Vec<u8>,

    // Held only so our control stream stays open until dropped.
    _control: Arc<endpoint::SendStream>,

    // The accept logic is stateful, so use an Arc<Mutex> to share it.
    accept: Arc<Mutex<H3SessionAccept>>,

    // The peer's CloseWebTransportSession capsule. Our connection close echoes it, but
    // that would report the close as local, without the code or reason.
    peer_close: watch::Receiver<Option<SessionError>>,

    // The request sent by the client.
    request: ConnectRequest,

    // The response sent by the server.
    response: ConnectResponse,
}

impl fmt::Debug for H3SessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("H3SessionState")
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}

impl H3SessionState {
    fn connect(
        conn: Connection,
        control: endpoint::SendStream,
        connect: &Connected,
        peer_close: watch::Receiver<Option<SessionError>>,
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
        let accept = H3SessionAccept::new(conn, session_id);
        Self {
            session_id,
            header_uni,
            header_bi,
            header_datagram,
            _control: Arc::new(control),
            accept: Arc::new(Mutex::new(accept)),
            peer_close,
            request: connect.request.clone(),
            response: connect.response.clone(),
        }
    }
}

// Type aliases just so clippy doesn't complain about the complexity.
type AcceptUni = dyn Stream<Item = Result<endpoint::RecvStream, endpoint::ConnectionError>> + Send;
type AcceptBi = dyn Stream<Item = Result<(endpoint::SendStream, endpoint::RecvStream), endpoint::ConnectionError>>
    + Send;
type PendingUni = dyn Future<Output = Result<Option<endpoint::RecvStream>, SessionError>> + Send;
type PendingBi = dyn Future<Output = Result<Option<(endpoint::SendStream, endpoint::RecvStream)>, SessionError>>
    + Send;

// Poll the shared accept state, then wake the *other* accepters once the lock is
// released.
//
// `H3SessionAccept` does not wake them itself: a waker is free to resume its task
// inline, and the first thing a resumed accepter does is take this same lock. An
// arrival or a failure is exactly what the others are parked waiting to retry
// after, so `Ready` is the signal.
fn poll_accept_uni_shared(
    accept: &Mutex<H3SessionAccept>,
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
    accept: &Mutex<H3SessionAccept>,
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

// Logic just for accepting streams, which is annoying because of the stream header.
struct H3SessionAccept {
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

    // `Waker::from(waiters.clone())`, cached so the inner accept futures are polled with
    // the same waker every time. That waker outlives every caller, so an accepter that
    // drops its future cannot take the wakeup path with it, and the layer below holds
    // one registration rather than one per caller.
    bi_waker: Waker,
    uni_waker: Waker,
}

impl H3SessionAccept {
    pub(crate) fn new(conn: Connection, session_id: VarInt) -> Self {
        // Create a stream that just outputs new streams, so it's easy to call from poll.
        let accept_uni = Box::pin(n0_future::stream::unfold(conn.clone(), |conn| async {
            Some((conn.accept_uni().await, conn))
        }));

        let accept_bi = Box::pin(n0_future::stream::unfold(conn, |conn| async {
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
        // Register before polling, not on the way out: the shared waker can fire from the
        // layer below at any point here, and a wake that lands before the caller is on
        // the list would be lost.
        self.uni_waiters.register(waiter);

        let waker = self.uni_waker.clone();
        let cx = &mut Context::from_waker(&waker);

        loop {
            // Accept any new streams.
            if let Poll::Ready(Some(res)) = self.accept_uni.poll_next(cx) {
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
            let res = match self.pending_uni.poll_next(cx) {
                Poll::Ready(Some(Ok(res))) => res,
                Poll::Ready(Some(Err(err))) => {
                    log_header_error(err, "unidirectional");
                    continue;
                }
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            };

            if let Some(recv) = res {
                let recv = RecvStream::new(recv, false);
                return Poll::Ready(Ok(recv));
            }

            // Keep looping if it's a stream we want to ignore.
        }
    }

    // Reads the stream header, returning Some if it's a WebTransport stream. The peer's QPACK
    // streams are discarded until they end, so they stay pending for the session's life.
    async fn decode_uni(
        mut recv: endpoint::RecvStream,
        expected_session: VarInt,
    ) -> Result<Option<endpoint::RecvStream>, SessionError> {
        // Read the VarInt at the start of the stream.
        let typ = StreamUni(read_varint(&mut recv).await?);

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
        let session_id = read_varint(&mut recv).await?;
        if session_id != expected_session {
            return Err(WebTransportError::UnknownSession.into());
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
            if let Poll::Ready(Some(res)) = self.accept_bi.poll_next(cx) {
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
            let res = match self.pending_bi.poll_next(cx) {
                Poll::Ready(Some(Ok(res))) => res,
                Poll::Ready(Some(Err(err))) => {
                    log_header_error(err, "bidirectional");
                    continue;
                }
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            };

            if let Some((send, recv)) = res {
                // Wrap the streams in our own types for correct error codes.
                let send = SendStream::new(send, false);
                let recv = RecvStream::new(recv, false);
                return Poll::Ready(Ok((send, recv)));
            }

            // Keep looping if it's a stream we want to ignore.
        }
    }

    // Reads the stream header, returning Some if it's a WebTransport stream.
    async fn decode_bi(
        send: endpoint::SendStream,
        mut recv: endpoint::RecvStream,
        expected_session: VarInt,
    ) -> Result<Option<(endpoint::SendStream, endpoint::RecvStream)>, SessionError> {
        let typ = read_varint(&mut recv).await?;
        if Frame(typ) != Frame::WEBTRANSPORT {
            tracing::debug!("ignoring unknown bidirectional stream: {typ:?}");
            return Ok(None);
        }

        // Read the session ID and validate it.
        let session_id = read_varint(&mut recv).await?;
        if session_id != expected_session {
            return Err(WebTransportError::UnknownSession.into());
        }

        Ok(Some((send, recv)))
    }
}

// Read a critical HTTP/3 stream to its end, discarding it. We advertise no QPACK dynamic table
// and act on no control frame after SETTINGS, but dropping the stream would send STOP_SENDING,
// which the peer must treat as a connection error, and leaving it unread would hold a whole
// receive window of the peer's data for the life of the session.
async fn discard(mut recv: endpoint::RecvStream) {
    while let Ok(Some(_)) = recv.read_chunk(usize::MAX).await {}
}

// Read a stream header VarInt, keeping the read's real cause. `VarInt::read` reports any
// failure as a truncation, which would hide a stream the peer reset before its header
// arrived.
async fn read_varint(recv: &mut endpoint::RecvStream) -> Result<VarInt, WebTransportError> {
    let mut buf = [0u8; 8];
    recv.read_exact(&mut buf[..1]).await?;

    // The first two bits encode the length.
    let size = 1 << (buf[0] >> 6);
    recv.read_exact(&mut buf[1..size]).await?;

    Ok(VarInt::decode(&mut &buf[..size]).expect("a complete varint"))
}

// Without reliable reset, a stream the peer resets early loses its header with it, which
// is routine for some applications. Anything else is a misbehaving peer.
fn log_header_error(err: SessionError, direction: &'static str) {
    match err {
        SessionError::WebTransportError(WebTransportError::ReadError(
            endpoint::ReadExactError::ReadError(
                endpoint::ReadError::Reset(_) | endpoint::ReadError::ConnectionLost(_),
            ),
        )) => tracing::debug!(?err, direction, "stream closed before its header"),
        _ => tracing::warn!(?err, direction, "failed to decode stream header"),
    }
}

impl web_transport_trait::Session for Session {
    type SendStream = SendStream;
    type RecvStream = RecvStream;
    type Error = SessionError;

    async fn accept_uni(&self) -> Result<Self::RecvStream, Self::Error> {
        Self::accept_uni(self).await
    }

    async fn accept_bi(&self) -> Result<(Self::SendStream, Self::RecvStream), Self::Error> {
        Self::accept_bi(self).await
    }

    async fn open_bi(&self) -> Result<(Self::SendStream, Self::RecvStream), Self::Error> {
        Self::open_bi(self).await
    }

    async fn open_uni(&self) -> Result<Self::SendStream, Self::Error> {
        Self::open_uni(self).await
    }

    fn close(&self, code: u32, reason: &str) {
        Self::close(self, code, reason.as_bytes());
    }

    async fn closed(&self) -> Self::Error {
        Self::closed(self).await
    }

    fn send_datagram(&self, data: Bytes) -> Result<(), Self::Error> {
        Self::send_datagram(self, data)
    }

    async fn recv_datagram(&self) -> Result<Bytes, Self::Error> {
        Self::read_datagram(self).await
    }

    fn max_datagram_size(&self) -> usize {
        Self::max_datagram_size(self)
    }

    fn protocol(&self) -> Option<&str> {
        Self::protocol(self)
    }

    fn stats(&self) -> impl web_transport_trait::Stats {
        let selected_path_stats = self
            .conn
            .paths()
            .iter()
            .find(|p| p.is_selected())
            .map(|p| p.stats());
        SessionStats {
            stats: self.conn.stats(),
            selected_path_stats,
        }
    }
}

pub struct SessionStats {
    stats: iroh::endpoint::ConnectionStats,
    selected_path_stats: Option<PathStats>,
}

impl web_transport_trait::Stats for SessionStats {
    fn bytes_sent(&self) -> Option<u64> {
        Some(self.stats.udp_tx.bytes)
    }

    fn bytes_received(&self) -> Option<u64> {
        Some(self.stats.udp_rx.bytes)
    }

    fn bytes_lost(&self) -> Option<u64> {
        Some(self.stats.lost_bytes)
    }

    fn packets_sent(&self) -> Option<u64> {
        Some(self.stats.udp_tx.datagrams)
    }

    fn packets_received(&self) -> Option<u64> {
        Some(self.stats.udp_rx.datagrams)
    }

    fn packets_lost(&self) -> Option<u64> {
        Some(self.stats.lost_packets)
    }

    fn rtt(&self) -> Option<std::time::Duration> {
        self.selected_path_stats.map(|p| p.rtt)
    }

    fn estimated_send_rate(&self) -> Option<u64> {
        let path_stats = self.selected_path_stats?;
        let rtt_secs = path_stats.rtt.as_secs_f64();
        if path_stats.cwnd > 0 && rtt_secs > 0.0 {
            Some((path_stats.cwnd as f64 * 8.0 / rtt_secs) as u64)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use iroh::{
        Endpoint,
        endpoint::{QuicTransportConfig, presets},
    };

    use super::*;

    const ALPN: &[u8] = b"test";
    const SESSION: VarInt = VarInt::from_u32(0);

    /// A connected client and server connection, plus the endpoints that drive them.
    async fn pair() -> (Connection, Connection, [Endpoint; 2]) {
        pair_with(Default::default()).await
    }

    /// [`pair`], with the client using `transport`.
    async fn pair_with(transport: QuicTransportConfig) -> (Connection, Connection, [Endpoint; 2]) {
        let client = Endpoint::builder(presets::Minimal)
            .transport_config(transport)
            .bind()
            .await
            .unwrap();
        let server = Endpoint::builder(presets::Minimal)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();

        let accept = async { server.accept().await.unwrap().await.unwrap() };
        let (client_conn, server_conn) = tokio::join!(
            async { client.connect(server.addr(), ALPN).await.unwrap() },
            accept
        );

        (client_conn, server_conn, [client, server])
    }

    async fn http3_pair() -> (Session, Connection, Connected, Settings, [Endpoint; 2]) {
        http3_pair_with(Default::default()).await
    }

    /// [`http3_pair`], with the session using `transport`.
    async fn http3_pair_with(
        transport: QuicTransportConfig,
    ) -> (Session, Connection, Connected, Settings, [Endpoint; 2]) {
        let (client, peer, endpoints) = pair_with(transport).await;
        let establish = Session::connect_h3(client, url::Url::parse("https://localhost/").unwrap());
        let accept = async {
            let settings = Settings::connect(&peer).await.unwrap();
            let connect = crate::Connecting::accept(&peer)
                .await
                .unwrap()
                .respond(http::StatusCode::OK)
                .await
                .unwrap();
            (connect, settings)
        };
        let (session, (connect, settings)) = tokio::join!(establish, accept);
        (session.unwrap(), peer, connect, settings, endpoints)
    }

    fn small_window() -> QuicTransportConfig {
        QuicTransportConfig::builder()
            .stream_receive_window(critical_streams::WINDOW.into())
            .build()
    }

    #[tokio::test]
    async fn drains_peer_control_stream() {
        let (session, peer, _connect, mut settings, _endpoints) =
            http3_pair_with(small_window()).await;
        critical_streams::check_control(&session, &peer, &mut settings.send).await;
    }

    #[tokio::test]
    async fn drains_peer_qpack_streams() {
        let (session, peer, _connect, _settings, _endpoints) =
            http3_pair_with(small_window()).await;
        critical_streams::check_qpack(&session, &peer).await;
    }

    /// Dropping the last session closes the connection at once, though the peer keeps CONNECT
    /// open and a stream and a native handle remain.
    #[tokio::test]
    async fn final_drop_closes() {
        for http3 in [true, false] {
            let (session, peer, _held, _endpoints) = session_pair(http3).await;
            let native = session.conn.clone();
            let _stream = session.open_uni().await.unwrap();
            drop(session);
            assert!(
                native.close_reason().is_some(),
                "the connection outlived its last session (http3: {http3})"
            );
            let err = timeout(Duration::from_secs(5), peer.closed())
                .await
                .unwrap();
            let code = crate::error::encode_stream_code(0, !http3);
            assert!(
                matches!(&err, endpoint::ConnectionError::ApplicationClosed(close) if close.error_code == code),
                "{err:?}"
            );
        }
    }

    #[tokio::test]
    async fn clones_keep_the_session_open() {
        for http3 in [true, false] {
            let (session, peer, _held, _endpoints) = session_pair(http3).await;
            let clone = session.clone();
            drop(session);
            assert!(clone.close_reason().is_none());
            clone.send_datagram(Bytes::from_static(b"alive")).unwrap();
            let datagram = timeout(Duration::from_secs(5), peer.read_datagram())
                .await
                .unwrap()
                .unwrap();
            assert!(datagram.ends_with(b"alive"));
        }
    }

    #[tokio::test]
    async fn explicit_close_survives_the_final_drop() {
        for http3 in [true, false] {
            let (session, peer, _held, _endpoints) = session_pair(http3).await;
            session.close(42, b"first");
            drop(session);
            let err = timeout(Duration::from_secs(5), peer.closed())
                .await
                .unwrap();
            let code = crate::error::encode_stream_code(42, !http3);
            assert!(
                matches!(&err, endpoint::ConnectionError::ApplicationClosed(close) if close.error_code == code && close.reason == b"first"[..]),
                "{err:?}"
            );
        }
    }

    /// A session, its peer, and the HTTP/3 streams the peer keeps open, if it has any.
    async fn session_pair(
        http3: bool,
    ) -> (
        Session,
        Connection,
        Option<(Connected, Settings)>,
        [Endpoint; 2],
    ) {
        if http3 {
            let (session, peer, connect, settings, endpoints) = http3_pair().await;
            (session, peer, Some((connect, settings)), endpoints)
        } else {
            let (client, peer, endpoints) = pair().await;
            (Session::raw(client), peer, None, endpoints)
        }
    }

    #[tokio::test]
    async fn clean_connect_fin_is_a_default_close() {
        let (session, _peer, mut connect, _settings, _endpoints) = http3_pair().await;
        connect.send.finish().unwrap();
        let err = session.closed().await;
        assert!(
            matches!(&err, SessionError::WebTransportError(WebTransportError::Closed { code: 0, reason }) if reason.is_empty()),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn truncated_connect_data_is_a_protocol_failure() {
        let (session, peer, mut connect, _settings, _endpoints) = http3_pair().await;
        connect.send.write_all(&[0]).await.unwrap();
        connect.send.finish().unwrap();
        let err = peer.closed().await;
        assert!(
            matches!(&err, endpoint::ConnectionError::ApplicationClosed(close) if close.error_code.into_inner() == 0x10e),
            "{err:?}"
        );
        assert!(matches!(
            session.closed().await,
            SessionError::WebTransportError(WebTransportError::CapsuleError(_))
        ));
    }

    #[tokio::test]
    async fn failed_connect_stream_preserves_the_connection_failure() {
        let (session, peer, _connect, _settings, _endpoints) = http3_pair().await;
        peer.close(0u32.into(), b"failure");
        let err = session.closed().await;
        assert!(
            matches!(&err, SessionError::ConnectionError(endpoint::ConnectionError::ApplicationClosed(close)) if close.error_code.into_inner() == 0 && close.reason == b"failure"[..]),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn receive_drop_uses_the_session_code_space() {
        for raw in [false, true] {
            let (client, peer, _endpoints) = pair().await;
            let mut send = client.open_uni().await.unwrap();
            send.write_all(b"data").await.unwrap();
            let recv = peer.accept_uni().await.unwrap();
            drop(RecvStream::new(recv, raw));
            assert_eq!(
                send.stopped().await.unwrap(),
                Some(crate::error::encode_stream_code(0, raw))
            );
        }
    }

    fn assert_reset(err: SessionError) {
        assert!(
            matches!(
                &err,
                SessionError::WebTransportError(WebTransportError::ReadError(
                    endpoint::ReadExactError::ReadError(endpoint::ReadError::Reset(code))
                )) if code.into_inner() == 7
            ),
            "{err:?}"
        );
    }

    /// A uni stream reset before its header arrived reports the reset, not a foreign session.
    #[tokio::test]
    async fn uni_reset_before_header() {
        let (client, server, _endpoints) = pair().await;

        // The stream type alone, so the reset also cuts off the session ID.
        let mut send = client.open_uni().await.unwrap();
        send.write_all(&[0x40, 0x54]).await.unwrap();
        send.reset(7u32.into()).unwrap();

        let recv = server.accept_uni().await.unwrap();
        let err = H3SessionAccept::decode_uni(recv, SESSION)
            .await
            .err()
            .unwrap();
        assert_reset(err);
    }

    /// A bi stream reset before its header arrived reports the reset, not a foreign session.
    #[tokio::test]
    async fn bi_reset_before_header() {
        let (client, server, _endpoints) = pair().await;

        let (mut send, _recv) = client.open_bi().await.unwrap();
        send.reset(7u32.into()).unwrap();

        let (send, recv) = server.accept_bi().await.unwrap();
        let err = H3SessionAccept::decode_bi(send, recv, SESSION)
            .await
            .err()
            .unwrap();
        assert_reset(err);
    }

    /// A stream that names another session is still reported as `UnknownSession`.
    #[tokio::test]
    async fn uni_other_session() {
        let (client, server, _endpoints) = pair().await;

        let mut send = client.open_uni().await.unwrap();
        send.write_all(&[0x40, 0x54, 0x04]).await.unwrap();
        send.finish().unwrap();

        let recv = server.accept_uni().await.unwrap();
        let err = H3SessionAccept::decode_uni(recv, SESSION)
            .await
            .err()
            .unwrap();
        assert!(
            matches!(
                err,
                SessionError::WebTransportError(WebTransportError::UnknownSession)
            ),
            "{err:?}"
        );
    }

    /// A peer without datagram support reports a max datagram size of 0 instead of panicking.
    #[tokio::test]
    async fn no_datagram_support() {
        let transport = QuicTransportConfig::builder()
            .datagram_receive_buffer_size(None)
            .build();
        let (_client, server, _endpoints) = pair_with(transport).await;

        assert_eq!(Session::raw(server).max_datagram_size(), 0);
    }
}

#[cfg(test)]
#[path = "../../tests/critical_streams.rs"]
mod critical_streams;
