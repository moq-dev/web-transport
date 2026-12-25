# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.11](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.10...web-transport-node-v0.0.11) - 2026-12-25

### Other

- *(node)* fix the flaky handshake timeout tests ([#727](https://github.com/moq-dev/web-transport/pull/727))

## [0.0.10](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.9...web-transport-node-v0.0.10) - 2026-12-25

### Added

- bound server handshakes with a configurable deadline ([#715](https://github.com/moq-dev/web-transport/pull/715))
- bound the default connection receive window at 10 MB ([#714](https://github.com/moq-dev/web-transport/pull/714))
- *(js)* expose server subprotocols and socket addresses ([#716](https://github.com/moq-dev/web-transport/pull/716))

### Fixed

- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))

### Other

- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- verify default server receive limits and close the epic ([#717](https://github.com/moq-dev/web-transport/pull/717))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- Print each error once along source chains ([#659](https://github.com/moq-dev/web-transport/pull/659))
- Implement TypeScript 7.1's WebTransport members ([#642](https://github.com/moq-dev/web-transport/pull/642))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))

### Changed

- [**breaking**] Rust callers must pass `Option<NapiAcceptOptions>` to `NapiRequest::ok`.
  JavaScript is unaffected.

- Servers now close a connection whose handshake takes more than 30 seconds of time
  spent in `Server::accept`. Change this with
  `handshake_timeout` in milliseconds, where 0 means no limit.

- Each connection now buffers at most 10 MB of unread stream data by default. Eight
  full unread streams stall every other stream in the session until the application
  reads or stops one. This limit is not configurable.

- Error messages include the full Rust source chain so nested causes remain visible.

## [0.0.9](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.8...web-transport-node-v0.0.9) - 2026-11-23

### Added

- *(quinn,noq)* verify system roots with the OS platform verifier ([#512](https://github.com/moq-dev/web-transport/pull/512))
- *(node)* expose idle timeout and keep-alive options ([#509](https://github.com/moq-dev/web-transport/pull/509))
- *(quinn)* [**breaking**] use rind through a provider-neutral QUIC adapter ([#488](https://github.com/moq-dev/web-transport/pull/488))

### Fixed

- *(node)* [**breaking**] reject session failures and unblock reader cancellation ([#486](https://github.com/moq-dev/web-transport/pull/486))
- *(quinn)* [**breaking**] close the connection when the final Session drops ([#480](https://github.com/moq-dev/web-transport/pull/480))

### Other

- audit dependencies ([#569](https://github.com/moq-dev/web-transport/pull/569))
- Fix Node server close with pending accepts ([#485](https://github.com/moq-dev/web-transport/pull/485))

## [0.0.8](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.7...web-transport-node-v0.0.8) - 2026-11-03

### Fixed

- *(web-transport)* report stream errors as WebTransportError in the Node polyfill ([#470](https://github.com/moq-dev/web-transport/pull/470))

## [0.0.6](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.5...web-transport-node-v0.0.6) - 2026-08-06

### Other

- [**breaking**] drop the synthesized CONNECT request and response from raw QUIC sessions ([#326](https://github.com/moq-dev/web-transport/pull/326))

## [0.0.5](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.4...web-transport-node-v0.0.5) - 2026-07-16

### Fixed

- *(node)* republish with napi-rs 3.10 ([#320](https://github.com/moq-dev/web-transport/pull/320))

### Fixed

- Require napi-rs 3.10.0 or newer to prevent cross-isolate `Buffer` drops from crashing Node.js and Deno processes ([#319](https://github.com/moq-dev/web-transport/issues/319))

## [0.0.4](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.3...web-transport-node-v0.0.4) - 2026-06-22

### Fixed

- Prevent use-after-free SIGSEGV on process exit ([#260](https://github.com/moq-dev/web-transport/pull/260))

## [0.0.3](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.2...web-transport-node-v0.0.3) - 2026-05-21

### Other

- Wire up W3C protocols option and protocol getter ([#233](https://github.com/moq-dev/web-transport/pull/233))

## [0.0.2](https://github.com/moq-dev/web-transport/compare/web-transport-node-v0.0.1...web-transport-node-v0.0.2) - 2026-04-07

### Other

- Hide NAPI bindings from @moq/web-transport public API ([#221](https://github.com/moq-dev/web-transport/pull/221))
