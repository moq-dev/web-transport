# [S] Spike browser support for WebTransport.exportKeyingMaterial

## Goal

Verify whether current shipping browsers (Chrome/Chromium, Firefox, and Safari/WebKit) expose and interoperate on `WebTransport.exportKeyingMaterial(label, context)` per W3C WebTransport and `draft-ietf-webtrans-http3` §4.8, producing a concrete Go/No-Go report that decides whether to plan a cross-backend `Session::export_keying_material` implementation or defer/close [#728](https://github.com/moq-dev/web-transport/issues/728).

Non-goals: shipping production `export_keying_material` APIs, modifying tracked crate or binding code in the spike PR, or auto-closing [#728](https://github.com/moq-dev/web-transport/issues/728) if the verdict is Go.

## Plan

Settled 2026-12-26 (maintainer pick during `/quest-import` for [#728](https://github.com/moq-dev/web-transport/issues/728)):

- ✅ Spike browser support and live interop for `WebTransport.exportKeyingMaterial` first before designing or implementing `Session::export_keying_material` across backends (rejected: plan full cross-backend implementation now, plan native-only implementation now, close [#728](https://github.com/moq-dev/web-transport/issues/728) immediately).

### Spike procedure

Keep the spike lightweight, timeboxed, and throwaway. Place any temporary prototype code, scratch harnesses, or test scripts under `.tmp/export-keying-material-spike/` (or discard uncommitted throwaway edits) before committing so no prototype code lands on `main`.

1. **Browser API and engine matrix**
   - Check current shipping Chrome/Chromium, Firefox, and Safari/WebKit—plus the Playwright browser(s) installed for `just test-browser`—for `WebTransport.prototype.exportKeyingMaterial`.
   - Record for each engine: tested version, whether the method is exposed by default or gated behind a runtime flag / Origin Trial, return type (`Promise<ArrayBuffer>`), parameter validation (`label.byteLength <= 255`, `context.byteLength <= 255`), and current spec/binding status (`draft-ietf-webtrans-http3` §4.8, W3C WebTransport editor's draft, and `web-sys` unstable WebTransport bindings).

2. **Live interop verification (if at least one shipping browser exposes it)**
   - Build a minimal throwaway prototype on `web-transport-quinn` using the §4.8 TLS exporter label `"EXPORTER-WebTransport"` and context `session_id (u64 BE) || label.len() (u8) || label || context.len() (u8) || context`, reading `Session`'s `session_id: Option<VarInt>` ([rs/web-transport-quinn/src/session.rs](/rs/web-transport-quinn/src/session.rs#L90)) and calling `Connection::export_keying_material` (backed by `TlsSession::export_keying_material` in [rs/web-transport-quinn/src/crypto/session.rs](/rs/web-transport-quinn/src/crypto/session.rs#L195-L205)). Size the server's output buffer to the `byteLength` the browser returns, and record that length (TLS 1.3 exporter output depends on the requested length).
   - Verify byte-for-byte identical derived keys between the browser's `WebTransport.exportKeyingMaterial(label, context)` and the server prototype for:
     - non-empty `label` and non-empty `context`
     - non-empty `label` and empty `context`
     - `> 255`-byte `label` or `context` rejection.

3. **Design notes to capture if Go**
   - Document the open API decisions any follow-up implementation quest will need to settle, grounded in the current workspace:
     - **Shared-API scope (`AGENTS.md`)**: wire-encoding helper in [rs/web-transport-proto/src/lib.rs](/rs/web-transport-proto/src/lib.rs#L1-L28); native backends `web-transport-quinn` ([rs/web-transport-quinn/src/session.rs](/rs/web-transport-quinn/src/session.rs#L90)), `web-transport-noq` ([rs/web-transport-noq/src/session.rs](/rs/web-transport-noq/src/session.rs#L56)), `web-transport-iroh` ([rs/web-transport-iroh/src/session.rs](/rs/web-transport-iroh/src/session.rs#L39-L44)), and `web-transport-quiche` ([rs/web-transport-quiche/src/connection.rs](/rs/web-transport-quiche/src/connection.rs#L58), [rs/web-transport-quiche/src/ez/connection.rs](/rs/web-transport-quiche/src/ez/connection.rs)); browser backend `web-transport-wasm` ([rs/web-transport-wasm/src/session.rs](/rs/web-transport-wasm/src/session.rs#L28-L44)); platform router `web-transport` ([rs/web-transport/src/quinn.rs](/rs/web-transport/src/quinn.rs#L156-L247), [rs/web-transport/src/wasm.rs](/rs/web-transport/src/wasm.rs#L78-L151)); `web-transport-trait` ([rs/web-transport-trait/src/lib.rs](/rs/web-transport-trait/src/lib.rs#L117-L177)); `web-transport-ffi` (`py/`, `kt/`, `swift/`); and `rs/web-transport-node` + `js/web-transport`. Note that `qmux` has no TLS exporter.
     - **Silent `Deref` shadowing**: `Session` derefs to the underlying QUIC `Connection` on `quinn` ([rs/web-transport-quinn/src/session.rs](/rs/web-transport-quinn/src/session.rs#L655-L661)), `noq` ([rs/web-transport-noq/src/session.rs](/rs/web-transport-noq/src/session.rs#L702-L708)), and `iroh` ([rs/web-transport-iroh/src/session.rs](/rs/web-transport-iroh/src/session.rs#L391)). Today `session.export_keying_material(...)` already compiles via `Deref` and silently runs raw TLS export rather than WebTransport-scoped export; any implementation must shadow it and define raw-QUIC vs HTTP/3 behavior.
     - **Sync vs async and error surface**: `quinn`, `noq`, and `iroh` export synchronously into `&mut [u8]`, whereas `web-transport-quiche` needs new driver-owned plumbing to BoringSSL's `SslRef` (neither `quiche` 0.30.1 nor `ez::Connection` exposes `export_keying_material` directly) and the browser API returns `Promise<ArrayBuffer>` (async in `web-transport-wasm` and the cross-platform `web-transport` / `web-transport-trait` surface). In addition, `quinn`/`noq`'s unit `ExportKeyingMaterialError` cannot distinguish `> 255`-byte input validation errors from TLS exporter failures, so a dedicated error type is needed.

### Exit criteria

- Delete this quest in a single PR with **no production code changes** and **no GitHub closing keyword for `#728`**, reporting the verified browser support matrix, live interop results, and explicit Go/No-Go verdict in the PR body.
- **If Go** (at least one shipping browser exposes `exportKeyingMaterial` by default without flags or Origin Trials, and live interop succeeds): keep [#728](https://github.com/moq-dev/web-transport/issues/728) open and file/link a follow-up planning issue or quest for the cross-backend implementation.
- **If No-Go** (anything else: no default shipping browser support, flag-only / Origin Trial exposure, or divergent/failing interop): record the No-Go verdict in the PR body and update/close [#728](https://github.com/moq-dev/web-transport/issues/728) with the verified browser-support and interop findings.
