# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.9.0...web-transport-quiche-v0.10.0) - 2026-12-25

### Added

- bound server handshakes with a configurable deadline ([#715](https://github.com/moq-dev/web-transport/pull/715))
- bound the default connection receive window at 10 MB ([#714](https://github.com/moq-dev/web-transport/pull/714))

### Fixed

- tidy HTTP/3 session resource handling and release @moq/web-transport 0.2.1 ([#710](https://github.com/moq-dev/web-transport/pull/710))
- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- *(quiche)* wake blocked writers when connection credit returns ([#649](https://github.com/moq-dev/web-transport/pull/649))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))
- *(quiche)* [**breaking**] surface listener failures from server accept ([#646](https://github.com/moq-dev/web-transport/pull/646))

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
  `with_handshake_timeout`, where `None` means no limit.

- The 10 MB receive window listed above does not apply to this crate, which already
  limits unread data. Only its README changed.

- [**breaking**] The `kio` re-export now uses 0.7. Pass
  `web_transport_quiche::kio::Waiter` to `ez` poll methods, including
  `Connection::poll_accept_uni` and `poll_accept_bi`, or upgrade your direct
  `kio` dependency to 0.7.

- [**breaking**] Remove metrics parameters from `Server` and `ez::Server`, and configure
  metrics on the builder. Import TLS types from `ez` directly. Use `h3::Request`
  for handshakes instead of `h3::Settings`, `Connected` or `Connecting` methods.
  Use connection accept methods instead of `SessionAccept` and inherent `stats()`
  for concrete stats. Drop `UnexpectedEnd` on settings and connect errors and
  `ServerError::Io`. Handle `web_transport_trait::ReadAllError` from
  `RecvStream::read_all(max)`. Excess data now returns `TooLong` after one extra byte.

- Contextual errors now display only their own message. Follow `Error::source()`
  to include the cause once in a full report. Async I/O errors retain the typed
  stream error and peer close details.

## [0.9.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.8.4...web-transport-quiche-v0.9.0) - 2026-11-23

### Added

- [**breaking**] preserve CONNECT response and rejection headers ([#499](https://github.com/moq-dev/web-transport/pull/499))

### Fixed

- *(node)* [**breaking**] reject session failures and unblock reader cancellation ([#486](https://github.com/moq-dev/web-transport/pull/486))
- *(ci)* build and test on the Ubuntu 26.04 runner and quiche 0.30.1 ([#510](https://github.com/moq-dev/web-transport/pull/510))
- *(native)* [**breaking**] bind default client sockets by address family ([#490](https://github.com/moq-dev/web-transport/pull/490))

### Other

- audit dependencies ([#569](https://github.com/moq-dev/web-transport/pull/569))
- *(deps)* [**breaking**] bump tokio-quiche to 0.23 and rind to 0.3.2 ([#558](https://github.com/moq-dev/web-transport/pull/558))
- A finished quiche read sometimes still holds its waker ([#567](https://github.com/moq-dev/web-transport/pull/567))
- Fix stale comments and broken doc links ([#526](https://github.com/moq-dev/web-transport/pull/526))
- finish the Quiche lifecycle epic ([#515](https://github.com/moq-dev/web-transport/pull/515))
- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))
- align current architecture and package maps ([#500](https://github.com/moq-dev/web-transport/pull/500))
- *(deps)* bump the cargo group across 1 directory with 3 updates ([#468](https://github.com/moq-dev/web-transport/pull/468))
- *(quiche)* audit connection send-rate estimates ([#503](https://github.com/moq-dev/web-transport/pull/503))
- Treat retired-stream notifications as harmless ([#479](https://github.com/moq-dev/web-transport/pull/479))

## [0.8.4](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.8.3...web-transport-quiche-v0.8.4) - 2026-11-03

### Fixed

- *(proto)* redact credentials from ConnectRequest's Debug output ([#475](https://github.com/moq-dev/web-transport/pull/475))

## [0.8.3](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.8.2...web-transport-quiche-v0.8.3) - 2026-10-22

### Other

- Test Quiche pre-accept stream retirement deterministically ([#450](https://github.com/moq-dev/web-transport/pull/450))
- Release Quiche capsule reader on final session drop ([#445](https://github.com/moq-dev/web-transport/pull/445))

## [0.8.2](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.8.1...web-transport-quiche-v0.8.2) - 2026-10-20

### Other

- *(deps)* update kio requirement from 0.5.4 to 0.6.2 in the cargo group across 1 directory ([#415](https://github.com/moq-dev/web-transport/pull/415))

## [0.8.1](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.8.0...web-transport-quiche-v0.8.1) - 2026-09-27

### Other

- *(deps)* bump the cargo group across 1 directory with 4 updates ([#400](https://github.com/moq-dev/web-transport/pull/400))

## [0.7.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.6.0...web-transport-quiche-v0.7.0) - 2026-08-20

### Fixed

- *(quiche)* keep per-stream teardown out of the connection ([#379](https://github.com/moq-dev/web-transport/pull/379))
- *(quiche)* [**breaking**] make set_priority higher-first across the crate ([#367](https://github.com/moq-dev/web-transport/pull/367))

### Other

- *(quiche)* [**breaking**] move the priority inversion into ez ([#372](https://github.com/moq-dev/web-transport/pull/372))

## [0.6.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.5.1...web-transport-quiche-v0.6.0) - 2026-08-06

### Fixed

- [**breaking**] release accept and ez waker registrations when a caller gives up ([#353](https://github.com/moq-dev/web-transport/pull/353))

### Other

- collapse the four AcceptWaiters copies onto kio::Fan ([#359](https://github.com/moq-dev/web-transport/pull/359))
- finish the ez waiter conversion, and build the poll bridge on kio::Park ([#358](https://github.com/moq-dev/web-transport/pull/358))
- [**breaking**] drop the synthesized CONNECT request and response from raw QUIC sessions ([#326](https://github.com/moq-dev/web-transport/pull/326))
- Add the sans-I/O poll surface, and implement it for quinn and quiche ([#350](https://github.com/moq-dev/web-transport/pull/350))
- Fix write_chunk truncation and lost accept wakers in iroh and quiche ([#349](https://github.com/moq-dev/web-transport/pull/349))

## [0.5.1](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.5.0...web-transport-quiche-v0.5.1) - 2026-07-22

### Other

- Expose qlog configuration, and fix the quinn server's transport config ([#334](https://github.com/moq-dev/web-transport/pull/334))

## [0.5.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.4.3...web-transport-quiche-v0.5.0) - 2026-07-16

### Added

- *(quiche)* add keep-alive, GSO opt-out, and dial/SNI split ([#321](https://github.com/moq-dev/web-transport/pull/321))
- *(quiche)* [**breaking**] add mTLS client auth and TLS server name control ([#325](https://github.com/moq-dev/web-transport/pull/325))

### Fixed

- *(quiche)* drop ClientBuilder::with_metrics, which silently ignored its argument ([#322](https://github.com/moq-dev/web-transport/pull/322))

## [0.4.3](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.4.2...web-transport-quiche-v0.4.3) - 2026-07-15

### Fixed

- *(quiche)* wait for driver before reporting closed ([#308](https://github.com/moq-dev/web-transport/pull/308))
- fix quiche async write shutdown ([#305](https://github.com/moq-dev/web-transport/pull/305))

### Other

- *(deps)* bump the cargo group with 3 updates ([#270](https://github.com/moq-dev/web-transport/pull/270))

## [0.4.2](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.4.1...web-transport-quiche-v0.4.2) - 2026-06-24

### Added

- *(quiche)* live stats, server cert verification, and Linux client GSO ([#261](https://github.com/moq-dev/web-transport/pull/261))

## [0.4.1](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.4.0...web-transport-quiche-v0.4.1) - 2026-06-11

### Fixed

- *(quiche)* don't tear down the connection when resetting a closed stream ([#252](https://github.com/moq-dev/web-transport/pull/252))

### Other

- Add datagram support to quiche connection ([#231](https://github.com/moq-dev/web-transport/pull/231))

## [0.4.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.3.1...web-transport-quiche-v0.4.0) - 2026-05-24

### Other

- bump tokio-quiche, tokio-tungstenite, flume, rcgen, sha2 ([#240](https://github.com/moq-dev/web-transport/pull/240))

## [0.3.1](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.3.0...web-transport-quiche-v0.3.1) - 2026-04-07

### Other

- Expose conn() by reference and fix Python bindings ([#227](https://github.com/moq-dev/web-transport/pull/227))
- Add NapiClient.disableVerify() and use NAPI tokio runtime ([#205](https://github.com/moq-dev/web-transport/pull/205))

## [0.3.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.2.3...web-transport-quiche-v0.3.0) - 2026-03-13

### Other

- Add Connecting type to web-transport-quiche ([#193](https://github.com/moq-dev/web-transport/pull/193))

## [0.2.3](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.2.2...web-transport-quiche-v0.2.3) - 2026-03-11

### Other

- updated the following local packages: web-transport-proto

## [0.2.2](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.2.1...web-transport-quiche-v0.2.2) - 2026-03-10

### Other

- Update README.md

## [0.2.0](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.1.0...web-transport-quiche-v0.2.0) - 2026-02-11

### Other

- Fix a panic caused by longer error codes. ([#160](https://github.com/moq-dev/web-transport/pull/160))
- Async accept ([#159](https://github.com/moq-dev/web-transport/pull/159))

## [0.0.6](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.0.5...web-transport-quiche-v0.0.6) - 2026-02-10

### Other

- Add Incoming struct to inspect connections before accepting ([#155](https://github.com/moq-dev/web-transport/pull/155))
- Fix capsule protocol handling ([#152](https://github.com/moq-dev/web-transport/pull/152))
- Fix stream capacity tracking panic ([#153](https://github.com/moq-dev/web-transport/pull/153))

## [0.0.5](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.0.4...web-transport-quiche-v0.0.5) - 2026-02-07

### Other

- Add `protocol()` to web-transport-trait ([#149](https://github.com/moq-dev/web-transport/pull/149))

## [0.0.4](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.0.3...web-transport-quiche-v0.0.4) - 2026-02-07

### Other

- Add a helper to set up quiche certs. ([#147](https://github.com/moq-dev/web-transport/pull/147))

## [0.0.3](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.0.2...web-transport-quiche-v0.0.3) - 2026-01-23

### Other

- Sub-protocol negotiation + breaking API changes ([#143](https://github.com/moq-dev/web-transport/pull/143))

## [0.0.2](https://github.com/moq-dev/web-transport/compare/web-transport-quiche-v0.0.1...web-transport-quiche-v0.0.2) - 2026-01-07

### Other

- Double check that read_buf is properly implemented. ([#137](https://github.com/moq-dev/web-transport/pull/137))
- Rename the repo into a new org. ([#132](https://github.com/moq-dev/web-transport/pull/132))
- release ([#119](https://github.com/moq-dev/web-transport/pull/119))

## [0.0.1](https://github.com/moq-dev/web-transport/releases/tag/web-transport-quiche-v0.0.1) - 2025-11-14

### Other

- Avoid some spurious semver changes and bump the rest ([#121](https://github.com/moq-dev/web-transport/pull/121))
- Fix a rare race when accepting a stream. ([#120](https://github.com/moq-dev/web-transport/pull/120))
- Initial web-transport-quiche support ([#118](https://github.com/moq-dev/web-transport/pull/118))
