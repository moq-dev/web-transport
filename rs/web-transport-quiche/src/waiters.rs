use std::task::{Context, Poll};

use kio::{Park, Waiter};

/// Retain registrations across pending polls, releasing the task as soon as the poll finishes.
#[derive(Clone, Default)]
pub(crate) struct Parked(Park);

impl Parked {
    pub(crate) fn poll<T>(
        &mut self,
        cx: &Context<'_>,
        poll: impl FnOnce(&Waiter) -> Poll<T>,
    ) -> Poll<T> {
        // A clone would record new registrations only on the temporary waiter.
        let result = poll(self.0.hold(cx));
        if result.is_ready() {
            self.0 = Park::default();
        }
        result
    }
}

#[cfg(test)]
mod test;
