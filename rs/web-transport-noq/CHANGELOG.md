# Changelog

## [Unreleased]

## [0.6.0](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.5.0...web-transport-noq-v0.6.0) - 2026-12-25

### Added

- bound server handshakes with a configurable deadline ([#715](https://github.com/moq-dev/web-transport/pull/715))
- bound the default connection receive window at 10 MB ([#714](https://github.com/moq-dev/web-transport/pull/714))
- *(noq)* [**breaking**] run web-transport-noq on rind ([#492](https://github.com/moq-dev/web-transport/pull/492))

### Fixed

- tidy HTTP/3 session resource handling and release @moq/web-transport 0.2.1 ([#710](https://github.com/moq-dev/web-transport/pull/710))
- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- preserve unsent bytes when cancelling Noq and Iroh writes ([#667](https://github.com/moq-dev/web-transport/pull/667))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))
- *(nix)* make just ci pass on macOS hosts ([#619](https://github.com/moq-dev/web-transport/pull/619))

### Other

- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- share WebTransport trait conformance across native backends ([#663](https://github.com/moq-dev/web-transport/pull/663))
- [**breaking**] move all stream acceptors to kio 0.7 ([#664](https://github.com/moq-dev/web-transport/pull/664))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- Print each error once along source chains ([#659](https://github.com/moq-dev/web-transport/pull/659))
- Negotiate the draft 15/16 WebTransport handshake ([#653](https://github.com/moq-dev/web-transport/pull/653))
- Decide the browser demo's fate ([#644](https://github.com/moq-dev/web-transport/pull/644))
- audit test coverage ([#582](https://github.com/moq-dev/web-transport/pull/582))
- audit the docs ([#581](https://github.com/moq-dev/web-transport/pull/581))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))

### Changed

- Servers now close a connection whose handshake takes more than 30 seconds of time
  spent in `Server::accept`. Change this with
  `with_handshake_timeout`, where `None` means no limit. `accept` now panics when it
  detects no async runtime.

- Each connection now buffers at most 10 MB of unread stream data by default. Eight
  full unread streams stall every other stream in the session until the application
  reads or stops one. To change it, edit `default_transport_config()` and pass it to
  `with_transport_config`. A config you already pass keeps its own window.

- `ServerBuilder::with_congestion_control` was ignored and now takes effect.

- Move stream acceptance to kio 0.7. No caller changes are required.

- [**breaking**] Deref `Request` to access `ConnectRequest` instead of calling `connect()`.
  Use session accept methods instead of `SessionAccept`, import `kio` directly,
  and use the client builder instead of naming `NoCertificateVerification`.
  Drop matches for `UnexpectedEnd` and `ReadError` on client, server, settings and
  connect errors, and for `WriteError` on all but connect errors.
  Call inherent `stats()` for concrete stats. Pass a byte limit to
  `generic::RecvStream::read_all` and handle `generic::ReadAllError`.

- Contextual errors now display only their own message. Follow `Error::source()`
  to include the cause once in a full report.
- [**breaking**] `SendStream::stopped()` now returns `StoppedError` on failure and
  `RecvStream::received_reset()` returns `ResetError`. Match `SessionError(err)` for
  session failures and `InvalidCode(raw)` for invalid peer codes. The receive
  stream trait's `closed()` now reports peer resets as read errors.

## [0.5.0](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.5...web-transport-noq-v0.5.0) - 2026-11-23

### Added

- *(quinn,noq)* verify system roots with the OS platform verifier ([#512](https://github.com/moq-dev/web-transport/pull/512))
- [**breaking**] preserve CONNECT response and rejection headers ([#499](https://github.com/moq-dev/web-transport/pull/499))

### Fixed

- *(node)* [**breaking**] reject session failures and unblock reader cancellation ([#486](https://github.com/moq-dev/web-transport/pull/486))
- *(native)* [**breaking**] bind default client sockets by address family ([#490](https://github.com/moq-dev/web-transport/pull/490))

### Other

- audit dependencies ([#569](https://github.com/moq-dev/web-transport/pull/569))
- *(ffi)* share web-transport-quinn's Android verifier initializer ([#522](https://github.com/moq-dev/web-transport/pull/522))
- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))

## [0.4.5](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.4...web-transport-noq-v0.4.5) - 2026-11-03

### Fixed

- *(proto)* redact credentials from ConnectRequest's Debug output ([#475](https://github.com/moq-dev/web-transport/pull/475))

## [0.4.4](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.3...web-transport-noq-v0.4.4) - 2026-10-22

### Other

- Close Noq connections when graceful close is cancelled ([#453](https://github.com/moq-dev/web-transport/pull/453))
- Close Noq transports on final Session drop ([#446](https://github.com/moq-dev/web-transport/pull/446))

## [0.4.3](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.2...web-transport-noq-v0.4.3) - 2026-10-20

### Other

- *(deps)* update kio requirement from 0.5.4 to 0.6.2 in the cargo group across 1 directory ([#415](https://github.com/moq-dev/web-transport/pull/415))

## [0.4.2](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.1...web-transport-noq-v0.4.2) - 2026-10-06

### Fixed

- report 0 max datagram size without datagram support in quinn, noq, and iroh ([#416](https://github.com/moq-dev/web-transport/pull/416))

## [0.4.1](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.4.0...web-transport-noq-v0.4.1) - 2026-10-02

### Fixed

- report a stream reset before its header as a reset ([#405](https://github.com/moq-dev/web-transport/pull/405))

## [0.3.0](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.2.1...web-transport-noq-v0.3.0) - 2026-08-06

### Fixed

- [**breaking**] release accept and ez waker registrations when a caller gives up ([#353](https://github.com/moq-dev/web-transport/pull/353))

### Other

- collapse the four AcceptWaiters copies onto kio::Fan ([#359](https://github.com/moq-dev/web-transport/pull/359))
- finish the ez waiter conversion, and build the poll bridge on kio::Park ([#358](https://github.com/moq-dev/web-transport/pull/358))
- [**breaking**] drop the synthesized CONNECT request and response from raw QUIC sessions ([#326](https://github.com/moq-dev/web-transport/pull/326))

## [0.2.1](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.2.0...web-transport-noq-v0.2.1) - 2026-07-22

### Other

- Expose qlog configuration, and fix the quinn server's transport config ([#334](https://github.com/moq-dev/web-transport/pull/334))

## [0.1.1](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.1.0...web-transport-noq-v0.1.1) - 2026-05-24

### Other

- release ([#228](https://github.com/moq-dev/web-transport/pull/228))

## [0.1.0](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.0.4...web-transport-noq-v0.1.0) - 2026-05-21

### Other

- update iroh and noq to 1.0-rc.0 ([#236](https://github.com/moq-dev/web-transport/pull/236))
- update to iroh 0.98 and noq 0.18 ([#230](https://github.com/moq-dev/web-transport/pull/230))

## [0.0.4](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.0.3...web-transport-noq-v0.0.4) - 2026-04-07

### Other

- Expose conn() by reference and fix Python bindings ([#227](https://github.com/moq-dev/web-transport/pull/227))

## [0.0.2](https://github.com/moq-dev/web-transport/compare/web-transport-noq-v0.0.1...web-transport-noq-v0.0.2) - 2026-03-11

### Other

- Fix typos and bump to v0.0.2 ([#188](https://github.com/moq-dev/web-transport/pull/188))

## [0.0.1] - 2026-03-11
- Initial fork from web-transport-quinn, targeting the Noq QUIC implementation.
