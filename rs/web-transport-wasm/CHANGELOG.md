# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.0](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.9.1...web-transport-wasm-v0.10.0) - 2026-12-27

### Added

- *(wasm)* set waitUntilAvailable when opening streams ([#370](https://github.com/moq-dev/web-transport/pull/370))
- *(wasm)* fail with a clear error when web_sys_unstable_apis is unset ([#336](https://github.com/moq-dev/web-transport/pull/336))
- *(wasm)* advertise subprotocols for negotiation ([#253](https://github.com/moq-dev/web-transport/pull/253))

### Fixed

- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- *(wasm)* catch synchronous stream-open exceptions ([#459](https://github.com/moq-dev/web-transport/pull/459))
- *(wasm)* report None when no subprotocol was negotiated ([#381](https://github.com/moq-dev/web-transport/pull/381))
- *(wasm)* resubscribe to ready instead of waiting on closed ([#374](https://github.com/moq-dev/web-transport/pull/374))
- *(wasm)* set rustdocflags so cargo doc and doctests compile ([#373](https://github.com/moq-dev/web-transport/pull/373))
- *(wasm)* send datagrams via createWritable(), not deprecated .writable ([#315](https://github.com/moq-dev/web-transport/pull/315))

### Other

- release ([#722](https://github.com/moq-dev/web-transport/pull/722))
- release ([#711](https://github.com/moq-dev/web-transport/pull/711))
- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))
- audit dependencies ([#622](https://github.com/moq-dev/web-transport/pull/622))
- run no checks on pull requests ([#595](https://github.com/moq-dev/web-transport/pull/595))
- release ([#575](https://github.com/moq-dev/web-transport/pull/575))
- release ([#476](https://github.com/moq-dev/web-transport/pull/476))
- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))
- *(deps)* bump the cargo group across 1 directory with 3 updates ([#468](https://github.com/moq-dev/web-transport/pull/468))
- *(deps-dev)* bump the bun group across 1 directory with 4 updates ([#505](https://github.com/moq-dev/web-transport/pull/505))
- release ([#465](https://github.com/moq-dev/web-transport/pull/465))
- release ([#463](https://github.com/moq-dev/web-transport/pull/463))
- release ([#457](https://github.com/moq-dev/web-transport/pull/457))
- release ([#443](https://github.com/moq-dev/web-transport/pull/443))
- Run WASM browser regressions in Chromium CI ([#454](https://github.com/moq-dev/web-transport/pull/454))
- Terminate datagram sends on clean browser writer closure ([#449](https://github.com/moq-dev/web-transport/pull/449))
- release ([#430](https://github.com/moq-dev/web-transport/pull/430))
- release ([#418](https://github.com/moq-dev/web-transport/pull/418))
- release ([#411](https://github.com/moq-dev/web-transport/pull/411))
- release ([#404](https://github.com/moq-dev/web-transport/pull/404))
- release ([#363](https://github.com/moq-dev/web-transport/pull/363))
- [**breaking**] bump web-transport-trait to 0.5 and its implementors ([#401](https://github.com/moq-dev/web-transport/pull/401))
- Widen stream priority to i32, ranked onto quiche's urgency ([#390](https://github.com/moq-dev/web-transport/pull/390))
- bump crate versions by hand ([#384](https://github.com/moq-dev/web-transport/pull/384))
- *(wasm)* [**breaking**] implement the poll traits natively ([#369](https://github.com/moq-dev/web-transport/pull/369))
- *(web-transport-proto)* release v0.6.1 ([#327](https://github.com/moq-dev/web-transport/pull/327))
- release ([#276](https://github.com/moq-dev/web-transport/pull/276))
- release ([#254](https://github.com/moq-dev/web-transport/pull/254))
- release ([#208](https://github.com/moq-dev/web-transport/pull/208))
- Fix server certificate hash handling in web-transport-wasm ([#225](https://github.com/moq-dev/web-transport/pull/225))
- Split monorepo into rs/ and js/ top-level directories ([#202](https://github.com/moq-dev/web-transport/pull/202))

## [0.9.1](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.9.0...web-transport-wasm-v0.9.1) - 2026-12-27

### Other

- update Cargo.toml dependencies

## [0.9.0](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.10...web-transport-wasm-v0.9.0) - 2026-12-25

### Fixed

- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))

### Other

- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))
- audit dependencies ([#622](https://github.com/moq-dev/web-transport/pull/622))
- run no checks on pull requests ([#595](https://github.com/moq-dev/web-transport/pull/595))

### Changed

- [**breaking**] Pass a byte limit to `generic::RecvStream::read_all` and handle
  `generic::ReadAllError::{TooLong, Read}`.

## [0.8.10](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.9...web-transport-wasm-v0.8.10) - 2026-11-23

### Other

- update Cargo.toml dependencies

## [0.8.9](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.8...web-transport-wasm-v0.8.9) - 2026-11-23

### Other

- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))
- *(deps)* bump the cargo group across 1 directory with 3 updates ([#468](https://github.com/moq-dev/web-transport/pull/468))
- *(deps-dev)* bump the bun group across 1 directory with 4 updates ([#505](https://github.com/moq-dev/web-transport/pull/505))

## [0.8.8](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.7...web-transport-wasm-v0.8.8) - 2026-11-03

### Other

- update Cargo.toml dependencies

## [0.8.7](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.6...web-transport-wasm-v0.8.7) - 2026-10-24

### Other

- update Cargo.toml dependencies

## [0.8.6](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.5...web-transport-wasm-v0.8.6) - 2026-10-23

### Fixed

- *(wasm)* catch synchronous stream-open exceptions ([#459](https://github.com/moq-dev/web-transport/pull/459))

## [0.8.5](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.4...web-transport-wasm-v0.8.5) - 2026-10-22

### Other

- Run WASM browser regressions in Chromium CI ([#454](https://github.com/moq-dev/web-transport/pull/454))
- Terminate datagram sends on clean browser writer closure ([#449](https://github.com/moq-dev/web-transport/pull/449))

## [0.8.4](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.3...web-transport-wasm-v0.8.4) - 2026-10-20

### Other

- update Cargo.toml dependencies

## [0.8.3](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.2...web-transport-wasm-v0.8.3) - 2026-10-14

### Other

- update Cargo.toml dependencies

## [0.8.2](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.1...web-transport-wasm-v0.8.2) - 2026-10-06

### Other

- update Cargo.toml dependencies

## [0.8.1](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.8.0...web-transport-wasm-v0.8.1) - 2026-10-02

### Other

- update Cargo.toml dependencies

## [0.8.0](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.7.0...web-transport-wasm-v0.8.0) - 2026-09-27

### Other

- update Cargo.toml dependencies

## [0.6.0](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.10...web-transport-wasm-v0.6.0) - 2026-08-20

### Added

- *(wasm)* set waitUntilAvailable when opening streams ([#370](https://github.com/moq-dev/web-transport/pull/370))

### Fixed

- *(wasm)* report None when no subprotocol was negotiated ([#381](https://github.com/moq-dev/web-transport/pull/381))
- *(wasm)* resubscribe to ready instead of waiting on closed ([#374](https://github.com/moq-dev/web-transport/pull/374))
- *(wasm)* set rustdocflags so cargo doc and doctests compile ([#373](https://github.com/moq-dev/web-transport/pull/373))

### Other

- *(wasm)* [**breaking**] implement the poll traits natively ([#369](https://github.com/moq-dev/web-transport/pull/369))

## [0.5.10](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.9...web-transport-wasm-v0.5.10) - 2026-07-22

### Added

- *(wasm)* fail with a clear error when web_sys_unstable_apis is unset ([#336](https://github.com/moq-dev/web-transport/pull/336))

## [0.5.9](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.8...web-transport-wasm-v0.5.9) - 2026-07-15

### Fixed

- *(wasm)* send datagrams via createWritable(), not deprecated .writable ([#315](https://github.com/moq-dev/web-transport/pull/315))

## [0.5.8](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.7...web-transport-wasm-v0.5.8) - 2026-06-14

### Added

- *(wasm)* advertise subprotocols for negotiation ([#253](https://github.com/moq-dev/web-transport/pull/253))

## [0.5.7](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.6...web-transport-wasm-v0.5.7) - 2026-04-07

### Other

- Fix server certificate hash handling in web-transport-wasm ([#225](https://github.com/moq-dev/web-transport/pull/225))

## [0.5.6](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.5...web-transport-wasm-v0.5.6) - 2026-03-10

### Other

- Use WebTransportHash type instead of manual object construction ([#180](https://github.com/moq-dev/web-transport/pull/180))

## [0.5.5](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.4...web-transport-wasm-v0.5.5) - 2026-01-23

### Other

- Sub-protocol negotiation + breaking API changes ([#143](https://github.com/moq-dev/web-transport/pull/143))

## [0.5.4](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.3...web-transport-wasm-v0.5.4) - 2026-01-07

### Other

- Double check that read_buf is properly implemented. ([#137](https://github.com/moq-dev/web-transport/pull/137))
- Rename the repo into a new org. ([#132](https://github.com/moq-dev/web-transport/pull/132))

## [0.5.3](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.2...web-transport-wasm-v0.5.3) - 2025-10-17

### Other

- Change web-transport-trait::Session::closed() to return a Result ([#110](https://github.com/moq-dev/web-transport/pull/110))
- Use workspace dependencies. ([#108](https://github.com/moq-dev/web-transport/pull/108))
- Make traits compatible with WASM ([#107](https://github.com/moq-dev/web-transport/pull/107))
- Add impl Clone for Client ([#104](https://github.com/moq-dev/web-transport/pull/104))
- Check all feature combinations ([#102](https://github.com/moq-dev/web-transport/pull/102))

## [0.5.2](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.1...web-transport-wasm-v0.5.2) - 2025-09-03

### Other

- Rename the repo. ([#94](https://github.com/moq-dev/web-transport/pull/94))
- Add web-transport-trait and web-transport-ws ([#89](https://github.com/moq-dev/web-transport/pull/89))

## [0.5.1](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.5.0...web-transport-wasm-v0.5.1) - 2025-06-02

### Fixed

- fix connecting to ipv6 using quinn backend ([#82](https://github.com/moq-dev/web-transport/pull/82))

## [0.4.7](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.6...web-transport-wasm-v0.4.7) - 2025-05-21

### Other

- Add a required `url` to Session ([#75](https://github.com/moq-dev/web-transport/pull/75))

## [0.4.6](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.5...web-transport-wasm-v0.4.6) - 2025-05-15

### Other

- Add (generic) support for learning when a stream is closed. ([#73](https://github.com/moq-dev/web-transport/pull/73))

## [0.4.5](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.4...web-transport-wasm-v0.4.5) - 2025-03-26

### Other

- Fix typo in build.rs ([#62](https://github.com/moq-dev/web-transport/pull/62))

## [0.4.4](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.3...web-transport-wasm-v0.4.4) - 2025-01-26

### Other

- Revamp client/server building. ([#60](https://github.com/moq-dev/web-transport/pull/60))

## [0.4.3](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.2...web-transport-wasm-v0.4.3) - 2025-01-15

### Other

- Bump some deps. ([#55](https://github.com/moq-dev/web-transport/pull/55))
- Clippy fixes. ([#53](https://github.com/moq-dev/web-transport/pull/53))
- Move the ReadableStreams stuff to a new crate. ([#52](https://github.com/moq-dev/web-transport/pull/52))

## [0.4.2](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.1...web-transport-wasm-v0.4.2) - 2024-12-03

### Other

- Make a `Client` class to make configuration easier. ([#50](https://github.com/moq-dev/web-transport/pull/50))

## [0.4.1](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.4.0...web-transport-wasm-v0.4.1) - 2024-10-26

### Other

- Derive PartialEq for Session. ([#45](https://github.com/moq-dev/web-transport/pull/45))

## [0.3.2](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.3.1...web-transport-wasm-v0.3.2) - 2024-08-15

### Other
- Fix the WASM docs maybe? ([#36](https://github.com/moq-dev/web-transport/pull/36))

## [0.3.1](https://github.com/moq-dev/web-transport/compare/web-transport-wasm-v0.3.0...web-transport-wasm-v0.3.1) - 2024-08-15

### Other
- Some more documentation. ([#34](https://github.com/moq-dev/web-transport/pull/34))
