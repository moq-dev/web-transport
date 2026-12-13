# [M] Speak the draft 15/16 WebTransport handshake

## Goal

Our Rust servers accept the draft 15/16 handshake that webtransport-go's client sends, and our Rust clients use it with servers that advertise it and don't require the client's `reset_stream_at` transport parameter, such as webtransport-go's. Browsers and peers using today's handshake keep working. Draft 16 §3.1 has both endpoints send an empty QUIC `reset_stream_at` transport parameter, which none of quinn, noq, or quiche implements ([quinn-rs/quinn#2676](https://github.com/quinn-rs/quinn/issues/2676)). The maintainer dropped that work on 2026-12-04, so Go clients against Rust servers, and Rust clients against servers that enforce the client's parameter, stay unsupported. Non-goals: WebTransport flow-control capsules, draft 17's codepoint (`0x20b8933b`, with no known peer), and more than one session per connection.

## Plan

webtransport-go v0.12 and later implements draft 16, which shares draft 15's codepoints. Its client sends only `SETTINGS_WT_ENABLED` (`0x2c7cf000`) and the extended CONNECT `:protocol` `webtransport-h3`. Our `Settings::supports_webtransport()` recognizes neither, so it returns 0, and `ConnectRequest` decoding requires the literal `webtransport`. Rust clients already reach Go servers, which still send the draft-06 enable setting. MoQ's interop audit found the gap.

Settled in the 2026-12-04 import interview:

- Servers accept and advertise `SETTINGS_WT_ENABLED` and accept both `webtransport-h3` and `webtransport`. Check whether Safari also needs `SETTINGS_WT_MAX_SESSIONS` (`0x14e9cd29`); webtransport-go advertises it for Safari.
- Clients always send `SETTINGS_WT_ENABLED`. They send `webtransport-h3` only when the server's `SETTINGS_WT_ENABLED` is 1, otherwise (0 or absent) `webtransport`, so servers older than draft 15 keep working. Following draft 16, a value above 1 is an `H3_SETTINGS_ERROR`.
- The encoding and decoding live in web-transport-proto, but each backend's `Settings::accept` drops the peer's SETTINGS today (for example `rs/web-transport-quinn/src/settings.rs`), and `ConnectRequest` hard-codes `:protocol webtransport`. So every backend keeps the server's SETTINGS and passes the chosen token to the CONNECT encoder. Check the FFI, node, and WASM surfaces for anything else that hard-codes the old token or settings.
- Send no `SETTINGS_WT_INITIAL_MAX_*`: draft 15 §5.1 enables flow control only when both endpoints send a non-zero one, so leaving them out keeps it off.
- Verify with unit tests on SETTINGS and CONNECT bytes captured from webtransport-go, plus one recorded session of a Rust client against a webtransport-go server using `webtransport-h3`, listed in the PR's Validation. webtransport-go's server checks only its own `reset_stream_at` setting, so that direction works; a Go client against a Rust server still fails on `reset_stream_at`; say so when closing #605. Don't add a Go toolchain or a Go test here; moq-dev/moq's interop suite runs the Go client against us.

## Closes

- [#605](https://github.com/moq-dev/web-transport/issues/605) - support the draft 15 handshake used by webtransport-go
