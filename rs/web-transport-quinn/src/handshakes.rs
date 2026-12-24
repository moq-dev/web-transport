//! Handshakes in flight, bounded by the time a server spends driving them.

use std::{
    collections::BTreeMap,
    future::{poll_fn, Future},
    pin::Pin,
    sync::Arc,
    task::{ready, Context, Poll},
    time::{Duration, Instant},
};

use futures::{
    future::{abortable, AbortHandle, Aborted, BoxFuture},
    stream::FuturesUnordered,
    FutureExt, StreamExt,
};

/// How long a client may take to complete its handshake unless configured otherwise.
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Handshakes that only progress while [`Handshakes::drive`] is polled.
///
/// Deadlines are measured on a clock that stops along with them, so a caller that is slow to
/// come back for the next handshake never uses up a client's time.
pub(crate) struct Handshakes<T> {
    pending: FuturesUnordered<BoxFuture<'static, (u64, Result<T, Aborted>)>>,
    /// Every pending handshake, oldest first because ids are assigned in order.
    started: BTreeMap<u64, Started>,
    next_id: u64,
    /// Time spent in every earlier [`Driving`].
    active: Duration,
    timeout: Option<Duration>,
}

struct Started {
    /// The total active time when the handshake began.
    at: Duration,
    abort: AbortHandle,
}

impl<T> Default for Handshakes<T> {
    fn default() -> Self {
        Self {
            pending: Default::default(),
            started: Default::default(),
            next_id: 0,
            active: Duration::ZERO,
            timeout: Some(DEFAULT_TIMEOUT),
        }
    }
}

impl<T: 'static> Handshakes<T> {
    /// Set the deadline of every handshake, including those already pending, or `None` for none.
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    /// Run the clock until the returned guard is dropped.
    ///
    /// Panics if no async runtime is detected.
    pub fn drive(&mut self) -> Driving<'_, T> {
        // The endpoint does not expose its runtime, so detect it as Session does.
        let runtime = quinn::default_runtime().expect("no async runtime found");
        Driving {
            entered: runtime.now(),
            timer: None,
            handshakes: self,
            runtime,
        }
    }
}

/// Drives the pending handshakes, with their clock running.
pub(crate) struct Driving<'a, T> {
    handshakes: &'a mut Handshakes<T>,
    runtime: Arc<dyn quinn::Runtime>,
    entered: Instant,
    /// Fires when the oldest handshake's deadline passes.
    timer: Option<(Instant, Pin<Box<dyn quinn::AsyncTimer>>)>,
}

impl<T: Send + 'static> Driving<'_, T> {
    /// Add a handshake, starting its deadline now.
    pub fn push(&mut self, handshake: impl Future<Output = T> + Send + 'static) {
        let id = self.handshakes.next_id;
        self.handshakes.next_id += 1;

        let (handshake, abort) = abortable(handshake);
        let at = self.active();
        self.handshakes.started.insert(id, Started { at, abort });
        self.handshakes
            .pending
            .push(handshake.map(move |res| (id, res)).boxed());
    }

    /// Wait for the next handshake to finish, dropping any that miss their deadline.
    ///
    /// Returns `None` once there are none left.
    pub async fn next(&mut self) -> Option<T> {
        poll_fn(|cx| self.poll_next(cx)).await
    }

    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        loop {
            // A handshake that is ready wins over its own deadline.
            match self.handshakes.pending.poll_next_unpin(cx) {
                Poll::Ready(Some((id, res))) => {
                    self.handshakes.started.remove(&id);
                    match res {
                        Ok(res) => return Poll::Ready(Some(res)),
                        Err(Aborted) => continue,
                    }
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {}
            }

            // Polling again drops the handshake this aborted.
            ready!(self.poll_expire(cx));
        }
    }

    /// Abort the oldest handshake once its deadline passes.
    fn poll_expire(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let Some(deadline) = self.deadline() else {
            return Poll::Pending;
        };

        // An overdue handshake must not outlive this poll: the caller may cancel before a timer fires.
        if self.runtime.now() < deadline {
            let timer = match &mut self.timer {
                Some((at, timer)) if *at == deadline => timer,
                timer => &mut timer.insert((deadline, self.runtime.new_timer(deadline))).1,
            };
            ready!(timer.as_mut().poll(cx));
        }

        if let Some((_, started)) = self.handshakes.started.pop_first() {
            tracing::debug!(timeout = ?self.handshakes.timeout, "dropping unfinished handshake");
            started.abort.abort();
        }
        Poll::Ready(())
    }

    /// When the oldest handshake expires if the clock keeps running, or `None` if it never does.
    fn deadline(&self) -> Option<Instant> {
        let (_, oldest) = self.handshakes.started.first_key_value()?;
        // Too far away to represent is never.
        let deadline = oldest.at.checked_add(self.handshakes.timeout?)?;
        self.entered
            .checked_add(deadline.saturating_sub(self.handshakes.active))
    }
}

impl<T> Driving<'_, T> {
    /// The total active time, including this guard's.
    fn active(&self) -> Duration {
        let elapsed = self.runtime.now().saturating_duration_since(self.entered);
        self.handshakes.active + elapsed
    }
}

impl<T> Drop for Driving<'_, T> {
    fn drop(&mut self) {
        self.handshakes.active = self.active();
    }
}

#[cfg(test)]
#[path = "../../tests/handshakes.rs"]
mod test;
