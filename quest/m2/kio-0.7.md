# [M] Move to kio 0.7

## Goal

Every crate here builds on kio 0.7 instead of 0.6, so a caller on kio 0.7 can hand its `kio::Waiter` to the `poll_*` methods of web-transport-quinn, -noq, -quiche, and -iroh. This is a breaking (`!`) release of each crate that re-exports `kio`.

## Plan

kio 0.7.0 (2026-11-30) removes `Fan` and `Fan::hold()`, which the quinn, noq, iroh, and quiche sessions use for their `bi_waiters`/`uni_waiters`; it keeps `WaiterList`, `Park`, and `wait`, and adds a thread-scoped `kio::hold()`. Its [MIGRATE.md](https://github.com/moq-dev/moq/blob/main/rs/kio/MIGRATE.md) covers each change.

- Replace each `Fan` with a `WaiterList` under a lock the session already holds, and port `waiters.rs`'s `Parked` in quinn and quiche.
- The hold's scope changed: `Fan::hold()` deferred one fan's wakes made from any thread, while `kio::hold()` defers only wakes made on the thread that opened it. Open the hold on each thread that wakes accept waiters under a lock, and keep the accept-waker tests (`accept_wakers.rs`, `ez_wakers.rs`, `poll.rs`) green.
- Enable the `async` feature wherever the crates `.await` a kio method; `kio::wait` itself needs none.
- Bump every manifest's `kio` together, and note the re-export break in each crate's migration notes.

moq-dev/moq depends only on web-transport-proto and web-transport-trait, which don't use kio, so nothing downstream there waits on this.
