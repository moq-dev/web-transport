use futures::ready;
use kio::Waiter;
use std::{
    collections::VecDeque,
    io,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use tokio_quiche::quiche;

use bytes::{BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, ReadBuf};

use crate::{ez::DriverState, waiters::Parked};

use super::{Lock, StreamError, StreamId};

use tokio_quiche::quic::QuicheConnection;

// "recv" in ascii; if you see this then read everything or close(code)
const DROP_CODE: u64 = 0x72656376;

pub(super) struct RecvState {
    id: StreamId,

    // Data that has been read and needs to be returned to the application.
    queued: VecDeque<Bytes>,

    // The amount of data that should be queued.
    max: usize,

    // A close poll can overlap a pending read.
    blocked: Option<Waker>,
    closing: Option<Waker>,

    // Set when STREAM_FIN
    fin: bool,

    // Set when RESET_STREAM is received
    reset: Option<u64>,

    // Set when STOP_SENDING is sent
    stop: Option<u64>,

    // Buffer for reading data.
    buf: BytesMut,

    // The size of the buffer doubles each time until it reaches the maximum size.
    buf_capacity: usize,

    // Set when FIN is received, STOP_SENDING is sent, or RESET_STREAM is received.
    closed: bool,
}

impl RecvState {
    pub fn new(id: StreamId) -> Self {
        Self {
            id,
            queued: Default::default(),
            max: 0,
            blocked: None,
            closing: None,
            fin: false,
            reset: None,
            stop: None,
            buf: BytesMut::with_capacity(64),
            buf_capacity: 64,
            closed: false,
        }
    }

    pub fn poll_read_chunk(
        &mut self,
        waiter: &Waiter,
        max: usize,
    ) -> Poll<Result<Option<Bytes>, StreamError>> {
        if let Some(reset) = self.reset {
            return Poll::Ready(Err(StreamError::Reset(reset)));
        }

        if let Some(stop) = self.stop {
            return Poll::Ready(Err(StreamError::Stop(stop)));
        }

        if let Some(mut chunk) = self.queued.pop_front() {
            if chunk.len() > max {
                let remain = chunk.split_off(max);
                self.queued.push_front(remain);
            }
            return Poll::Ready(Ok(Some(chunk)));
        }

        if self.fin {
            return Poll::Ready(Ok(None));
        }

        // We'll return None if FIN, otherwise return an empty chunk.
        if max == 0 {
            return Poll::Ready(Ok(Some(Bytes::new())));
        }

        self.max = max;
        self.blocked = Some(waiter.waker().clone());

        Poll::Pending
    }

    pub fn poll_closed(&mut self, waiter: &Waiter) -> Poll<Result<(), StreamError>> {
        if self.fin && self.queued.is_empty() {
            Poll::Ready(Ok(()))
        } else if let Some(reset) = self.reset {
            Poll::Ready(Err(StreamError::Reset(reset)))
        } else if let Some(stop) = self.stop {
            Poll::Ready(Err(StreamError::Stop(stop)))
        } else {
            self.closing = Some(waiter.waker().clone());
            Poll::Pending
        }
    }

    fn take_waiters(&mut self) -> [Option<Waker>; 2] {
        [self.blocked.take(), self.closing.take()]
    }

    #[must_use = "wake the driver"]
    pub fn flush(&mut self, qconn: &mut QuicheConnection) -> quiche::Result<[Option<Waker>; 2]> {
        if self.reset.is_some() {
            return Ok(self.take_waiters());
        }

        if let Some(code) = self.stop {
            tracing::trace!(stream_id = ?self.id, code, "sending STOP_SENDING");
            // Stopping a single stream must never tear down the whole connection.
            // quiche returns Done / InvalidStreamState when the stream is already
            // finished or gone, which is a benign no-op here, not a fatal error.
            match qconn.stream_shutdown(self.id.into(), quiche::Shutdown::Read, code) {
                Ok(()) | Err(quiche::Error::Done) | Err(quiche::Error::InvalidStreamState(_)) => {}
                Err(e) => return Err(e),
            }
            self.closed = true;
            return Ok(self.take_waiters());
        }

        let mut changed = false;

        // Even without a read request, a zero-length receive distinguishes
        // RESET_STREAM from an empty FIN without consuming application data.
        while self.max > 0
            || (self.waiting_for_close()
                && qconn.stream_finished(self.id.into())
                && qconn.stream_readable(self.id.into()))
        {
            if self.buf.capacity() == 0 {
                // TODO get the readable size in Quiche so we can use that instead of guessing.
                self.buf_capacity = (self.buf_capacity * 2).min(32 * 1024);
                self.buf.reserve(self.buf_capacity);
            }

            let n = self.buf.capacity().min(self.max);
            match qconn.stream_recv_buf(self.id.into(), (&mut self.buf).limit(n)) {
                Ok((n, done)) => {
                    tracing::trace!(
                        stream_id = ?self.id,
                        size = n,
                        "received STREAM",
                    );

                    if n > 0 {
                        self.queued.push_back(self.buf.split_to(n).freeze());
                        self.max -= n;
                    }

                    changed = true;

                    if done {
                        tracing::trace!(stream_id = ?self.id, "received FIN");

                        self.fin = true;
                        self.closed = true;
                        return Ok(self.take_waiters());
                    }
                }
                Err(quiche::Error::Done) => {
                    if qconn.stream_finished(self.id.into()) {
                        tracing::trace!(stream_id = ?self.id, "received FIN");

                        self.fin = true;
                        self.closed = true;
                        return Ok(self.take_waiters());
                    }
                    break;
                }
                Err(quiche::Error::StreamReset(code)) => {
                    tracing::trace!(stream_id = ?self.id, code, "received RESET_STREAM");

                    self.reset = Some(code);
                    self.closed = true;
                    return Ok(self.take_waiters());
                }
                Err(e) => return Err(e),
            }
        }

        if changed {
            Ok([self.blocked.take(), None])
        } else {
            // Don't wake up the application if nothing was received.
            Ok([None, None])
        }
    }

    pub fn waiting_for_close(&self) -> bool {
        self.closing.is_some()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

/// A stream that can be used to receive bytes.
pub struct RecvStream {
    id: StreamId,
    state: Lock<RecvState>,
    driver: Lock<DriverState>,

    // For the `AsyncRead` impl, which is handed a `Context` rather than a waiter.
    parked: Parked,
}

impl RecvStream {
    pub(super) fn new(id: StreamId, state: Lock<RecvState>, driver: Lock<DriverState>) -> Self {
        Self {
            id,
            state,
            driver,
            parked: Parked::default(),
        }
    }

    /// Returns the QUIC stream ID.
    pub fn id(&self) -> StreamId {
        self.id
    }

    /// Read some data into the buffer and return the amount read.
    ///
    /// Returns [None] if the stream has been finished by the remote.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, StreamError> {
        Ok(self.read_chunk(buf.len()).await?.map(|chunk| {
            buf[..chunk.len()].copy_from_slice(&chunk);
            chunk.len()
        }))
    }

    /// Read a chunk of data from the stream, avoiding a copy.
    ///
    /// Returns [None] if the stream has been finished by the remote.
    pub async fn read_chunk(&mut self, max: usize) -> Result<Option<Bytes>, StreamError> {
        kio::wait(|waiter| self.poll_read_chunk(waiter, max)).await
    }

    /// Poll to read some data into the buffer, returning the amount read.
    ///
    /// Returns `None` if the stream has been finished by the remote.
    pub fn poll_read(
        &mut self,
        waiter: &Waiter,
        buf: &mut [u8],
    ) -> Poll<Result<Option<usize>, StreamError>> {
        let chunk = ready!(self.poll_read_chunk(waiter, buf.len()))?;

        Poll::Ready(Ok(chunk.map(|chunk| {
            buf[..chunk.len()].copy_from_slice(&chunk);
            chunk.len()
        })))
    }

    /// Poll to read a chunk of data from the stream, avoiding a copy.
    ///
    /// Returns `None` if the stream has been finished by the remote.
    pub fn poll_read_chunk(
        &mut self,
        waiter: &Waiter,
        max: usize,
    ) -> Poll<Result<Option<Bytes>, StreamError>> {
        let mut state = self.state.lock();
        if let Poll::Ready(res) = state.poll_read_chunk(waiter, max) {
            // FIN becomes observable to a close waiter when the last chunk drains.
            if state.fin && state.queued.is_empty() {
                let closing = state.closing.take();
                drop(state);
                if let Some(waker) = closing {
                    waker.wake();
                }
            }
            return Poll::Ready(res);
        }
        drop(state);

        self.request_recv(waiter)
    }

    fn request_recv<T>(&self, waiter: &Waiter) -> Poll<Result<T, StreamError>> {
        let waker = {
            let mut driver = self.driver.lock();
            if let Poll::Ready(res) = driver.error(waiter) {
                return Poll::Ready(Err(res.into()));
            }
            driver.recv(self.id)
        };
        if let Some(waker) = waker {
            waker.wake();
        }

        Poll::Pending
    }

    /// Read data into a mutable buffer and return the amount read.
    ///
    /// The buffer will be advanced by the number of bytes read.
    /// Returns [None] if the stream has been finished by the remote.
    pub async fn read_buf<B: BufMut>(&mut self, buf: &mut B) -> Result<Option<usize>, StreamError> {
        match self
            .read(unsafe {
                std::mem::transmute::<&mut bytes::buf::UninitSlice, &mut [u8]>(buf.chunk_mut())
            })
            .await?
        {
            Some(n) if n > 0 => {
                unsafe { buf.advance_mut(n) };
                Ok(Some(n))
            }
            _ => Ok(None),
        }
    }

    /// Read until the end of the stream (or the limit is hit).
    pub async fn read_all(&mut self, max: usize) -> Result<Bytes, StreamError> {
        let buf = BytesMut::new();
        let mut limit = buf.limit(max);
        while limit.has_remaining_mut() && self.read_buf(&mut limit).await?.is_some() {}
        Ok(limit.into_inner().freeze())
    }

    /// Tell the other end to stop sending data with the given error code.
    ///
    /// This sends a STOP_SENDING frame to the remote.
    pub fn stop(&mut self, code: u64) {
        self.state.lock().stop = Some(code);

        let waker = self.driver.lock().recv(self.id);
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Returns true if the stream is closed by either side.
    ///
    /// This includes:
    /// - We sent a STOP_SENDING via [RecvStream::stop]
    /// - We received a RESET_STREAM from the remote
    /// - We received a FIN from the remote
    pub fn is_closed(&self) -> bool {
        self.state.lock().is_closed()
    }

    /// Poll until the stream is closed by either side.
    pub fn poll_closed(&mut self, waiter: &Waiter) -> Poll<Result<(), StreamError>> {
        if let Poll::Ready(res) = self.state.lock().poll_closed(waiter) {
            return Poll::Ready(res);
        }

        // A reset may already have arrived before this waiter registered.
        self.request_recv(waiter)
    }

    /// Wait until the stream is closed by either side.
    ///
    /// This includes:
    /// - We sent a STOP_SENDING via [RecvStream::stop]
    /// - We received a RESET_STREAM from the remote
    /// - We received a FIN from the remote
    ///
    /// **NOTE**: This takes `&mut` to match quiche and slightly simplify the implementation.
    pub async fn closed(&mut self) -> Result<(), StreamError> {
        kio::wait(|waiter| self.poll_closed(waiter)).await
    }
}

impl Drop for RecvStream {
    fn drop(&mut self) {
        let mut state = self.state.lock();

        if !state.fin && state.reset.is_none() && state.stop.is_none() {
            state.stop = Some(DROP_CODE);
            // Avoid two locks at once.
            drop(state);

            let waker = self.driver.lock().recv(self.id);
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

impl AsyncRead for RecvStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<Result<(), io::Error>> {
        let waiter = self.parked.hold(cx);
        let res = self.poll_read_chunk(&waiter, buf.remaining());
        self.parked.settle(&res);

        match ready!(res) {
            Ok(Some(chunk)) => buf.put_slice(&chunk),
            Ok(None) => {}
            Err(e) => return Poll::Ready(Err(io::Error::other(e.to_string()))),
        };
        Poll::Ready(Ok(()))
    }
}
