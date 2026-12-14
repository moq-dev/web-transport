use bytes::Bytes;
use rustls_pki_types::CertificateDer;
use std::{
    collections::{hash_map, BTreeSet, HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    task::{Context, Poll, Waker},
    time::Duration,
};

use kio::{Waiter, WaiterList};
use tokio_quiche::{
    quic::{HandshakeInfo, QuicheConnection},
    quiche,
};

use crate::ez::Lock;

use super::{
    ConnectionClosed, ConnectionError, ConnectionStats, Metrics, Priorities, RecvState, SendState,
    StreamId,
};

// "drop" in ascii; if you see this then close(code)
const DROP_CODE: u64 = 0x64726F70;

/// How many datagrams to hold for the application before dropping the oldest.
const DGRAM_QUEUE_CAPACITY: usize = 32;

type AcceptBiResult = Poll<Result<(StreamId, Lock<SendState>, Lock<RecvState>), ConnectionError>>;

type AcceptUniResult = Poll<Result<(StreamId, Lock<RecvState>), ConnectionError>>;

type OpenBiResult =
    Poll<Result<(Option<Waker>, StreamId, Lock<SendState>, Lock<RecvState>), ConnectionError>>;
type OpenUniResult = Poll<Result<(Option<Waker>, StreamId, Lock<SendState>), ConnectionError>>;

pub(super) struct DriverState {
    send: HashSet<StreamId>,
    recv: HashSet<StreamId>,
    draining: HashMap<StreamId, tokio::sync::oneshot::Sender<quiche::Result<()>>>,
    waker: Option<Waker>,

    bi: DriverOpen<(Lock<SendState>, Lock<RecvState>)>,
    uni: DriverOpen<Lock<SendState>>,

    /// Ranks every open send stream, turning the application's `i32` send order
    /// into the `u8` urgency quiche schedules by. Connection-wide because the
    /// ranking is relative: one stream moving can shift the rest.
    priority: Priorities,

    close_requested: ConnectionClosed,
    closed: ConnectionClosed,

    /// Whether the handshake has completed, and with it every value below.
    ///
    /// Tracked separately from those values because each is independently
    /// optional: a connection can be established without, say, negotiating an
    /// ALPN, so their absence can't stand in for "not established yet".
    established: bool,

    /// The negotiated ALPN protocol, set after the handshake completes.
    alpn: Option<Vec<u8>>,

    /// The SNI server name from the TLS ClientHello, set after the handshake completes.
    server_name: Option<String>,

    /// The peer's certificate chain, set after the handshake completes.
    peer_certs: Option<Vec<CertificateDer<'static>>>,

    /// Whoever is waiting for the handshake to complete.
    handshake_waiters: WaiterList,

    /// Latest connection statistics, refreshed by the driver each poll.
    stats: ConnectionStats,

    /// Streams the peer opened, waiting to be handed out, and whoever is parked on
    /// them.
    ///
    /// These hold the stream *parts* rather than built `SendStream`/`RecvStream`:
    /// those keep a `Lock<DriverState>`, so parking one here would be a reference
    /// cycle. `Connection` assembles them, exactly as it does for `open_uni`.
    ///
    /// A channel would be the obvious home, but its receive future owns the waker
    /// registration and drops it with the future — so an abandoned poll would never
    /// be woken again. Parking here is what makes `poll_accept_*` honest, and the
    /// registrations are weak so an abandoned poll releases its slot rather than
    /// leaving a waker parked until the connection closes.
    accept_bi: VecDeque<(StreamId, Lock<SendState>, Lock<RecvState>)>,
    accept_uni: VecDeque<(StreamId, Lock<RecvState>)>,
    accept_bi_waiters: WaiterList,
    accept_uni_waiters: WaiterList,

    /// Datagrams received from the peer. Bounded: when the application cannot keep
    /// up the *oldest* is dropped, which is the unreliable-datagram contract and
    /// keeps the freshest data, unlike a channel that rejects the newest.
    dgram_in: VecDeque<Bytes>,
    dgram_in_waiters: WaiterList,
}

impl DriverState {
    pub fn new(server: bool) -> Self {
        let next_uni = match server {
            true => StreamId::SERVER_UNI,
            false => StreamId::CLIENT_UNI,
        };
        let next_bi = match server {
            true => StreamId::SERVER_BI,
            false => StreamId::CLIENT_BI,
        };

        Self {
            send: HashSet::new(),
            recv: HashSet::new(),
            draining: HashMap::new(),
            waker: None,
            close_requested: ConnectionClosed::default(),
            closed: ConnectionClosed::default(),
            bi: DriverOpen::new(next_bi),
            uni: DriverOpen::new(next_uni),
            priority: Priorities::default(),
            established: false,
            alpn: None,
            server_name: None,
            peer_certs: None,
            handshake_waiters: WaiterList::new(),
            accept_bi: VecDeque::new(),
            accept_uni: VecDeque::new(),
            accept_bi_waiters: WaiterList::new(),
            accept_uni_waiters: WaiterList::new(),
            dgram_in: VecDeque::new(),
            dgram_in_waiters: WaiterList::new(),
            stats: ConnectionStats::default(),
        }
    }

    /// Returns the most recent connection statistics snapshot.
    pub fn stats(&self) -> ConnectionStats {
        self.stats
    }

    #[must_use = "wake the waiters"]
    pub fn close(&mut self, err: ConnectionError) -> WaiterList {
        self.close_requested.abort(err)
    }

    pub fn closed(&self, waiter: &Waiter) -> Poll<ConnectionError> {
        self.closed.poll(waiter)
    }

    #[must_use = "wake the waiters"]
    fn finish_close(&self, err: ConnectionError) -> WaiterList {
        self.closed.abort(err)
    }

    fn close_requested(&self, waiter: &Waiter) -> Poll<ConnectionError> {
        self.close_requested.poll(waiter)
    }

    pub fn error(&self, waiter: &Waiter) -> Poll<ConnectionError> {
        if let Poll::Ready(err) = self.close_requested.poll(waiter) {
            return Poll::Ready(err);
        }

        self.closed.poll(waiter)
    }

    pub fn is_closed(&self) -> bool {
        self.close_requested.is_closed() || self.closed.is_closed()
    }

    /// Returns the negotiated ALPN protocol, if the handshake has completed.
    pub fn alpn(&self) -> Option<&[u8]> {
        self.alpn.as_deref()
    }

    /// Returns the SNI server name from the TLS ClientHello.
    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    /// Returns the peer's verified certificate chain, leaf first.
    pub fn peer_certificates(&self) -> Option<&[CertificateDer<'static>]> {
        self.peer_certs.as_deref()
    }

    /// Poll for handshake completion.
    /// Returns Ready once the handshake completes, or if the connection is closed.
    pub fn poll_handshake(&mut self, waiter: &Waiter) -> Poll<Result<(), ConnectionError>> {
        // Check if already established
        if self.established {
            return Poll::Ready(Ok(()));
        }

        // Check if connection is closed
        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        // Wait for handshake
        waiter.register(&mut self.handshake_waiters);
        Poll::Pending
    }

    /// Take everyone waiting for handshake completion, to be woken once the caller has
    /// released the lock. Should be called when the handshake completes.
    #[must_use = "wake the handshake waiters"]
    pub fn complete_handshake(&mut self) -> WaiterList {
        self.handshake_waiters.take()
    }

    /// Take the driver's waker, if any. The caller is responsible for waking it.
    #[must_use = "wake the driver"]
    pub fn wake(&mut self) -> Option<Waker> {
        self.waker.take()
    }

    #[must_use = "wake the driver"]
    pub fn send(&mut self, stream_id: StreamId) -> Option<Waker> {
        if !self.send.insert(stream_id) {
            return None;
        }

        // You should call wake() without holding the lock.
        self.waker.take()
    }

    pub fn drain(
        &mut self,
        id: StreamId,
        sender: tokio::sync::oneshot::Sender<quiche::Result<()>>,
    ) -> Option<Waker> {
        self.draining.insert(id, sender);
        self.waker.take()
    }

    /// Change a stream's send order, where higher values are sent first.
    ///
    /// The new urgency reaches quiche via the driver, so wake it.
    #[must_use = "wake the driver"]
    pub fn set_priority(&mut self, stream_id: StreamId, order: i32) -> Option<Waker> {
        self.priority.set(stream_id, order);
        self.waker.take()
    }

    /// Register a send stream without going through `open_*`, for tests that need
    /// several streams ranked against each other on one connection.
    #[cfg(test)]
    pub fn register_send(&mut self, stream_id: StreamId) {
        self.priority.insert(stream_id);
    }

    /// The send order a stream is ranked at, if it is registered.
    #[cfg(test)]
    pub fn priority_of(&self, stream_id: StreamId) -> Option<i32> {
        self.priority.order(stream_id)
    }

    /// The quiche urgency a stream's send order currently maps to.
    #[cfg(test)]
    pub fn urgency_of(&self, stream_id: StreamId) -> Option<u8> {
        self.priority.urgency(stream_id)
    }

    #[must_use = "wake the driver"]
    pub fn recv(&mut self, stream_id: StreamId) -> Option<Waker> {
        if !self.recv.insert(stream_id) {
            return None;
        }

        // You should call wake() without holding the lock.
        self.waker.take()
    }

    // Try to create the next bidirectional stream, although it may not be possible yet.
    pub fn open_bi(&mut self, waiter: &Waiter) -> OpenBiResult {
        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        if self.bi.capacity == 0 {
            waiter.register(&mut self.bi.waiters);
            return Poll::Pending;
        }
        self.bi.capacity -= 1;

        let id = self.bi.next.increment();
        tracing::trace!(?id, "opening bidirectional stream");

        let send = Lock::new(SendState::new(id));
        let recv = Lock::new(RecvState::new(id));
        self.bi.create.push((id, (send.clone(), recv.clone())));
        self.priority.insert(id);

        let wakeup = self.waker.take();
        Poll::Ready(Ok((wakeup, id, send, recv)))
    }

    /// Queue a stream the peer opened, returning the wakers to notify.
    ///
    /// The caller wakes them after releasing the lock, matching the rest of this
    /// type.
    #[must_use = "wake the waiters"]
    pub fn push_accept_bi(
        &mut self,
        id: StreamId,
        send: Lock<SendState>,
        recv: Lock<RecvState>,
    ) -> WaiterList {
        self.accept_bi.push_back((id, send, recv));
        self.accept_bi_waiters.take()
    }

    #[must_use = "wake the waiters"]
    pub fn push_accept_uni(&mut self, id: StreamId, recv: Lock<RecvState>) -> WaiterList {
        self.accept_uni.push_back((id, recv));
        self.accept_uni_waiters.take()
    }

    pub fn poll_accept_bi(&mut self, waiter: &Waiter) -> AcceptBiResult {
        // Drain what already arrived before reporting a close: streams the peer
        // opened are finite and the application is entitled to them.
        if let Some(parts) = self.accept_bi.pop_front() {
            return Poll::Ready(Ok(parts));
        }

        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        waiter.register(&mut self.accept_bi_waiters);
        Poll::Pending
    }

    pub fn poll_accept_uni(&mut self, waiter: &Waiter) -> AcceptUniResult {
        if let Some(parts) = self.accept_uni.pop_front() {
            return Poll::Ready(Ok(parts));
        }

        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        waiter.register(&mut self.accept_uni_waiters);
        Poll::Pending
    }

    /// Queue a datagram from the peer, returning the wakers to notify.
    ///
    /// Drops the oldest when full rather than the new arrival: for unreliable
    /// datagrams the freshest data is the useful data.
    #[must_use = "wake the waiters"]
    pub fn push_dgram_in(&mut self, datagram: Bytes) -> WaiterList {
        while self.dgram_in.len() >= DGRAM_QUEUE_CAPACITY {
            tracing::trace!("dropping oldest incoming datagram: queue full");
            self.dgram_in.pop_front();
        }

        self.dgram_in.push_back(datagram);
        self.dgram_in_waiters.take()
    }

    pub fn poll_dgram_in(&mut self, waiter: &Waiter) -> Poll<Result<Bytes, ConnectionError>> {
        if let Some(datagram) = self.dgram_in.pop_front() {
            return Poll::Ready(Ok(datagram));
        }

        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        waiter.register(&mut self.dgram_in_waiters);
        Poll::Pending
    }

    pub fn open_uni(&mut self, waiter: &Waiter) -> OpenUniResult {
        if let Poll::Ready(err) = self.error(waiter) {
            return Poll::Ready(Err(err));
        }

        if self.uni.capacity == 0 {
            waiter.register(&mut self.uni.waiters);
            return Poll::Pending;
        }

        self.uni.capacity -= 1;

        let id = self.uni.next.increment();
        tracing::trace!(?id, "opening unidirectional stream");

        let send = Lock::new(SendState::new(id));
        self.uni.create.push((id, send.clone()));
        self.priority.insert(id);

        let wakeup = self.waker.take();
        Poll::Ready(Ok((wakeup, id, send)))
    }
}

/// Periodically asks quiche to make the next packet ack-eliciting, keeping an
/// otherwise silent connection out of the peer's idle timeout and holding NAT
/// bindings open.
struct KeepAlive {
    period: Duration,
    /// Created on the first poll so the timer registers with the runtime that
    /// actually drives the connection, not whoever built the endpoint.
    ticker: Option<tokio::time::Interval>,
}

impl KeepAlive {
    fn new(period: Duration) -> Self {
        Self {
            period,
            ticker: None,
        }
    }

    /// Returns true when a keep-alive is due.
    fn poll(&mut self, waiter: &Waiter) -> bool {
        let period = self.period;
        let ticker = self.ticker.get_or_insert_with(|| {
            // The first tick is one period out; `interval` would instead fire
            // immediately and ping a connection that just finished handshaking.
            let start = tokio::time::Instant::now() + period;
            let mut ticker = tokio::time::interval_at(start, period);
            // A late tick means the connection was busy, which is exactly when a
            // keep-alive is unnecessary. Don't replay the backlog.
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            ticker
        });

        // `poll_tick` wants a `Context`; everything else in `ez` is handed a waiter.
        ticker
            .poll_tick(&mut Context::from_waker(waiter.waker()))
            .is_ready()
    }
}

pub(super) struct Driver {
    state: Lock<DriverState>,

    send: HashMap<StreamId, Lock<SendState>>,
    recv: HashMap<StreamId, Lock<RecvState>>,
    // Close waiters whose unread data prevents another readability edge.
    unread_closing: BTreeSet<StreamId>,

    // Datagrams. Only the outbound half is a channel now; inbound datagrams and
    // accepted streams are queued in `DriverState` so they can be polled.
    dgram_out: flume::Receiver<Bytes>,
    // Writable datagram size in bytes, published once at handshake. 0 means the
    // peer didn't negotiate the datagram extension.
    dgram_max: Arc<AtomicUsize>,

    keep_alive: Option<KeepAlive>,
}

impl Driver {
    pub fn new(
        state: Lock<DriverState>,
        dgram_out: flume::Receiver<Bytes>,
        dgram_max: Arc<AtomicUsize>,
        keep_alive: Option<Duration>,
    ) -> Self {
        Self {
            state,
            send: HashMap::new(),
            recv: HashMap::new(),
            unread_closing: BTreeSet::new(),
            dgram_out,
            dgram_max,
            keep_alive: keep_alive.map(KeepAlive::new),
        }
    }

    fn connected(
        &mut self,
        qconn: &mut QuicheConnection,
        _handshake_info: &HandshakeInfo,
    ) -> Result<(), ConnectionError> {
        // Capture the negotiated ALPN protocol.
        let alpn = qconn.application_proto();

        // SNI is only readable once BoringSSL has parsed the ClientHello, which
        // doesn't happen until the handshake runs — before that quiche is still
        // holding the Initial packet as unparsed bytes.
        let server_name = qconn.server_name().map(|s| s.to_string());

        // Copy the peer's chain out of quiche, which only lends it for as long as
        // the connection is alive. It's already been verified by the handshake we
        // just completed; on a server it's `None` unless client auth was requested.
        let peer_certs = qconn.peer_cert_chain().map(|chain| {
            chain
                .into_iter()
                .map(|der| CertificateDer::from(der.to_vec()))
                .collect()
        });

        // Publish the writable MTU once the handshake completes. The negotiated
        // value is fixed for the lifetime of the connection.
        self.dgram_max.store(
            qconn.dgram_max_writable_len().unwrap_or(0),
            Ordering::Relaxed,
        );

        let mut waiters = {
            let mut state = self.state.lock();
            state.alpn = (!alpn.is_empty()).then(|| alpn.to_vec());
            state.server_name = server_name;
            state.peer_certs = peer_certs;
            // Publish all of the above before marking the handshake complete: this
            // is what `Connection`'s accessors promise are already populated.
            state.established = true;
            state.complete_handshake()
        };

        // Wake all tasks waiting for handshake completion.
        waiters.wake();

        // Run poll once to advance any pending operations.
        match self.poll(&Waiter::noop(), qconn) {
            Poll::Ready(Err(e)) => Err(e),
            _ => Ok(()),
        }
    }

    fn read(&mut self, qconn: &mut QuicheConnection) -> Result<(), ConnectionError> {
        self.check_drained(qconn);
        while let Some(stream_id) = qconn.stream_readable_next() {
            let stream_id = StreamId::from(stream_id);

            tracing::trace!(?stream_id, "reading stream");

            if self.recv.contains_key(&stream_id) {
                self.flush_recv(qconn, stream_id)?;
            } else if stream_id.is_bi() {
                self.accept_bi(qconn, stream_id)?
            } else {
                self.accept_uni(qconn, stream_id)?
            }
        }

        // quiche only re-arms stream_readable_next once all data is read.
        // A reset can discard that data without another readability edge.
        let reset: Vec<_> = self
            .unread_closing
            .iter()
            .copied()
            .filter(|id| qconn.stream_finished((*id).into()))
            .collect();
        for id in reset {
            self.flush_recv(qconn, id)?;
        }
        Ok(())
    }

    fn accept_bi(
        &mut self,
        qconn: &mut QuicheConnection,
        stream_id: StreamId,
    ) -> Result<(), ConnectionError> {
        tracing::trace!(?stream_id, "accepting bidirectional stream");

        let mut state = RecvState::new(stream_id);
        state.flush(qconn)?;

        let state = Lock::new(state);

        self.recv.insert(stream_id, state.clone());
        let recv_state = state.clone();

        let mut state = SendState::new(stream_id);
        state.flush(qconn)?;

        // The peer can stop the send half before we ever accept it, in which case
        // that first flush already retired it. Tracking a stream nothing will flush
        // again would strand it here for the life of the connection: `notify` skips
        // a closed state and quiche won't report a collected stream writable. The
        // application still gets the handle, which reports the stop on first use.
        let live = !state.is_closed();

        let state = Lock::new(state);
        if live {
            self.send.insert(stream_id, state.clone());
        }

        let mut driver = self.state.lock();
        if live {
            driver.priority.insert(stream_id);
        }
        let mut waiters = driver.push_accept_bi(stream_id, state.clone(), recv_state);
        drop(driver);

        waiters.wake();

        Ok(())
    }

    fn accept_uni(
        &mut self,
        qconn: &mut QuicheConnection,
        stream_id: StreamId,
    ) -> Result<(), ConnectionError> {
        tracing::trace!(?stream_id, "accepting unidirectional stream");

        let mut state = RecvState::new(stream_id);
        state.flush(qconn)?;

        let state = Lock::new(state);
        self.recv.insert(stream_id, state.clone());

        let mut waiters = self.state.lock().push_accept_uni(stream_id, state);

        waiters.wake();

        Ok(())
    }

    fn write(&mut self, qconn: &mut QuicheConnection) -> Result<(), ConnectionError> {
        while let Some(stream_id) = qconn.stream_writable_next() {
            let stream_id = StreamId::from(stream_id);

            match self.send.entry(stream_id) {
                hash_map::Entry::Occupied(mut entry) => {
                    let state = entry.get_mut();
                    let mut state = state.lock();

                    let waker = state.flush(qconn)?;
                    let closed = state.is_closed();
                    drop(state);

                    if closed {
                        entry.remove();
                        self.state.lock().priority.remove(stream_id);
                    }

                    if let Some(waker) = waker {
                        waker.wake();
                    }
                }
                hash_map::Entry::Vacant(_entry) => {
                    tracing::warn!(?stream_id, "closed stream was writable");
                }
            }
        }

        Ok(())
    }

    async fn wait(&mut self, qconn: &mut QuicheConnection) -> Result<(), ConnectionError> {
        kio::wait(|waiter| self.poll(waiter, qconn)).await
    }

    fn poll(
        &mut self,
        waiter: &Waiter,
        qconn: &mut QuicheConnection,
    ) -> Poll<Result<(), ConnectionError>> {
        if !qconn.is_draining() {
            // Check if the application wants to close the connection.
            if let Poll::Ready(err) = self.state.lock().close_requested(waiter) {
                // Close the connection and return the error.
                return Poll::Ready(
                    match err {
                        ConnectionError::Local(code, reason) => {
                            qconn.close(true, code, reason.as_bytes())
                        }
                        ConnectionError::Dropped => qconn.close(true, DROP_CODE, b"dropped"),
                        ConnectionError::Remote(code, reason) => {
                            // This shouldn't happen, but just echo it back in case.
                            qconn.close(true, code, reason.as_bytes())
                        }
                        ConnectionError::Quiche(e) => {
                            qconn.close(true, 500, e.to_string().as_bytes())
                        }
                        ConnectionError::Unknown(reason) => {
                            qconn.close(true, 501, reason.as_bytes())
                        }
                    }
                    .map_err(ConnectionError::Quiche),
                );
            }
        }

        // Don't try to do anything during the handshake.
        if !qconn.is_established() {
            return Poll::Pending;
        }

        // quiche only adds a PING if the next packet wouldn't already be
        // ack-eliciting, so a tick on a busy connection costs nothing.
        let mut keep_alive = false;
        if let Some(k) = self.keep_alive.as_mut() {
            if k.poll(waiter) {
                qconn.send_ack_eliciting()?;
                keep_alive = true;
            }
        }

        // Snapshot stats while we hold an immutable view; stored under the lock below.
        let stats = ConnectionStats::from_quiche(qconn);

        let (sleep, send, recv, bi_waiters, uni_waiters) = {
            let mut driver = self.state.lock();
            driver.stats = stats;
            // Park the waker before checking for work. `send_datagram` pushes
            // to the channel first, then takes this waker — observing the
            // queue after we publish the waker means any racing producer is
            // guaranteed to either (a) see our waker and wake us, or (b) have
            // already enqueued an item we will see here.
            //
            // A plain `Waker`, not a registration: this slot has one owner, the driver
            // task, and whoever takes it wakes it exactly once.
            driver.waker = Some(waiter.waker().clone());

            let dgram_work = !self.dgram_out.is_empty();

            let sleep = driver.bi.create.is_empty()
                && driver.uni.create.is_empty()
                && driver.send.is_empty()
                && driver.recv.is_empty()
                && !dgram_work;

            for (id, (send, recv)) in driver.bi.create.drain(..) {
                qconn.stream_send(id.into(), &[], false)?;
                self.send.insert(id, send);
                self.recv.insert(id, recv);
            }

            for (id, send) in driver.uni.create.drain(..) {
                qconn.stream_send(id.into(), &[], false)?;
                self.send.insert(id, send);
            }

            // If we have spare capacity, wake up any blocked wakers.
            driver.bi.capacity = qconn.peer_streams_left_bidi();
            let bi_waiters = (driver.bi.capacity > 0).then(|| driver.bi.waiters.take());

            // If we have spare capacity, wake up any blocked wakers.
            driver.uni.capacity = qconn.peer_streams_left_uni();
            let uni_waiters = (driver.uni.capacity > 0).then(|| driver.uni.waiters.take());

            let send = std::mem::take(&mut driver.send);
            let recv = std::mem::take(&mut driver.recv);

            (sleep, send, recv, bi_waiters, uni_waiters)
        };

        bi_waiters.unwrap_or_default().wake();

        uni_waiters.unwrap_or_default().wake();

        // Inspect drains after publishing the driver's waker, so registration
        // racing this poll is either observed here or wakes another poll.
        self.check_drained(qconn);

        // Before the flushes, so a stream created above sends its first bytes at
        // the urgency it was opened with rather than quiche's default.
        self.apply_priorities(qconn)?;

        for stream_id in recv {
            self.flush_recv(qconn, stream_id)?;
        }

        for stream_id in send {
            self.flush_send(qconn, stream_id)?;
        }

        // A flush can close a stream, which promotes whatever it was holding back.
        self.apply_priorities(qconn)?;

        // Returning Ready hands control back to the io loop, which flushes the
        // scheduled PING to the socket.
        if sleep && !keep_alive {
            Poll::Pending
        } else {
            Poll::Ready(Ok(()))
        }
    }

    fn flush_recv(
        &mut self,
        qconn: &mut QuicheConnection,
        stream_id: StreamId,
    ) -> Result<(), ConnectionError> {
        if let hash_map::Entry::Occupied(mut entry) = self.recv.entry(stream_id) {
            let state = entry.get_mut();
            let mut state = state.lock();

            let waiters = state.flush(qconn)?;
            if state.waiting_for_close() && qconn.stream_readable(stream_id.into()) {
                self.unread_closing.insert(stream_id);
            } else {
                self.unread_closing.remove(&stream_id);
            }
            let closed = state.is_closed();
            drop(state);

            if closed {
                entry.remove();
            }

            for waker in waiters.into_iter().flatten() {
                waker.wake();
            }
        } else {
            tracing::warn!(?stream_id, "wakeup for closed stream");
        }

        Ok(())
    }

    fn flush_send(
        &mut self,
        qconn: &mut QuicheConnection,
        stream_id: StreamId,
    ) -> Result<(), ConnectionError> {
        if let hash_map::Entry::Occupied(mut entry) = self.send.entry(stream_id) {
            let state = entry.get_mut();
            let mut state = state.lock();

            let waker = state.flush(qconn)?;
            let closed = state.is_closed();
            drop(state);

            if closed {
                entry.remove();
                self.state.lock().priority.remove(stream_id);
            }

            if let Some(waker) = waker {
                waker.wake();
            }
        }

        // notify checks closure before taking the driver lock, so retirement can
        // race with enqueueing. A notification for a retired send stream is a no-op.
        Ok(())
    }

    /// Hand quiche the urgency changes the priority ranking has accumulated.
    ///
    /// Ranks are connection-wide, so a single `set_priority` (or a stream closing)
    /// can move several streams. They're collected in `DriverState` and applied
    /// here because this is the only place holding the quiche connection.
    fn apply_priorities(&mut self, qconn: &mut QuicheConnection) -> Result<(), ConnectionError> {
        let pending = self.state.lock().priority.take();
        if pending.is_empty() {
            return Ok(());
        }

        let mut deferred = Vec::new();

        for (stream_id, urgency) in pending {
            // The ranking knows about a stream from the moment it's opened, which is
            // a pass earlier than quiche does. Hold the urgency until the stream is
            // actually there rather than asking quiche to conjure it.
            if !self.send.contains_key(&stream_id) {
                deferred.push((stream_id, urgency));
                continue;
            }

            tracing::trace!(?stream_id, urgency, "updating stream priority");

            // `incremental` so streams sharing an urgency round-robin, matching how
            // quinn and qmux treat equal priorities.
            qconn.stream_priority(stream_id.into(), urgency, true)?;
        }

        if !deferred.is_empty() {
            self.state.lock().priority.defer(deferred);
        }

        Ok(())
    }

    fn abort(&mut self, err: ConnectionError) {
        let mut waiters = self.state.lock().close_requested.abort(err);
        waiters.wake();
    }

    fn check_drained(&mut self, qconn: &mut QuicheConnection) {
        let state = self.state.lock();
        let mut completed = Vec::new();
        for (&id, sender) in &state.draining {
            if sender.is_closed() {
                completed.push((id, Ok(())));
                continue;
            }
            let result = match qconn.stream_capacity(id.into()) {
                Ok(_) => continue,
                // A rejected CONNECT's receive half is stopped. Collection thus
                // implies acknowledgment of the finished send half; a peer stop
                // also ends our obligation to deliver its response.
                Err(quiche::Error::InvalidStreamState(_) | quiche::Error::StreamStopped(_)) => {
                    Ok(())
                }
                Err(err) => Err(err),
            };
            completed.push((id, result));
        }
        drop(state);
        for (id, result) in completed {
            let sender = self.state.lock().draining.remove(&id).unwrap();
            // Cancellation is allowed; a dropped receiver needs no notification.
            let _ = sender.send(result);
        }
    }
}

impl tokio_quiche::ApplicationOverQuic for Driver {
    fn on_conn_established(
        &mut self,
        qconn: &mut QuicheConnection,
        handshake_info: &tokio_quiche::quic::HandshakeInfo,
    ) -> tokio_quiche::QuicResult<()> {
        if let Err(e) = self.connected(qconn, handshake_info) {
            self.abort(e);
        }

        Ok(())
    }

    fn should_act(&self) -> bool {
        // TODO
        true
    }

    async fn wait_for_data(
        &mut self,
        qconn: &mut QuicheConnection,
    ) -> Result<(), tokio_quiche::BoxError> {
        if let Err(e) = self.wait(qconn).await {
            self.abort(e.clone());
        }

        Ok(())
    }

    fn process_reads(&mut self, qconn: &mut QuicheConnection) -> tokio_quiche::QuicResult<()> {
        if let Err(e) = self.read(qconn) {
            self.abort(e);
            return Ok(());
        }

        // Drain any incoming datagrams into the application-side flume channel.
        // The channel is bounded — if the application can't keep up we drop
        // the new datagram (consistent with the unreliable contract).
        loop {
            match qconn.dgram_recv_buf() {
                Ok(dgram) => {
                    let (data, start) = dgram.into_parts();
                    let buf = Bytes::from(data).slice(start..);
                    let mut waiters = self.state.lock().push_dgram_in(buf);

                    waiters.wake();
                }
                Err(quiche::Error::Done) => break,
                Err(err) => {
                    tracing::trace!(?err, "ignoring datagram recv error");
                    break;
                }
            }
        }

        Ok(())
    }

    fn process_writes(&mut self, qconn: &mut QuicheConnection) -> tokio_quiche::QuicResult<()> {
        if let Err(e) = self.write(qconn) {
            self.abort(e);
            return Ok(());
        }

        // `write` can close streams, and this runs on iterations where `poll` never
        // does, so the ranking is settled here too before any packet leaves.
        if let Err(e) = self.apply_priorities(qconn) {
            self.abort(e);
            return Ok(());
        }

        // Datagrams are unreliable by spec — on any send failure (queue full,
        // too large, peer didn't negotiate, etc.) we drop the datagram rather
        // than buffer it and risk leaking memory under backpressure.
        while let Ok(buf) = self.dgram_out.try_recv() {
            match qconn.dgram_send(&buf) {
                Ok(()) => {}
                Err(err) => {
                    tracing::trace!(?err, len = buf.len(), "dropping outbound datagram");
                }
            }
        }

        Ok(())
    }

    fn on_conn_close<M: Metrics>(
        &mut self,
        qconn: &mut QuicheConnection,
        _metrics: &M,
        connection_result: &tokio_quiche::QuicResult<()>,
    ) {
        let state = self.state.lock();

        let err = if let Poll::Ready(err) = state.close_requested.poll(&Waiter::noop()) {
            err
        } else if let Some(local) = qconn.local_error() {
            let reason = String::from_utf8_lossy(&local.reason).to_string();
            ConnectionError::Local(local.error_code, reason)
        } else if let Some(peer) = qconn.peer_error() {
            let reason = String::from_utf8_lossy(&peer.reason).to_string();
            ConnectionError::Remote(peer.error_code, reason)
        } else if let Err(err) = connection_result {
            ConnectionError::Unknown(
                anyhow::Chain::new(err.as_ref())
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(": "),
            )
        } else {
            ConnectionError::Unknown("no error message".to_string())
        };

        // Mark the connection closed only after the driver is done. In particular,
        // a local close request must not make Connection::closed resolve before
        // quiche has had an opportunity to emit CONNECTION_CLOSE.
        let mut closed = state.finish_close(err.clone());

        // Also wake up anyone waiting locally if the peer closed.
        let mut requested = state.close_requested.abort(err);

        // Both lists are woken *after* the guard goes, unlike everywhere else in this
        // file where the guard is a temporary that drops with the statement. A resumed
        // task's first move is to take this same lock, and this is the teardown path:
        // deadlocking here would strand the close and everything waiting on it.
        drop(state);

        closed.wake();
        requested.wake();
    }
}

struct DriverOpen<T> {
    next: StreamId,
    capacity: u64,
    create: Vec<(StreamId, T)>,
    waiters: WaiterList,
}

impl<T> DriverOpen<T> {
    pub fn new(next: StreamId) -> Self {
        Self {
            next,
            capacity: 0,
            create: Vec::new(),
            waiters: WaiterList::new(),
        }
    }
}

#[cfg(test)]
mod tests;
