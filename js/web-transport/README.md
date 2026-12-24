# @moq/web-transport

WebTransport for Node.js, powered by native QUIC/HTTP3 via NAPI-RS.

Provides a custom client and server API for setup, then exposes the standard [W3C WebTransport API](https://www.w3.org/TR/webtransport/) for streams, datagrams, and session lifecycle.

See the [package and backend selection guide](https://github.com/moq-dev/web-transport/blob/main/PACKAGE-SELECTION.md) for alternatives and integration boundaries.

## Installation

```bash
bun add @moq/web-transport
```

Keep optional dependencies enabled. The native binary comes from the
`@moq/web-transport-<platform>` package for your system. Installing with
`--omit=optional` skips it, so Node.js cannot load the module.

## Client

Connect to a WebTransport server using the `Session` class, which implements the W3C `WebTransport` interface:

```ts
import Session from "@moq/web-transport";

const session = new Session("https://example.com:4443/path");
await session.ready;

// Use the standard W3C WebTransport API from here on
```

### Certificate options

```ts
// Skip certificate verification (testing only!)
const session = new Session("https://localhost:4443", {
	serverCertificateDisableVerify: true,
});

// Pin to specific certificate hashes
const session = new Session("https://localhost:4443", {
	serverCertificateHashes: [
		{ algorithm: "sha-256", value: certHash },
	],
});
```

### Subprotocol negotiation

```ts
const session = new Session("https://example.com:4443/path", {
	protocols: ["moqt-16"],
});
await session.ready;
console.log(session.protocol); // "moqt-16" (server-selected)
```

### Idle timeout and keep-alive

A session closes after 30 seconds without network activity, and sends no keep-alives, unless configured. Both options take milliseconds and must be non-negative safe integers:

```ts
const session = new Session("https://example.com:4443/path", {
	idleTimeout: 60_000, // close after 60 seconds of inactivity; 0 disables this endpoint's timeout
	keepAliveInterval: 10_000, // send a keep-alive after 10 seconds without sending; 0 or omitted sends none
});
```

QUIC uses the smaller of both peers' idle timeouts, so disabling one endpoint's timeout leaves the peer's in effect. To keep an otherwise idle session open, set `keepAliveInterval` below the effective idle timeout on either endpoint. An expired idle timeout is a connection failure, so it rejects `session.closed` with a session `WebTransportError`.

### Unread streams

Each session buffers at most 10 MB of stream data you have not read. The limit is not
configurable. At that point the peer cannot send on any stream, so read every
incoming stream or `cancel()` it; see
[the receive window](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#connection-receive-window) for details.

### Polyfill

Install `Session` as the global `WebTransport` for libraries that expect the browser API:

```ts
import { install } from "@moq/web-transport";

install(); // globalThis.WebTransport = Session, plus WebTransportError (no-op if already defined)
```

## Server

Use `Server` to accept incoming connections. Each `Request` can be accepted (returning a W3C `Session`) or rejected:

```ts
import { Server } from "@moq/web-transport";
import fs from "node:fs";

const cert = fs.readFileSync("cert.pem");
const key = fs.readFileSync("key.pem");

const server = Server.bind("[::]:4443", cert, key);

// Stop accepting new connections when shutting down.
process.once("SIGINT", () => server.close());

while (true) {
	const request = await server.accept();
	if (!request) break;

	const url = await request.url;
	console.log("incoming session:", url);

	const session = await request.ok(); // or await request.reject(404)

	// Use the standard W3C WebTransport API from here on
	handleSession(session);
}
```

`Server.bind` accepts the same `idleTimeout` and `keepAliveInterval` options, applied to every accepted session:

```ts
const server = Server.bind("[::]:4443", cert, key, { keepAliveInterval: 10_000 });
```

A client that takes longer than 30 seconds to complete its handshake is dropped. Set `handshakeTimeout` to change the limit in milliseconds, or 0 to remove it. Only time spent waiting in `accept()` counts, so a slow accept loop does not drop healthy clients.

### Selecting a subprotocol

`request.protocols` lists the subprotocols the client offered, in its order of preference, and is empty when it offered none. Pass one of them to `ok()` to select it, or omit it to select none:

```ts
const protocol = request.protocols.find((offered) => supported.has(offered));
if (!protocol) {
	await request.reject(400);
} else {
	const session = await request.ok({ protocol });
	console.log(session.protocol); // the selected protocol, on both peers
}
```

Selecting a protocol the client did not offer rejects and leaves the request pending, so you can still accept or reject it.

### Addresses

Addresses are `{ host, port }` objects. `host` is an IP address without brackets for IPv6. A dual-stack socket such as `[::]:4443` reports IPv4 peers as IPv4-mapped addresses like `::ffff:192.0.2.1`.

```ts
const server = Server.bind("127.0.0.1:0", cert, key);
console.log(server.localAddress); // { host: "127.0.0.1", port: 54321 }, with the port the system chose

const request = await server.accept();
console.log(request?.remoteAddress); // the client's address when the request arrived
```

`session.remoteAddress` is the peer's current address, which changes if the QUIC connection migrates. On a client it is `undefined` until `session.ready` resolves. `server.localAddress` stays readable after the server closes, as do `request.protocols` and `request.remoteAddress` after the request is accepted or rejected.

### Stopping the server

`server.close()` is synchronous and safe to call repeatedly. Pending and future
`accept()` calls resolve to `null`; sessions already accepted remain open until
they are closed separately.

## W3C WebTransport API

Once you have a `Session` (client or server-side), the API follows the [W3C WebTransport spec](https://www.w3.org/TR/webtransport/):

### Bidirectional streams

```ts
// Open a bidirectional stream
const stream = await session.createBidirectionalStream();
const writer = stream.writable.getWriter();
await writer.write(new Uint8Array([1, 2, 3]));
await writer.close();

// Accept incoming bidirectional streams
const reader = session.incomingBidirectionalStreams.getReader();
const { value: incoming } = await reader.read();
const data = await new Response(incoming.readable).arrayBuffer();
```

### Unidirectional streams

```ts
// Open a unidirectional stream
const writable = await session.createUnidirectionalStream();
const writer = writable.getWriter();
await writer.write(new TextEncoder().encode("hello"));
await writer.close();

// Accept incoming unidirectional streams
const reader = session.incomingUnidirectionalStreams.getReader();
const { value: readable } = await reader.read();
const text = await new Response(readable).text();
```

### Datagrams

```ts
// Send datagrams
const writer = session.datagrams.writable.getWriter();
await writer.write(new Uint8Array([0x01, 0x02]));

// Receive datagrams
const reader = session.datagrams.readable.getReader();
const { value: datagram } = await reader.read();
```

### Statistics

`session.reliability` is `"pending"` until ready, then `"supports-unreliable"` when the peer accepts datagrams, else `"reliable-only"`. `session.getStats()` reports the QUIC counters whose meaning matches the spec (`packetsSent`, `packetsLost`, `smoothedRtt`, `minRtt`, `estimatedSendRate`), stays readable after a graceful close, and rejects with `InvalidStateError` once the session failed (including a close while connecting). QUIC's received-packet and payload byte counts are omitted, since the backend only counts UDP datagrams and bytes.

```ts
const { smoothedRtt, packetsLost } = await session.getStats();
```

### Stream errors

A peer's RESET_STREAM errors the reader, and its STOP_SENDING rejects `writer.closed` with a `WebTransportError`. Both errors have `source: "stream"` and the peer's `streamErrorCode`, or `null` for an invalid code. A session failure errors its streams with `source: "session"`. Pass a `WebTransportError` to `abort()` or `cancel()` to send a code of your own.

```ts
import { WebTransportError } from "@moq/web-transport";

await writer.abort(new WebTransportError("cancelled", { streamErrorCode: 7 }));
```

### Releasing readers

Call `reader.cancel()` when you stop reading a receive stream. Cancellation is the
release boundary: it interrupts a pending `read()`, sends STOP_SENDING with the reason's
`streamErrorCode` (0 otherwise), and releases the native stream.

A pending `read()` keeps its stream alive until data, the stream's end, a session
close, or cancellation settles it. Garbage collection does not cancel an abandoned
reader with a pending read, so an abandoned reader keeps its stream open and the
peer never sees STOP_SENDING. This matches Web Streams, where an awaited `read()`
or `pipeTo()` must not fail because only its promise remains reachable.

### Closing

Always call `session.close()` when finished and await `session.closed`. The Node wrapper retains native Session handles while its close promise and incoming stream operations are pending. Garbage collecting the JavaScript Session does not close those handles, so it does not provide the Rust Session's final-handle cleanup contract.

`session.closed` resolves with the application code and reason after a local or peer close,
including nonzero application codes. An orderly HTTP/3 connection shutdown (H3_NO_ERROR)
without application details resolves with code 0 and an empty reason. A failed connection or an underlying connection
failure rejects it with a `WebTransportError` whose `source` is `"session"` and
`streamErrorCode` is `null`. `session.ready` rejects with the same error if connecting fails.
Backend teardown without an application `session.close()` also rejects `closed`.

```ts
// Close gracefully
session.close({ closeCode: 0, reason: "done" });

// Wait for the session to close
const info = await session.closed;
console.log(info.closeCode, info.reason);
```

## Runtime tests

From the repository root, install the Bun tooling and run:

```bash
nix develop --command bun install --frozen-lockfile
nix develop --command bun run --cwd js/web-transport test:runtime
```

This builds the native release artifact, runs the package prepack build to emit
JavaScript and declarations, and checks that the main package contains no native
binaries. It extracts the packed main and host platform packages side by side in
a temporary `node_modules` directory. The tests import the packaged entry point
under the Nix shell's Node runtime and exercise a local client/server connection,
uni/bi streams, datagrams, close information, and blocked readers waking on close.
One process must exit naturally after cleanup; another exits with native operations
still pending to exercise runtime teardown. A 30-second process deadline catches
leaked handles and reports the last completed phase. Temporary files and timed-out
process groups are removed; no registry publishing is needed. OpenSSL generates a
short-lived test certificate.

`bun run --cwd js/web-transport build` builds the native module and its JavaScript
wrapper. Packing or publishing runs `build:js` through `prepack`, so the package
exports JavaScript and declarations from `dist/` without requiring a TypeScript
loader in Node. Prebuilt native packages cover the `napi.targets` listed in
`package.json`; build other targets from source.

## License

MIT OR Apache-2.0

## Native crypto

The native library follows web-transport-quinn's TLS provider selection and supported
CPUs; see [its crypto section](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#crypto).
