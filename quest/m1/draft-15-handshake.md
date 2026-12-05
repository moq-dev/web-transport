# [M] Speak the draft 15/16 WebTransport handshake

## Goal

A webtransport-go client completes a session with our Rust servers, and our Rust clients use the draft 15/16 handshake with servers that advertise it. Browsers and peers using today's handshake keep working. Non-goals: WebTransport flow-control capsules, draft 17's codepoint (`0x20b8933b`, with no known peer), and more than one session per connection.

## Plan

webtransport-go v0.12 and later implements draft 16, which shares draft 15's codepoints. Its client sends only `SETTINGS_WT_ENABLED` (`0x2c7cf000`) and the extended CONNECT `:protocol` `webtransport-h3`. Our `Settings::supports_webtransport()` recognizes neither, so it returns 0, and `ConnectRequest` decoding requires the literal `webtransport`. Rust clients already reach Go servers, which still send the draft-06 enable setting. MoQ's interop audit found the gap.

Settled in the 2026-12-04 import interview:

- Servers accept and advertise `SETTINGS_WT_ENABLED` and accept both `webtransport-h3` and `webtransport`. Check whether Safari also needs `SETTINGS_WT_MAX_SESSIONS` (`0x14e9cd29`); webtransport-go advertises it for Safari.
- Clients always send `SETTINGS_WT_ENABLED`. They send `webtransport-h3` only when the server's SETTINGS carried it, otherwise `webtransport`, so servers older than draft 15 keep working.
- The encoding and decoding live in web-transport-proto, but each backend's `Settings::accept` drops the peer's SETTINGS today (for example `rs/web-transport-quinn/src/settings.rs`), and `ConnectRequest` hard-codes `:protocol webtransport`. So every backend keeps the server's SETTINGS and passes the chosen token to the CONNECT encoder. Check the FFI, node, and WASM surfaces for anything else that hard-codes the old token or settings.
- Send no `SETTINGS_WT_INITIAL_MAX_*`: draft 15 §5.1 enables flow control only when both endpoints send a non-zero one, so leaving them out keeps it off.
- Verify with unit tests on SETTINGS and CONNECT bytes captured from webtransport-go, plus one recorded session against webtransport-go in both directions, listed in the PR's Validation. Don't add a Go toolchain or a Go test here; moq-dev/moq's interop suite runs the Go client against us.

## Closes

- [#605](https://github.com/moq-dev/web-transport/issues/605) - support the draft 15 handshake used by webtransport-go
