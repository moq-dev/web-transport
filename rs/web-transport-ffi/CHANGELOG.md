# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.1](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.4.0...web-transport-ffi-v0.4.1) - 2026-12-27

### Other

- update Cargo.lock dependencies

## [0.4.0](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.3.0...web-transport-ffi-v0.4.0) - 2026-12-25

### Added

- bound server handshakes with a configurable deadline ([#715](https://github.com/moq-dev/web-transport/pull/715))
- bound the default connection receive window at 10 MB ([#714](https://github.com/moq-dev/web-transport/pull/714))
- *(bindings)* [**breaking**] Default congestion control for Kotlin and Swift ([#665](https://github.com/moq-dev/web-transport/pull/665))

### Fixed

- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))
- *(quinn)* [**breaking**] build against rind 0.5 and rind-rustls 0.23.5 ([#611](https://github.com/moq-dev/web-transport/pull/611))

### Other

- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- Update UniFFI to 0.33 and sfv to 0.17 while keeping Android API 24 ([#698](https://github.com/moq-dev/web-transport/pull/698))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- Print each error once along source chains ([#659](https://github.com/moq-dev/web-transport/pull/659))
- Build Kotlin and Swift FFI release artifacts once ([#651](https://github.com/moq-dev/web-transport/pull/651))
- audit test coverage ([#582](https://github.com/moq-dev/web-transport/pull/582))
- audit the docs ([#581](https://github.com/moq-dev/web-transport/pull/581))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))
- audit dependencies ([#622](https://github.com/moq-dev/web-transport/pull/622))
- *(agents)* canonicalize AGENTS.md and deduplicate against quest context ([#586](https://github.com/moq-dev/web-transport/pull/586))

### Changed

- Servers now close a connection whose handshake takes more than 30 seconds of time
  spent in `Server::accept`. Change this with
  `handshake_timeout_secs`, where `None` means no limit and 0 is rejected.

- Each connection now buffers at most 10 MB of unread stream data by default. Eight
  full unread streams stall every other stream in the session until the application
  reads or stops one. This limit is not configurable.

- Cancelling `Server::accept` now stops it in Python and Kotlin. Swift
  [does not forward cancellation](https://github.com/moq-dev/web-transport/issues/718).

- [**breaking**] Rust callers should obtain sessions, requests and streams from client,
  server and session operations. Their constructors, `map_*_error` helpers and
  `WebTransportError::{invalid, protocol}` are internal. UniFFI is unchanged.

- Error messages include the full Rust source chain so nested causes remain visible.

## [0.3.0](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.2.2...web-transport-ffi-v0.3.0) - 2026-11-23

### Added

- [**breaking**] preserve CONNECT response and rejection headers ([#499](https://github.com/moq-dev/web-transport/pull/499))
- *(quinn)* [**breaking**] use rind through a provider-neutral QUIC adapter ([#488](https://github.com/moq-dev/web-transport/pull/488))

### Fixed

- *(kt)* ship R8 keep rules for JNA and the UniFFI bindings ([#524](https://github.com/moq-dev/web-transport/pull/524))
- *(ffi)* verify default clients with the OS platform verifier ([#511](https://github.com/moq-dev/web-transport/pull/511))
- *(quinn)* [**breaking**] close the connection when the final Session drops ([#480](https://github.com/moq-dev/web-transport/pull/480))
- *(native)* [**breaking**] bind default client sockets by address family ([#490](https://github.com/moq-dev/web-transport/pull/490))

### Other

- Fix stale comments and broken doc links ([#526](https://github.com/moq-dev/web-transport/pull/526))
- *(ffi)* share web-transport-quinn's Android verifier initializer ([#522](https://github.com/moq-dev/web-transport/pull/522))
- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))

## [0.2.2](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.2.1...web-transport-ffi-v0.2.2) - 2026-10-14

### Other

- import relevant MoQ agent guidance ([#423](https://github.com/moq-dev/web-transport/pull/423))

## [0.2.1](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.2.0...web-transport-ffi-v0.2.1) - 2026-09-27

### Other

- *(deps)* bump the cargo group across 1 directory with 4 updates ([#400](https://github.com/moq-dev/web-transport/pull/400))

## [0.1.2](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.1.1...web-transport-ffi-v0.1.2) - 2026-08-06

### Other

- updated the following local packages: web-transport-quinn

## [0.1.1](https://github.com/moq-dev/web-transport/compare/web-transport-ffi-v0.1.0...web-transport-ffi-v0.1.1) - 2026-05-24

### Other

- bump tokio-quiche, tokio-tungstenite, flume, rcgen, sha2 ([#240](https://github.com/moq-dev/web-transport/pull/240))
