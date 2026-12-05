# [S] Implement TypeScript 7.1's WebTransport members

## Goal

Consumers that type-check the published sources of @moq/web-transport and @moq/qmux pass with both TypeScript 7.0 and 7.1. In each package, `Session implements WebTransport` gains TypeScript 7.1's `reliability` and `getStats()`.

## Plan

TypeScript 7.1's DOM lib adds `reliability: WebTransportReliabilityMode` and `getStats(): Promise<WebTransportConnectionStats>`. Both packages' `Session` declare `implements WebTransport`, so 7.1 fails with TS2420. Reproduce with `typescript@7.1`, then confirm 7.0.2 still passes.

Settled in the 2026-12-04 import interview:

- Fix both packages, even though @moq/qmux is retiring into moq-dev/moq: it is the same break, and qmux stays published until then.
- @moq/web-transport: add `NapiSession::stats()` to web-transport-node, mapped from `web_transport_quinn::Session::stats()`. Map only the counters whose meaning matches the spec, such as packets sent, received, and lost, smoothed RTT, and estimated send rate. The spec's `bytesSent`/`bytesReceived` exclude framing and retransmissions, while quinn's UDP byte totals include them, so leave those fields out unless quinn exposes payload counts. `getStats()` returns the stats with `datagrams: {}` once ready, and rejects with `InvalidStateError` when the session failed or closed, as the spec's `getStats()` steps require.
- @moq/qmux: `getStats()` returns what the session knows, at least the spec's required `datagrams: {}`.
- `reliability` is `"pending"` until ready. @moq/web-transport then reports `"supports-unreliable"` when datagrams are available, else `"reliable-only"`. @moq/qmux always reports `"reliable-only"`: it runs over TCP or WebSocket, so even its DATAGRAM frames are delivered reliably.
- Declare local types for the reliability mode and stats rather than the DOM names, which TypeScript 7.0 lacks.
- Bump the packages' `typescript` devDependency to 7.1 (stable if released, else the RC), so CI type-checks the new members, and confirm 7.0.2 still passes once in the PR.

## Closes

- [#609](https://github.com/moq-dev/web-transport/issues/609) - Session implements TypeScript 7.1's WebTransport
