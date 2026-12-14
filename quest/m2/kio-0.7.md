# [M] Move to kio 0.7

## Goal

Move all kio users to 0.7. Only web-transport-quiche re-exports kio and accepts its `Waiter` in public `ez` poll methods, so it needs a breaking release. Quinn, noq and iroh use kio internally.

## Plan

kio 0.7.0 (2026-11-30) removes `Fan` and `Fan::hold()`, which the quinn, noq, iroh, and quiche sessions use for their `bi_waiters`/`uni_waiters`; it keeps `WaiterList`, `Park`, and `wait`, and adds a thread-scoped `kio::hold()`. Its [MIGRATE.md](https://github.com/moq-dev/moq/blob/kio-v0.7.0/rs/kio/MIGRATE.md) covers each change.

- Replace each `Fan` with a `WaiterList` under its own lock, not the accept-state mutex: Quinn polls a pending stream header with the shared accept waker while holding that mutex, and `FuturesUnordered` can call the waker inline, so a waker that takes the same mutex deadlocks. Deliver the wakes only after the accept-state lock is released. Port `waiters.rs`'s `Parked` in quinn and quiche.
- The hold's scope changed: `Fan::hold()` deferred one fan's wakes made from any thread, while `kio::hold()` defers only wakes made on the thread that opened it. Open the hold on each thread that wakes accept waiters under a lock, and keep the accept-waker tests (`accept_wakers.rs`, `ez_wakers.rs`, `poll.rs`) green.
- Enable the `async` feature wherever the crates `.await` a kio method; `kio::wait` itself needs none.
- Bump every manifest's `kio` together, and document the re-export break in web-transport-quiche's migration notes.

moq-dev/moq depends only on web-transport-proto and web-transport-trait, which don't use kio, so nothing downstream there waits on this. If dropping `Fan` loses something worth keeping, file an issue on moq-dev/moq to restore it in kio rather than rebuilding it here.
