# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- [**breaking**] Replace `ALPNS` with `Version::ALL.iter().copied().map(Version::alpn)`.
  Use the session's stream handles instead of importing internal `StreamDir` or
  `StreamId`. Pass a byte limit to `read_all` and handle `web_transport_trait::ReadAllError`.

## [0.7.0](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.6...qmux-v0.7.0) - 2026-11-23

### Added

- [**breaking**] preserve CONNECT response and rejection headers ([#499](https://github.com/moq-dev/web-transport/pull/499))

### Fixed

- *(qmux)* credit receive data racing a discarded stream ([#566](https://github.com/moq-dev/web-transport/pull/566))
- *(qmux)* return connection credit for stopped receive streams ([#520](https://github.com/moq-dev/web-transport/pull/520))
- *(qmux)* bound initial stream-count transport parameters ([#483](https://github.com/moq-dev/web-transport/pull/483))
- *(qmux)* release retained socket stats at teardown ([#481](https://github.com/moq-dev/web-transport/pull/481))
- *(qmux)* bound WebSocket record advertisements ([#498](https://github.com/moq-dev/web-transport/pull/498))
- *(qmux)* reject send controls for unopened local streams ([#484](https://github.com/moq-dev/web-transport/pull/484))
- *(qmux)* enforce a shared handshake deadline ([#482](https://github.com/moq-dev/web-transport/pull/482))

### Other

- Fix stale comments and broken doc links ([#526](https://github.com/moq-dev/web-transport/pull/526))
- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))
- align current architecture and package maps ([#500](https://github.com/moq-dev/web-transport/pull/500))

## [0.6.6](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.5...qmux-v0.6.6) - 2026-10-23

### Fixed

- *(qmux)* serialize credit updates and accept stale limits ([#451](https://github.com/moq-dev/web-transport/pull/451))

## [0.6.5](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.4...qmux-v0.6.5) - 2026-10-22

### Fixed

- *(qmux)* release stream waiters at terminal teardown ([#437](https://github.com/moq-dev/web-transport/pull/437))

## [0.6.4](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.3...qmux-v0.6.4) - 2026-10-20

### Added

- report stream occupancy and remaining opening credit ([#440](https://github.com/moq-dev/web-transport/pull/440))

## [0.6.3](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.2...qmux-v0.6.3) - 2026-10-14

### Added

- *(qmux)* take a session config on every transport builder ([#426](https://github.com/moq-dev/web-transport/pull/426))

### Fixed

- *(qmux)* coalesce pending ping responses ([#422](https://github.com/moq-dev/web-transport/pull/422))

## [0.6.2](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.1...qmux-v0.6.2) - 2026-10-02

### Fixed

- *(qmux)* look up a receive stream once per inbound frame ([#406](https://github.com/moq-dev/web-transport/pull/406))

## [0.6.1](https://github.com/moq-dev/web-transport/compare/qmux-v0.6.0...qmux-v0.6.1) - 2026-09-27

### Fixed

- *(qmux)* keep the first close reason ([#399](https://github.com/moq-dev/web-transport/pull/399))
- *(qmux)* report a finished send stream as closed cleanly ([#402](https://github.com/moq-dev/web-transport/pull/402))

### Other

- *(deps)* bump the cargo group across 1 directory with 4 updates ([#400](https://github.com/moq-dev/web-transport/pull/400))
- *(qmux)* batch writer frames, flushing the transport once ([#397](https://github.com/moq-dev/web-transport/pull/397))

## [0.5.1](https://github.com/moq-dev/web-transport/compare/qmux-v0.5.0...qmux-v0.5.1) - 2026-08-20

### Added

- *(qmux)* report RTT and delivery rate from Session::stats() ([#380](https://github.com/moq-dev/web-transport/pull/380))

## [0.5.0](https://github.com/moq-dev/web-transport/compare/qmux-v0.4.1...qmux-v0.5.0) - 2026-08-06

### Fixed

- *(qmux)* size STREAM frames from the negotiated max_record_size ([#348](https://github.com/moq-dev/web-transport/pull/348))
- *(qmux)* queue inbound chunks so closed() can't clobber unread data ([#346](https://github.com/moq-dev/web-transport/pull/346))
- *(qmux)* only let a send restart the idle timer once per receive ([#341](https://github.com/moq-dev/web-transport/pull/341))

### Other

- *(qmux)* [**breaking**] keep transport types behind their module path ([#356](https://github.com/moq-dev/web-transport/pull/356))
- Add the sans-I/O poll surface, and implement it for quinn and quiche ([#350](https://github.com/moq-dev/web-transport/pull/350))

## [0.4.1](https://github.com/moq-dev/web-transport/compare/qmux-v0.4.0...qmux-v0.4.1) - 2026-07-16

### Added

- *(qmux)* add server-side Session.accept() (JS) ([#324](https://github.com/moq-dev/web-transport/pull/324))

### Fixed

- *(qmux)* make write_buf cancel safe so a dropped write can't lose bytes ([#323](https://github.com/moq-dev/web-transport/pull/323))

## [0.4.0](https://github.com/moq-dev/web-transport/compare/qmux-v0.3.1...qmux-v0.4.0) - 2026-07-15

### Added

- *(qmux)* add draft-ietf-quic-qmux-02 support ([#284](https://github.com/moq-dev/web-transport/pull/284))
- *(qmux)* transport backpressure via a shared-state writer task ([#277](https://github.com/moq-dev/web-transport/pull/277))
- *(qmux)* add datagram support (RFC 9221) ([#274](https://github.com/moq-dev/web-transport/pull/274))

### Fixed

- *(qmux)* enforce websocket record limits ([#317](https://github.com/moq-dev/web-transport/pull/317))
- *(qmux)* encode stream offsets ([#311](https://github.com/moq-dev/web-transport/pull/311))
- *(qmux)* honor RESET_STREAM final sizes ([#306](https://github.com/moq-dev/web-transport/pull/306))
- *(qmux)* reset idle timeout on send activity ([#303](https://github.com/moq-dev/web-transport/pull/303))
- *(qmux)* harden input validation ([#309](https://github.com/moq-dev/web-transport/pull/309))
- *(qmux)* drop empty non-FIN receive frames ([#304](https://github.com/moq-dev/web-transport/pull/304))
- *(qmux)* split APPLICATION_CLOSE (0x1d) from CONNECTION_CLOSE (0x1c) ([#292](https://github.com/moq-dev/web-transport/pull/292))
- *(qmux)* move idle timeout + keep-alive to a dedicated timer task ([#282](https://github.com/moq-dev/web-transport/pull/282))
- *(qmux)* tear down writer parked in an in-flight send() ([#281](https://github.com/moq-dev/web-transport/pull/281))
- *(qmux)* datagram protocol-violation close (JS) + seal proto enums, rename transport halves ([#280](https://github.com/moq-dev/web-transport/pull/280))
- *(qmux)* ignore post-terminal frames on retired recv streams ([#279](https://github.com/moq-dev/web-transport/pull/279))
- *(qmux)* harden inbound DATAGRAM frame-size validation ([#278](https://github.com/moq-dev/web-transport/pull/278))

### Other

- *(qmux)* add cross-language interop smoke ([#316](https://github.com/moq-dev/web-transport/pull/316))
- narrow qmux public API ([#313](https://github.com/moq-dev/web-transport/pull/313))
- *(qmux)* defer stream offset enforcement ([#310](https://github.com/moq-dev/web-transport/pull/310))

### Added

- *(qmux)* datagram support (RFC 9221) on QMux01: `send_datagram`/`recv_datagram`/`max_datagram_size` on `Session`, negotiated via the `max_datagram_frame_size` transport parameter and configured with `Config::max_datagram_frame_size` (enabled by default). Datagrams are unavailable on QMux00 and the legacy `webtransport` format.

### Changed

- *(qmux)* the `Session` now drives the transport's send and receive halves on separate tasks so a write stalled on transport backpressure no longer blocks reads (or control-frame processing). The writer task pulls the outbound queues in priority order — control ahead of datagrams ahead of bulk stream data (still scheduled by `sendOrder`) — sharing per-stream state with the reader through a lock rather than a bytes channel. `Session::send_datagram` sheds datagrams the moment the transport backs up (the writer stops draining the datagram lane), rather than buffering them behind a stalled socket where they'd arrive stale.
- *(qmux)* dropping the last `Session` clone now closes the connection promptly, tearing down the backend tasks and failing any in-flight stream `write`/`read` with `Error::Closed` (previously teardown waited for the transport to notice). Hold a `Session` clone for as long as you use its streams.
- *(qmux)* the session idle timeout is *deferred* while a write is wedged on transport backpressure: a stalled `send` proves the peer is still there (its receive window is full) but also blocks the keep-alive, so a healthy backpressured connection isn't mistaken for a dead one. The deferral is bounded to one extra idle window, so a peer that dies under backpressure is still reclaimed (rather than hanging until the transport's own, much longer, timeout).

### Breaking

- *(qmux)* the `Transport` trait now splits into `Writer` + `Reader` halves via `Transport::split`; `send`/`recv`/`close` moved onto those halves and `Writer::maintain` was added for timer-driven work (e.g. WebSocket keep-alive). Custom `Transport` implementations must adopt the new shape; the built-in TCP/TLS/Unix/WebSocket transports and `Session::connect`/`accept` are unaffected.
- *(qmux)* the wire-format `proto` module is now internal. Use the session and stream APIs instead of constructing or matching protocol frames directly.
- *(qmux)* `Version` and `KeepAlive` are now `#[non_exhaustive]`, and `StreamId` is now opaque with `StreamId::into_inner` for reading its encoded value. This prevents future protocol versions and configuration fields from causing incidental API breaks.

## [0.3.1](https://github.com/moq-dev/web-transport/compare/qmux-v0.2.0...qmux-v0.3.1) - 2026-06-25

### Added

- *(qmux)* resolve the application protocol during establishment so `Session::protocol` is a synchronous getter; fold establishment into async `connect`/`accept` and add `Config::handshake_timeout` ([#265](https://github.com/moq-dev/web-transport/pull/265))
- *(qmux)* mark `Config`, `Error`, and `Protocol` `#[non_exhaustive]`; replace the `tls` free functions with `tls::Client`/`tls::Server` builders ([#265](https://github.com/moq-dev/web-transport/pull/265))

## [0.2.0](https://github.com/moq-dev/web-transport/compare/qmux-v0.1.3...qmux-v0.2.0) - 2026-06-19

### Added

- *(qmux)* in-band protocol negotiation + Unix socket transport ([#259](https://github.com/moq-dev/web-transport/pull/259))

## [0.0.8](https://github.com/moq-dev/web-transport/compare/qmux-v0.0.7...qmux-v0.0.8) - 2026-05-24

### Other

- bump tokio-quiche, tokio-tungstenite, flume, rcgen, sha2 ([#240](https://github.com/moq-dev/web-transport/pull/240))

## [0.0.7](https://github.com/moq-dev/web-transport/compare/qmux-v0.0.6...qmux-v0.0.7) - 2026-05-21

### Other

- add Keepalive option for WebSocket transports ([#234](https://github.com/moq-dev/web-transport/pull/234))

## [0.0.6](https://github.com/moq-dev/web-transport/compare/qmux-v0.0.5...qmux-v0.0.6) - 2026-04-07

### Other

- Fix @moq/qmux publish and build scripts ([#207](https://github.com/moq-dev/web-transport/pull/207))
- Add NapiClient.disableVerify() and use NAPI tokio runtime ([#205](https://github.com/moq-dev/web-transport/pull/205))

## [0.0.4](https://github.com/moq-dev/web-transport/compare/qmux-v0.0.3...qmux-v0.0.4) - 2026-03-13

### Other

- Add qmux crate and deprecate web-transport-ws ([#191](https://github.com/moq-dev/web-transport/pull/191))
