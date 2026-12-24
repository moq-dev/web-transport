# [S] Expose server subprotocols and socket addresses in @moq/web-transport

## Goal

A `@moq/web-transport` server can read the subprotocols a client offered, select one when accepting, and report its own bound address and each peer's address, while staying strictly additive over the existing API (`request.url` remains a `Promise<string>`).

Non-goals: subprotocol support in the Python, Kotlin, and Swift bindings (`rs/web-transport-ffi`, `py/`, `kt/`, `swift/`), and any connect-time latency target (the latency gap mentioned in [#706](https://github.com/moq-dev/web-transport/issues/706) is not proven to come from this API).

## Plan

Decided 2026-12-24 (maintainer, `/quest-import` of [#706](https://github.com/moq-dev/web-transport/issues/706)):
- API surface: ✅ add `request.protocols`, `request.ok({ protocol })`, `request.remoteAddress`, `session.remoteAddress` (live, reflects QUIC connection migration), and `server.localAddress`.
- Address shape: ✅ `{ host: string; port: number }` objects (`SocketAddress`), matching `rs/web-transport-ffi`'s `RemoteAddress` (rejected: `"host:port"` strings). IPv6 `host` is unbracketed (`addr.ip().to_string()`), matching `rs/web-transport-ffi/src/session.rs:148-152`.
- Compatibility: ✅ additive only — keep `request.url` as `Promise<string>`; make all new getters plain synchronous values that stay readable after `request.ok()` / `request.reject()` (and after `server.close()` for `server.localAddress`).
- Non-goals: ✅ skip Python/Kotlin/Swift subprotocols and skip any latency target.

### Native NAPI layer (`rs/web-transport-node/src/lib.rs`)

- Add `#[napi(object)] pub struct NapiSocketAddress { pub host: String, pub port: u16 }` (with a `From<std::net::SocketAddr>` helper) and `#[napi(object)] pub struct NapiAcceptOptions { pub protocol: Option<String> }`.
- **`NapiServer::local_address`**: `NapiServer::accept` holds `ServerState::server`'s async mutex across its `.await`, so read `server.local_addr().map_err(reason)?` (via `web_transport_quinn::Server: Deref<Target = quinn::Endpoint>`, `rs/web-transport-quinn/src/server.rs:121-127`) during `NapiServer::bind` before moving `server` into the mutex. Store `local_address: NapiSocketAddress` outside the mutex and expose it as a synchronous `#[napi(getter)] pub fn local_address(&self) -> NapiSocketAddress` so it never blocks behind `accept()` and stays readable after `close()`.
- **`NapiRequest::protocols` and `NapiRequest::remote_address`**: snapshot `request.protocols.clone()` (`rs/web-transport-proto/src/connect.rs:138`) and `NapiSocketAddress::from(request.conn().remote_address())` (`rs/web-transport-quinn/src/server.rs:232`) when constructing `NapiRequest`, storing them outside the `Mutex<Option<web_transport_quinn::Request>>`. Expose synchronous `#[napi(getter)]` methods so both stay readable without locking and remain readable after `ok()` or `reject()`.
- **`NapiRequest::ok(&self, options: Option<NapiAcceptOptions>)`**: `web_transport_quinn::Request::respond` consumes `self` before checking whether the selected protocol was offered (`rs/web-transport-quinn/src/server.rs:214-221`, `rs/web-transport-quinn/src/connect.rs:66-70`). Mirror `rs/web-transport-ffi/src/server.rs:261-264`: under the lock, validate `if let Some(protocol) = options.and_then(|o| o.protocol)` against `request.protocols.contains(&protocol)` **before** calling `guard.take()`. Reject with an error (`Status::InvalidArg`) while leaving the request unconsumed so the caller can still `reject()` (or retry `ok()`). When valid, call `request.respond(ConnectResponse::default().with_protocol(protocol))` (`rs/web-transport-proto/src/connect.rs:447`); when omitted, keep calling `request.ok()`.
- **`NapiSession::remote_address`**: expose a synchronous `#[napi(getter)] pub fn remote_address(&self) -> NapiSocketAddress` that queries `self.inner.remote_address()` live on each read (reflecting QUIC connection migration and remaining readable after close).

### TypeScript wrapper (`js/web-transport/src/`)

- Export `SocketAddress` (`{ host: string; port: number }`) and `RequestAcceptOptions` (`{ protocol?: string }`) from `js/web-transport/src/index.ts`, with TSDoc on every exported type and property (`bun js/common/check-docs.ts` enforces full coverage).
- `Server` (`js/web-transport/src/server.ts`): add `get localAddress(): SocketAddress`.
- `Request` (`js/web-transport/src/request.ts`): add `get protocols(): readonly string[]`, `get remoteAddress(): SocketAddress`, and `ok(options?: RequestAcceptOptions): Promise<Session>` forwarding `options` to `this.#inner.ok(options)`. Keep `get url(): Promise<string>` unchanged.
- `Session` (`js/web-transport/src/session.ts`): add `get remoteAddress(): SocketAddress | undefined`, returning `this.#session?.remoteAddress` (always defined on server-accepted sessions, `undefined` on client sessions until `ready` resolves, and live once connected).
- Regenerate and commit `js/web-transport/napi.cjs` and `js/web-transport/napi.d.cts` via `bun run --cwd js/web-transport build` (`just ci` fails on drift via `git diff --exit-code HEAD -- Cargo.lock js/web-transport/napi.cjs js/web-transport/napi.d.cts`).

### Tests, docs, and examples

- Update `js/web-transport/README.md` (Server section and examples) to document `server.localAddress` (including binding port `0`), `request.protocols`, `request.ok({ protocol })`, `request.remoteAddress`, and `session.remoteAddress`.
- Update `js/web-transport/tests/consumer.ts` to typecheck `SocketAddress`, `RequestAcceptOptions`, `server.localAddress`, `request.protocols`, `request.remoteAddress`, `request.ok({ protocol })`, and `session.remoteAddress`.
- Update `js/web-transport/tests/runtime.mjs` and `js/web-transport/tests/session.test.ts` to bind `127.0.0.1:0` directly via `server.localAddress.port` (dropping the `dgram.createSocket` `freePort()` workaround) and add tests covering:
  - `server.localAddress` on ephemeral IPv4 and IPv6 binds, readable while `accept()` is pending and after `server.close()`.
  - `request.protocols` (empty when omitted, ordered when multiple offered) and `request.remoteAddress` before and after `ok()` and `reject()`.
  - `request.ok({ protocol })` matching an offered protocol (verifying both client and server `session.protocol`), and `request.ok()` / `request.ok({})` selecting none.
  - `request.ok({ protocol: "unoffered" })` rejecting without consuming the request, followed by a successful `request.reject(406)` (and a separate test following with a valid `request.ok({ protocol: offered })`).
  - `session.remoteAddress` on server sessions and client sessions (including `undefined` before `ready` resolves and live `{ host, port }` once connected).
- Run `just ci` and `bun run --cwd js/web-transport test:runtime`.

## Closes

- [#706](https://github.com/moq-dev/web-transport/issues/706)

## Related

- [Bound server handshake deadline](/quest/m0/receive-limits/handshake-deadline.md) - also edits `rs/web-transport-node/src/lib.rs`, `js/web-transport/src/server.ts`, and generated NAPI files
- [Bound default connection receive window](/quest/m0/receive-limits/connection-window.md) - also edits `rs/web-transport-node/src/lib.rs`
