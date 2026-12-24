# [M] Bound server handshake deadline

## Goal

`Server::accept` in `web-transport-quinn`, `web-transport-noq`, and `web-transport-quiche` drops and closes any incoming connection that has not completed the QUIC handshake, HTTP/3 `SETTINGS` exchange, and WebTransport `CONNECT` request within a configurable deadline (default 30 seconds). The Node (`@moq/web-transport`), Python (`web-transport-rs`), Kotlin (`dev.moq:web-transport`), and Swift (`WebTransport`) packages expose this deadline as a server setting, and `web-transport-iroh` documents how callers bound `H3Request::accept` themselves.

## Plan

Decided 2026-12-24 (maintainer, `/quest-import` of [#709](https://github.com/moq-dev/web-transport/issues/709)):
- Default deadline: ✅ 30 seconds (`Duration::from_secs(30)`) across `quinn`, `noq`, `quiche`, and all language bindings (rejected: 10 seconds, no deadline). Matches `moq-dev/moq`'s `rs/moq-net/src/server.rs:23`.
- Bindings surface: ✅ expose the handshake deadline as a server setting in JS, Python, Kotlin, and Swift (rejected: exposing neither limit, exposing the connection receive window too).
- `web-transport-iroh`: ✅ documentation only; applications accept `iroh::endpoint::Connection` directly and call `H3Request::accept(conn)`, so they can wrap that future in their own timeout.

### Deadline clock and slow-accept-loop safety

Handshakes in `Server::accept` currently run inside `FuturesUnordered` and only make progress while `Server::accept(&mut self)` is polled (`rs/web-transport-quinn/src/server.rs:137-180`, `rs/web-transport-noq/src/server.rs:107-125`, `rs/web-transport-quiche/src/server.rs:202-221`). A naive wall-clock timer from arrival or across unpolled gaps would time out healthy clients whenever the caller spends longer than the deadline between `accept()` calls.

- **Clock start**: start a connection's deadline only when `Server::accept` pulls the incoming connection from the endpoint and begins driving its handshake (QUIC handshake + `SETTINGS` + `CONNECT`). Connections still waiting in the endpoint backlog before `accept()` pulls them have not started this clock.
- **Active accept-loop time**: advance handshake deadlines only while `Server::accept` is executing (track accumulated active time on `Server` and commit `now - entered_at` in a drop guard when `accept()` returns a `Request` or is cancelled). Between `accept()` calls, pending handshakes retain their remaining budget so a slow accept loop does not drop healthy clients.
- **Poll order and expiry**: poll ready handshakes ahead of expiry checks and ahead of pulling new incoming connections (preserving `web-transport-quinn`'s anti-starvation order and bringing `noq` and `quiche` in line with it). When a handshake's active deadline expires, drop its future so the sole `Connecting`/`Connection` handle drops and closes the underlying QUIC connection, log at `debug`/`warn`, and continue accepting other connections.
- **Runtime timer**:
  - `web-transport-quinn` supports non-Tokio runtimes (`async-std`, `smol`), so drive the timer through `quinn::Runtime::new_timer(runtime.now() + ...)` as `rs/web-transport-quinn/src/session.rs:517` does. Capture the `Arc<dyn quinn::Runtime>` from `ServerBuilder::with_certificate` (which already resolves `quinn::default_runtime()?`) or lazily via `quinn::default_runtime()` for `Server::new(endpoint)`, and keep a `#[cfg(test)]` or `with_runtime` seam if needed for mocked clocks.
  - `web-transport-noq` (`runtime-tokio`) and `web-transport-quiche` (Tokio-only) can use `tokio::time` (or `noq::Runtime::new_timer` in `noq`); `tokio-quiche`'s `Settings::handshake_timeout` is off by default and covers QUIC only (`tokio-quiche-0.23.0/src/settings/quic.rs:268-270`), so `web-transport-quiche`'s `Server::accept` still needs the full QUIC + `SETTINGS` + `CONNECT` deadline.

### Public API across backends and bindings

- **Rust (`web-transport-quinn`, `web-transport-noq`, `web-transport-quiche`)**:
  - Export `DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30)` (or document the 30 s default on the builders and `Server::new`).
  - Add `with_handshake_timeout(self, timeout: Option<Duration>) -> Self` on `ServerBuilder` (in `quiche`, on both `ServerInit` and `ServerWithListener` states, mirroring `with_keep_alive`) and on `Server` (so callers using `Server::new(...)` directly can override or disable it too). `Some(d)` sets the deadline; `None` disables it.
- **Node / JS (`rs/web-transport-node`, `js/web-transport`)**:
  - Add `handshake_timeout: Option<f64>` to `NapiServerOptions` in `rs/web-transport-node/src/lib.rs`, matching `idleTimeout` semantics: milliseconds as a non-negative safe integer via `millis("handshakeTimeout", ms)`, omitted keeps the 30,000 ms default, `0` disables (`None`).
  - Change `ServerOptions` in `js/web-transport/src/server.ts` from a type alias to `export interface ServerOptions extends TransportOptions` adding `handshakeTimeout?: number` with TSDoc (required by `bun js/common/check-docs.ts`). Keep `TransportOptions` and `SessionOptions` unchanged (server-only setting).
  - Regenerate and commit `js/web-transport/napi.cjs` and `js/web-transport/napi.d.cts` via `bun run --cwd js/web-transport build` (checked by `just ci`).
- **UniFFI (`rs/web-transport-ffi`) -> Python, Kotlin, Swift**:
  - Add `#[uniffi(default = Some(30.0))] pub handshake_timeout_secs: Option<f64>` to `ServerConfig` in `rs/web-transport-ffi/src/server.rs`, validated with `Duration::try_from_secs_f64` (rejecting negative, NaN, and infinite values like `max_idle_timeout_secs`) and forwarded to `web_transport_quinn::Server::with_handshake_timeout`. Note: adding a field to `web_transport_ffi::ServerConfig` is additive in Python/Kotlin/Swift because of the UniFFI default, but breaks Rust struct-literal callers of `web-transport-ffi` (coordinate with [the next breaking Rust release](https://github.com/moq-dev/web-transport/pull/711) if needed, or mark the PR title with `!` if `web-transport-ffi` is considered public Rust API).
  - Add `handshake_timeout: float | None = 30` to `Server.__init__` in `py/web-transport/python/web_transport/__init__.py` and pass it to `_uniffi.ServerConfig`.
  - Kotlin (`kt/`) and Swift (`swift/`) pick up `handshakeTimeoutSecs` automatically from UniFFI generation; update their READMEs and verify binding checks (`just test-kotlin`, `just test-swift`, `py/web-transport` unit/integration tests where host tools allow).

### Tests and documentation

- Use mocked time (`#[tokio::test(start_paused = true)]` and/or a mocked `quinn::Runtime` clock) for deadline unit tests across `quinn`, `noq`, and `quiche` — no wall-clock sleeps:
  1. Connection stalling after QUIC handshake before `SETTINGS`, and after `SETTINGS` before `CONNECT`, is dropped and closed when active accept time reaches the deadline, without stalling concurrent healthy clients.
  2. A slow `accept()` loop (pausing longer than the deadline between `accept()` calls) does not time out a healthy client whose handshake was already in flight or queued.
  3. Custom deadlines (shorter, `None`/disabled) take effect on both `ServerBuilder` and `Server::new`.
- Add option validation and behavior tests in `rs/web-transport-node`, `js/web-transport/tests/` (including `tests/consumer.ts`), `rs/web-transport-ffi`, and `py/web-transport/tests/unit/test_config.py`.
- Update READMEs for `rs/web-transport-quinn`, `rs/web-transport-noq`, `rs/web-transport-quiche`, `rs/web-transport-iroh` (noting `H3Request::accept` caller-side timeout), `rs/web-transport-ffi`, `js/web-transport`, `py/web-transport`, `kt/`, and `swift/`.

### Overlap with parallel work

- Overlaps with [Bound default connection receive window](/quest/m0/receive-limits/connection-window.md) in `rs/web-transport-quinn/src/server.rs`, `rs/web-transport-noq/src/server.rs`, `rs/web-transport-node/src/lib.rs`, `rs/web-transport-ffi/src/server.rs`, and the crate/binding READMEs. Both quests run in parallel without `## Required`; whichever lands second merges `main` and preserves both changes.
- Also overlaps in `rs/web-transport-node/src/lib.rs`, `js/web-transport/src/server.ts`, `js/web-transport/napi.cjs`, and `js/web-transport/napi.d.cts` with [Expose server subprotocols and socket addresses in @moq/web-transport](/quest/m1/js-server-protocols-addresses.md).

## Related

- [Bound default connection receive window](/quest/m0/receive-limits/connection-window.md) - parallel half of [#709](https://github.com/moq-dev/web-transport/issues/709); overlaps server builders, option types, and READMEs
- [Bound server handshakes and connection receive windows](/quest/m0/receive-limits/README.md) - epic owning `## Closes` for [#709](https://github.com/moq-dev/web-transport/issues/709)
- [Expose server subprotocols and socket addresses in @moq/web-transport](/quest/m1/js-server-protocols-addresses.md) - also edits `rs/web-transport-node/src/lib.rs`, `js/web-transport/src/server.ts`, and generated NAPI files
