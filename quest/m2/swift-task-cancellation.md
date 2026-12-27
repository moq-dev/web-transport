# [S] Enable Swift Task cancellation for async FFI calls

## Goal

Once UniFFI ships opt-in Swift `Task` cancellation ([mozilla/uniffi-rs#3057](https://github.com/mozilla/uniffi-rs/pull/3057)), upgrade `uniffi` in `rs/web-transport-ffi`, enable Swift cancellation for cancel-safe exported async methods (including `Server.accept()`), add Swift `HostTests` cancellation regression tests, and remove the Cancellation caveat from `swift/README.md`.

## Plan

Settled 2026-12-26 (triage of [#718](https://github.com/moq-dev/web-transport/issues/718)):

- ✅ Track upstream UniFFI Swift `Task` cancellation and adopt it once released, paired with a cancel-safety audit and coordinated breaking Swift API release notes (rejected: closing until UniFFI ships; hand-wrapping every async method in Swift with custom cancel handles).

### Breaking Swift API impact

Enabling UniFFI's Swift `Task` cancellation changes non-throwing `async` methods (`Server.accept()`, `Server.waitClosed()`, `Client.waitClosed()`, and `Session.waitClosed()`) to `async throws` so they can throw `CancellationError` when their Swift `Task` is cancelled. Mark the implementing PR as breaking (`!`), update Swift examples and tests (`swift/README.md`, `swift/Tests/HostTests/HostTests.swift`), and include breaking migration notes in the release PR.

### Cancel-safety audit before enabling cancellation

Audit every exported `pub async fn` in `rs/web-transport-ffi/src/` against the final `rs/web-transport-ffi/uniffi.toml` configuration shipped by UniFFI:

- **Already wrapped in `spawn_abortable`**: `Server::accept` (`rs/web-transport-ffi/src/server.rs`), `SessionRequest::reject` (`rs/web-transport-ffi/src/server.rs`), `Session::{open_bi, open_uni, accept_bi, accept_uni, receive_datagram, wait_closed}` (`rs/web-transport-ffi/src/session.rs`), `SendStream::{write, write_some, finish, wait_closed}` (`rs/web-transport-ffi/src/send_stream.rs`), and `RecvStream::{read, read_to_end, read_exact, wait_closed}` (`rs/web-transport-ffi/src/recv_stream.rs`). Confirm partial-read/write cancellation semantics on `SendStream::write`, `RecvStream::read_exact`, and `RecvStream::read_to_end`.
- **Not yet wrapped in `spawn_abortable` (currently using `RUNTIME.spawn`)**:
  - `SessionRequest::accept` (`rs/web-transport-ffi/src/server.rs`): takes `guard.take()` then spawns `request.ok()` on `RUNTIME.spawn`; verify whether aborting mid-handshake cleanly tears down the request or leaks an accepted session, and switch to `spawn_abortable` if safe.
  - `Client::connect` (`rs/web-transport-ffi/src/client.rs`), `Client::wait_closed` (`rs/web-transport-ffi/src/client.rs`), and `Server::wait_closed` (`rs/web-transport-ffi/src/server.rs`): switch to `spawn_abortable` so cancellation aborts the Tokio task instead of detaching it.

### Implementation and verification (once unblocked)

1. Upgrade `uniffi` in `rs/web-transport-ffi/Cargo.toml` (currently `0.33`) to the release containing `mozilla/uniffi-rs#3057` and configure Swift `Task` cancellation in `rs/web-transport-ffi/uniffi.toml`.
2. Complete the cancel-safety audit and fix the `RUNTIME.spawn` call sites in `rs/web-transport-ffi/src/` identified above.
3. Update `swift/Tests/HostTests/HostTests.swift` and `swift/README.md` for `async` -> `async throws` signature changes, add a `HostTests` regression test proving cancelling a `Task` awaiting `server.accept()` stops it promptly with `CancellationError` without losing or consuming the next client request, and remove the `## Cancellation` section from `swift/README.md`.
4. Verify all affected bindings (`swift/`, `py/web-transport`, `kt/`) per `rs/web-transport-ffi/AGENTS.md`: run `nix develop --command just test-swift` (on macOS) and `nix develop --command just ci`.

## Hosts

- macos - Swift package tests require macOS/Xcode

## Waiting

- mozilla/uniffi-rs: merge [mozilla/uniffi-rs#3057](https://github.com/mozilla/uniffi-rs/pull/3057) (tracking [mozilla/uniffi-rs#2771](https://github.com/mozilla/uniffi-rs/issues/2771); currently `CHANGES_REQUESTED` on `uniffi.toml` config shape) and ship a `uniffi` release with opt-in Swift `Task` cancellation; check the PR state and `uniffi` crate releases.

## Closes

- [#718](https://github.com/moq-dev/web-transport/issues/718)
