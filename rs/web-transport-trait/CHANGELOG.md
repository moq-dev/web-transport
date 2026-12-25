# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.0](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.5.3...web-transport-trait-v0.6.0) - 2026-12-25

### Fixed

- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))

### Other

- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- share WebTransport trait conformance across native backends ([#663](https://github.com/moq-dev/web-transport/pull/663))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))

### Changed

- [**breaking**] Call `RecvStream::read_all(max)` with a byte limit. Handle
  `ReadAllError::TooLong` after one excess byte or `ReadAllError::Read(err)`
  for transport failures. An exact fit waits for FIN.

## [0.5.3](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.5.2...web-transport-trait-v0.5.3) - 2026-11-23

### Other

- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))
- align current architecture and package maps ([#500](https://github.com/moq-dev/web-transport/pull/500))

## [0.5.2](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.5.1...web-transport-trait-v0.5.2) - 2026-10-22

### Other

- Make safe receive defaults sound ([#444](https://github.com/moq-dev/web-transport/pull/444))

## [0.5.1](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.5.0...web-transport-trait-v0.5.1) - 2026-10-20

### Added

- report stream occupancy and remaining opening credit ([#440](https://github.com/moq-dev/web-transport/pull/440))

## [0.4.0](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.7...web-transport-trait-v0.4.0) - 2026-08-06

### Other

- [**breaking**] drop the synthesized CONNECT request and response from raw QUIC sessions ([#326](https://github.com/moq-dev/web-transport/pull/326))
- Restore Error send and sync bounds ([#357](https://github.com/moq-dev/web-transport/pull/357))
- Add the sans-I/O poll surface, and implement it for quinn and quiche ([#350](https://github.com/moq-dev/web-transport/pull/350))
- Fix write_chunk truncation and lost accept wakers in iroh and quiche ([#349](https://github.com/moq-dev/web-transport/pull/349))

## [0.3.7](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.6...web-transport-trait-v0.3.7) - 2026-07-16

### Fixed

- *(qmux)* make write_buf cancel safe so a dropped write can't lose bytes ([#323](https://github.com/moq-dev/web-transport/pull/323))

## [0.3.6](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.5...web-transport-trait-v0.3.6) - 2026-06-11

### Added

- *(qmux)* honor per-stream send priority (sendOrder) ([#246](https://github.com/moq-dev/web-transport/pull/246))

## [0.3.5](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.4...web-transport-trait-v0.3.5) - 2026-05-21

### Other

- add Keepalive option for WebSocket transports ([#234](https://github.com/moq-dev/web-transport/pull/234))

## [0.3.4](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.3...web-transport-trait-v0.3.4) - 2026-03-11

### Other

- Add web-transport-noq crate ([#187](https://github.com/moq-dev/web-transport/pull/187))

## [0.3.3](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.2...web-transport-trait-v0.3.3) - 2026-02-13

### Other

- Add Stats to the trait ([#165](https://github.com/moq-dev/web-transport/pull/165))

## [0.3.2](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.1...web-transport-trait-v0.3.2) - 2026-02-07

### Other

- Add `protocol()` to web-transport-trait ([#149](https://github.com/moq-dev/web-transport/pull/149))

## [0.3.1](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.3.0...web-transport-trait-v0.3.1) - 2026-01-07

### Other

- Double check that read_buf is properly implemented. ([#137](https://github.com/moq-dev/web-transport/pull/137))
- Rename the repo into a new org. ([#132](https://github.com/moq-dev/web-transport/pull/132))

## [0.2.0](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.1.1...web-transport-trait-v0.2.0) - 2025-10-17

### Other

- Change web-transport-trait::Session::closed() to return a Result ([#110](https://github.com/moq-dev/web-transport/pull/110))
- Make traits compatible with WASM ([#107](https://github.com/moq-dev/web-transport/pull/107))
- Fix default read_chunk() implementation ([#105](https://github.com/moq-dev/web-transport/pull/105))

## [0.1.1](https://github.com/moq-dev/web-transport/compare/web-transport-trait-v0.1.0...web-transport-trait-v0.1.1) - 2025-09-03

### Other

- Rename the repo. ([#94](https://github.com/moq-dev/web-transport/pull/94))
