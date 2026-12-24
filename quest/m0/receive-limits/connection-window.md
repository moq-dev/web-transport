# [M] Bound default connection receive window

## Goal

Every server and client configured by `web-transport-quinn`, `web-transport-noq`, `web-transport-node` (`@moq/web-transport`), and `web-transport-ffi` (Python, Kotlin, Swift) uses a finite, documented default QUIC connection receive window chosen from measurements (starting at 10 MB), instead of Quinn/Noq's unbounded `VarInt::MAX`. A caller's own `TransportConfig` wins over the default, `web-transport-quiche` keeps its already-finite window, and `web-transport-iroh` documents how callers bound iroh's endpoint window.

## Plan

Decided 2026-12-24 (`/quest-import` of [#709](https://github.com/moq-dev/web-transport/issues/709)):
- Maintainer: ✅ choose a finite, documented default connection receive window from measurements starting at 10 MB, applied to every server and client we configure (rejected: adopting `moq`'s 4 MiB unmeasured, or only documenting the unbounded default).
- Maintainer: ✅ apply the window as a default in JS (`@moq/web-transport`), Python (`web-transport-rs`), Kotlin (`dev.moq:web-transport`), and Swift (`WebTransport`) without exposing it as a binding setting (rejected: exposing both deadline and window, or exposing neither).
- Maintainer: ✅ a caller's own transport config wins over our window default, and `web-transport-iroh` gets documentation only for the window.
- Agent: ✅ do not install a smaller receive window before `CONNECT` and raise it afterwards, because QUIC `MAX_DATA` credit cannot be reclaimed once sent (`quinn-proto-0.11.19/src/connection/streams/state.rs:939-953` only records debt on shrink).
- Agent: ✅ keep `web-transport-quiche`'s receive window as-is, because `tokio-quiche` already defaults to finite bounds (`initial_max_data = 10_000_000`, auto-tuning up to `max_connection_window = 24 * 1024 * 1024`; `tokio-quiche-0.23.0/src/settings/quic.rs:435-505`), and document those defaults in `rs/web-transport-quiche/README.md`.

### Measurements first (before locking the constant)

Do not pick a constant blindly or invent an arbitrary pass threshold. Start measuring at **10 MB** (`10_000_000` B, matching Quinn's `8 * stream_receive_window` default `send_window` and `tokio-quiche`'s `initial_max_data`), respecting the **1.25 MB floor**: `quinn-proto`'s per-stream default is `1_250_000` B (100 Mbps × 100 ms; `quinn-proto-0.11.19/src/config/transport.rs:365-379`), so any connection window below 1.25 MB slows even a single stream.

Build a rerunnable, report-only Rust measurement harness (e.g., an `#[ignore]` test or example binary under `rs/web-transport-quinn` using an in-process UDP delay/rate-shaping proxy so it runs unprivileged on any host without `tc netem`) and record the exact command and observed numbers in the PR body and docs:
1. **Throughput at realistic bandwidth-delay products**: raise the harness sender's `send_window` above the largest candidate receive window (Quinn's default `send_window` is 10 MB, which would otherwise cap 16–32 MB candidates before receiver flow control engages). Sweep candidate receiver connection windows (at least 1.25 MB floor, 4 MiB for comparison with `moq`, 10 MB starting point, and larger values such as 16–32 MB) for both 1 stream and N concurrent streams across realistic BDPs — e.g. 100 Mbps × 50 ms (0.625 MB), 100 Mbps × 100 ms (1.25 MB), 500 Mbps × 50 ms (3.125 MB), 500 Mbps × 100 ms (6.25 MB), 1 Gbps × 20 ms (2.5 MB), and 1 Gbps × 100 ms (12.5 MB). Report achieved throughput (Mbps), peak buffered receiver bytes, and whether throughput was bounded by the per-stream window (1.25 MB), `send_window`, the connection receive window, or congestion control.
2. **Unread-stream head-of-line stall**: open streams without reading them until the peer blocks on connection flow control, then measure peak buffered bytes and the exact count of unread streams that stalls a fresh stream (at 10 MB with 1.25 MB per-stream windows, 8 full unread streams exhaust the entire connection window and block every other stream, including new streams and HTTP/3 control/capsule traffic, until an unread stream is read or `stop()`ped).
3. Select the finite default from those measurements (staying at 10 MB unless the data shows a clear reason to move it) and cite the measured numbers in the PR description and READMEs without adding a hard CI throughput threshold.

### Shared default and builder overrides

- **One shared default for Quinn, Node, and FFI**:
  - `rs/web-transport-node/src/lib.rs:201`, `rs/web-transport-ffi/src/server.rs:56`, and `rs/web-transport-ffi/src/client.rs:109` currently construct `quinn::TransportConfig::default()` directly, bypassing `web-transport-quinn`'s builders.
  - Export `pub const DEFAULT_RECEIVE_WINDOW` (byte count chosen from measurements) and `pub fn default_transport_config() -> quinn::TransportConfig` in `web-transport-quinn`, which starts from `quinn::TransportConfig::default()` and sets `.receive_window(...)`.
  - Use `default_transport_config()` in `web_transport_quinn::ClientBuilder::new`, `web_transport_quinn::ServerBuilder::new`, `rs/web-transport-node/src/lib.rs` (`transport_config`), `rs/web-transport-ffi/src/server.rs`, and `rs/web-transport-ffi/src/client.rs`.
  - Keep `ClientBuilder::with_transport_config` and `ServerBuilder::with_transport_config` replacing `self.transport` wholesale so a caller's own `quinn::TransportConfig` (including `VarInt::MAX` or any custom bound) wins unconditionally (preserving `moq-dev/moq`'s explicit 4 MiB setting).
- **`web-transport-noq` builder parity and override**:
  - `noq::ServerBuilder` and `noq::ClientBuilder` currently accept no `noq::TransportConfig`, so callers have no way to override a default there without new API. Also note `rs/web-transport-noq/src/server.rs:69-73` currently drops `self.congestion_controller` without calling `config.transport_config(...)`.
  - `noq::TransportConfig` implements `Clone` (`noq-proto-1.7.0/src/config/transport.rs:30`), so add `transport: noq::TransportConfig` initialized from `web_transport_noq::default_transport_config()` and additive `with_transport_config(self, transport: noq::TransportConfig) -> Self` to both `noq::ClientBuilder` (preserving `Clone`) and `noq::ServerBuilder`, routed through one shared `transport_config(...)` helper mirroring `rs/web-transport-quinn/src/client.rs:40-49`.
  - Verify `web_transport_quinn::DEFAULT_RECEIVE_WINDOW` and `web_transport_noq::DEFAULT_RECEIVE_WINDOW` match via one shared constant or a cross-crate test so they cannot drift.

### Tests and documentation

- **Config propagation tests**:
  - Update `rs/web-transport-quinn/src/client/tests.rs` (`assert_transport`), `rs/web-transport-quinn/src/server.rs` tests, and `rs/web-transport-node/src/lib.rs` (`option_tests`) to assert that default-built clients and servers carry the finite `DEFAULT_RECEIVE_WINDOW`, while `with_transport_config` preserves a caller's own window.
  - Add matching builder transport tests in `rs/web-transport-noq` (both `ClientBuilder` and `ServerBuilder`, covering default window, `with_transport_config`, and `with_congestion_control` ordering) and config checks in `rs/web-transport-ffi`.
- **Stall and recovery regression test**:
  - Add a deterministic loopback test in `web-transport-quinn` (and `web-transport-noq`) showing that filling unread streams up to the default connection receive window backpressures subsequent stream writes rather than growing receiver memory unboundedly, and that reading or calling `stop()` on an unread stream unblocks the stalled stream.
- **Documentation**:
  - Document the chosen finite default connection receive window, how to override it via `with_transport_config`, and the **unread-stream stall caveat** (e.g., at 10 MB with 1.25 MB per-stream windows, 8 full unread streams block all streams on the session until read or `stop()`ped; see `quinn-proto-0.11.19/src/config/transport.rs:120-125`) in `rs/web-transport-quinn/README.md` and `rs/web-transport-noq/README.md`.
  - Document the same default and stall caveat (linking the Quinn README section rather than duplicating prose) in `js/web-transport/README.md`, `rs/web-transport-ffi/README.md`, `py/web-transport/README.md`, `kt/README.md`, and `swift/README.md`.
  - Document `tokio-quiche`'s existing finite default (`initial_max_data` 10 MB / `max_connection_window` 24 MiB) in `rs/web-transport-quiche/README.md`.
  - Document in `rs/web-transport-iroh/README.md` that `iroh`'s default `QuicTransportConfig` leaves `receive_window` unbounded (`VarInt::MAX`, `iroh-1.7.0/src/endpoint/quic.rs:155`), and show both sides: pass a `QuicTransportConfig` built with `QuicTransportConfigBuilder::receive_window` to `Client::with_transport_config` for outgoing client connections (`Client::new` replaces the endpoint's transport config with `QuicTransportConfig::default()`, `rs/web-transport-iroh/src/client.rs:20-26,61`), and configure it on `Endpoint::builder(...).transport_config(...)` for incoming accepted connections.

### Overlap with parallel work

- Overlaps with [Bound server handshake deadline](/quest/m0/receive-limits/handshake-deadline.md) in `rs/web-transport-quinn/src/server.rs`, `rs/web-transport-noq/src/server.rs`, `rs/web-transport-node/src/lib.rs`, `rs/web-transport-ffi/src/server.rs`, and the crate/binding READMEs. Both quests run in parallel without `## Required`; whichever lands second merges `main` and preserves both changes.
- Also overlaps in `rs/web-transport-node/src/lib.rs` with [Expose server subprotocols and socket addresses in @moq/web-transport](/quest/m1/js-server-protocols-addresses.md).

## Related

- [Bound server handshake deadline](/quest/m0/receive-limits/handshake-deadline.md) - parallel half of [#709](https://github.com/moq-dev/web-transport/issues/709); overlaps server builders, option types, and READMEs
- [Bound server handshakes and connection receive windows](/quest/m0/receive-limits/README.md) - epic owning `## Closes` for [#709](https://github.com/moq-dev/web-transport/issues/709)
- [Expose server subprotocols and socket addresses in @moq/web-transport](/quest/m1/js-server-protocols-addresses.md) - also edits `rs/web-transport-node/src/lib.rs`
