//! Trait conformance and Quinn's retained close waiter.

use std::future::{poll_fn, Future};

use anyhow::Result;
use web_transport_quinn as backend;
use web_transport_trait::{poll::Session, Error as _};

#[path = "../../tests/quinn_pair.rs"]
mod quinn_pair;
use quinn_pair::pair;

#[path = "../../web-transport-trait/tests/conformance/mod.rs"]
mod conformance;
#[path = "../../web-transport-trait/tests/conformance/poll.rs"]
mod poll;

#[tokio::test]
async fn async_conformance() -> Result<()> {
    conformance::check(pair().await?, web_transport_trait::Error::session_error).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poll_conformance() -> Result<()> {
    poll::check(pair().await?).await;
    Ok(())
}

/// A `Pending` operation must be *resumed*, not restarted. Poll `poll_closed` once
/// against a waker that goes nowhere, then drive it to completion on a different one:
/// if the implementation rebuilt its close-wait future per poll it would have dropped
/// Quinn's notifier registration and this would hang.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_operation_is_resumed_not_restarted() -> Result<()> {
    let (mut client, mut server) = pair().await?;

    let mut closed = std::pin::pin!(poll_fn(|cx| client.poll_closed(cx)));

    // Register, then abandon that poll.
    let noop = std::task::Waker::noop();
    assert!(
        closed
            .as_mut()
            .poll(&mut std::task::Context::from_waker(noop))
            .is_pending(),
        "the session should still be open"
    );

    // Disambiguate from the inherent `close`, which takes bytes.
    Session::close(&mut server, 42, "bye");

    // Now drive it on the real task waker.
    let err = closed.await;
    assert!(
        err.session_error().is_some(),
        "expected an application close, got {err:?}"
    );

    Ok(())
}
