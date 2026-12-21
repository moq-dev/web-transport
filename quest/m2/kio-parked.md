# [S] Replace the two waiters.rs copies with kio's park

## Goal

`rs/web-transport-quinn/src/waiters.rs` and `rs/web-transport-quiche/src/waiters.rs`, which are byte-identical, are deleted. Both crates use a kio `Park` that lets go of its waiter when a poll finishes, so the behavior (a finished poll stops pinning the task's waker) has one owner.

## Plan

Settled in the 2026-12-06 import interview: ✅ upstream the behavior to kio (rejected: won't fix, a new shared crate here). Reason: kio is the only crate both depend on, and any kio user that parks a finished poll pins its waker, so the fix belongs there. The 2026-11-22 code audit kept the copies for the same reason.

kio's API is tracked in [moq-dev/moq#10810](https://github.com/moq-dev/moq/issues/10810), which asks for it in a 0.7.x release. That means this quest lands after the move to kio 0.7, which `quest/m2/kio-0.7.md` in https://github.com/moq-dev/web-transport/pull/622 plans. Once that PR lands, list it under `Required`. If the kio-0.7 move is still open when kio ships the API, do this in that PR instead and delete this quest.

Keep `Parked`'s regression test (a cloned park doesn't keep the original's poller), moved into kio's tests or kept against the new API. Keep the accept-waker tests green.

## Waiting

- crates.io: Publish compatible releases for kio and quiche. kio 0.7.3 has `Park::poll`, but its parking_lot_core 0.10.0 requires libc >=0.2.191 while quiche 0.30.1 and tokio-quiche 0.23.0 require libc <0.2.190. Verify with `cargo update -p kio` on the draft branch.

## Closes

- [#617](https://github.com/moq-dev/web-transport/issues/617) - share waiters.rs between web-transport-quiche and web-transport-quinn
