# [XS] Bound server handshakes and connection receive windows

## Goal

Both server handshake deadlines and finite default connection receive windows are landed, documented consistently across every Rust backend and language binding, verified together on default server configurations, and [#709](https://github.com/moq-dev/web-transport/issues/709) is closed.

## Plan

Decided 2026-12-24 (maintainer, `/quest-import` of [#709](https://github.com/moq-dev/web-transport/issues/709)):
- Split strategy: ✅ split [#709](https://github.com/moq-dev/web-transport/issues/709) into two independent `[M]` quests that run in parallel under this epic (handshake deadline and connection receive window), with this sized epic README owning `## Closes` once both children merge.
- Binding configuration surface: ✅ expose the handshake deadline as a setting in JS (`@moq/web-transport`), Python (`web-transport-rs`), Kotlin (`dev.moq:web-transport`), and Swift (`WebTransport`), while applying the connection receive window there as a default only, not a setting (rejected: exposing both, exposing neither).

Final verification once all child quests merge:
1. Confirm the README transport-limits documentation across `rs/web-transport-quinn`, `rs/web-transport-noq`, `rs/web-transport-quiche`, `rs/web-transport-iroh`, `rs/web-transport-ffi`, `js/web-transport`, `py/web-transport`, `kt/`, and `swift/` is coherent after both parallel PRs merge, removing any duplication or contradictory defaults.
2. Confirm a default-configured `web-transport-quinn`, `web-transport-noq`, `web-transport-node`, and `web-transport-ffi` server applies both the 30-second handshake deadline and the measured finite connection receive window without interfering with each other.
3. Run `just ci` and delete this epic README on merge to close [#709](https://github.com/moq-dev/web-transport/issues/709).

## Closes

- [#709](https://github.com/moq-dev/web-transport/issues/709)
