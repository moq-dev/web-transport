# Changelog

## [Unreleased]

## [0.10.0](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.9.0...web-transport-iroh-v0.10.0) - 2026-12-25

### Added

- bound server handshakes with a configurable deadline ([#715](https://github.com/moq-dev/web-transport/pull/715))
- bound the default connection receive window at 10 MB ([#714](https://github.com/moq-dev/web-transport/pull/714))

### Fixed

- tidy HTTP/3 session resource handling and release @moq/web-transport 0.2.1 ([#710](https://github.com/moq-dev/web-transport/pull/710))
- ship license files in published crates ([#690](https://github.com/moq-dev/web-transport/pull/690))
- preserve unsent bytes when cancelling Noq and Iroh writes ([#667](https://github.com/moq-dev/web-transport/pull/667))
- *(streams)* [**breaking**] distinguish peer stops and resets from clean finishes ([#645](https://github.com/moq-dev/web-transport/pull/645))

### Other

- *(release)* stop publishing qmux and fix the changelogs ([#720](https://github.com/moq-dev/web-transport/pull/720))
- *(iroh)* [**breaking**] select rind TLS provider ([#493](https://github.com/moq-dev/web-transport/pull/493))
- Document exported APIs and enforce coverage in Rust, TypeScript and Python ([#668](https://github.com/moq-dev/web-transport/pull/668))
- share WebTransport trait conformance across native backends ([#663](https://github.com/moq-dev/web-transport/pull/663))
- [**breaking**] move all stream acceptors to kio 0.7 ([#664](https://github.com/moq-dev/web-transport/pull/664))
- [**breaking**] trim public APIs and bound whole-stream reads ([#662](https://github.com/moq-dev/web-transport/pull/662))
- Print each error once along source chains ([#659](https://github.com/moq-dev/web-transport/pull/659))
- Negotiate the draft 15/16 WebTransport handshake ([#653](https://github.com/moq-dev/web-transport/pull/653))
- audit test coverage ([#582](https://github.com/moq-dev/web-transport/pull/582))
- audit the docs ([#581](https://github.com/moq-dev/web-transport/pull/581))
- audit the code ([#579](https://github.com/moq-dev/web-transport/pull/579))

### Changed

- The handshake deadline and 10 MB receive window listed above do not apply to this
  crate. Its README shows how to set both yourself.

- Move stream acceptance to kio 0.7. No caller changes are required.

- [**breaking**] Remove `UnexpectedEnd` arms on client, server, settings and connect
  errors. Pass a byte limit to `generic::RecvStream::read_all` and handle
  `generic::ReadAllError`.

- Capsule error messages include the underlying cause.
- [**breaking**] `SendStream::stopped()` now returns `StoppedError` on failure and
  `RecvStream::received_reset()` returns `ResetError`. Match `SessionError(err)` for
  session failures and `InvalidCode(raw)` for invalid peer codes. The receive
  stream trait's `closed()` now reports peer resets as read errors.

## [0.9.0](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.8.4...web-transport-iroh-v0.9.0) - 2026-11-23

### Added

- [**breaking**] preserve CONNECT response and rejection headers ([#499](https://github.com/moq-dev/web-transport/pull/499))

### Fixed

- *(node)* [**breaking**] reject session failures and unblock reader cancellation ([#486](https://github.com/moq-dev/web-transport/pull/486))

### Other

- Document package and backend selection ([#501](https://github.com/moq-dev/web-transport/pull/501))

## [0.8.4](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.8.3...web-transport-iroh-v0.8.4) - 2026-10-20

### Other

- *(deps)* update kio requirement from 0.5.4 to 0.6.2 in the cargo group across 1 directory ([#415](https://github.com/moq-dev/web-transport/pull/415))

## [0.8.3](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.8.2...web-transport-iroh-v0.8.3) - 2026-10-14

### Fixed

- *(iroh)* read a peer's close capsule out of its HTTP/3 DATA frames ([#419](https://github.com/moq-dev/web-transport/pull/419))

## [0.8.2](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.8.1...web-transport-iroh-v0.8.2) - 2026-10-06

### Fixed

- report 0 max datagram size without datagram support in quinn, noq, and iroh ([#416](https://github.com/moq-dev/web-transport/pull/416))

## [0.8.1](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.8.0...web-transport-iroh-v0.8.1) - 2026-10-02

### Fixed

- send raw QUIC stream codes as is in iroh and quinn ([#408](https://github.com/moq-dev/web-transport/pull/408))
- report a stream reset before its header as a reset ([#405](https://github.com/moq-dev/web-transport/pull/405))

## [0.7.0](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.6.0...web-transport-iroh-v0.7.0) - 2026-08-06

### Fixed

- [**breaking**] release accept and ez waker registrations when a caller gives up ([#353](https://github.com/moq-dev/web-transport/pull/353))

### Other

- collapse the four AcceptWaiters copies onto kio::Fan ([#359](https://github.com/moq-dev/web-transport/pull/359))
- finish the ez waiter conversion, and build the poll bridge on kio::Park ([#358](https://github.com/moq-dev/web-transport/pull/358))
- [**breaking**] drop the synthesized CONNECT request and response from raw QUIC sessions ([#326](https://github.com/moq-dev/web-transport/pull/326))
- Fix write_chunk truncation and lost accept wakers in iroh and quiche ([#349](https://github.com/moq-dev/web-transport/pull/349))

## [0.5.1](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.5.0...web-transport-iroh-v0.5.1) - 2026-05-24

### Other

- release ([#228](https://github.com/moq-dev/web-transport/pull/228))

## [0.5.0](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.4.0...web-transport-iroh-v0.5.0) - 2026-05-21

### Other

- update iroh and noq to 1.0-rc.0 ([#236](https://github.com/moq-dev/web-transport/pull/236))

## [0.3.0](https://github.com/moq-dev/web-transport/compare/web-transport-iroh-v0.2.2...web-transport-iroh-v0.3.0) - 2026-03-31

### Deps

- Update to iroh 0.97

### ⚙️ Miscellaneous Tasks

- Move web-transport-iroh into web-transport-rs repo ([#203](https://github.com/moq-dev/web-transport/pull/203))

## [0.2.2](https://github.com/n0-computer/web-transport-iroh/compare/v0.2.1..0.2.2) - 2026-03-09

### ⛰️  Features

- Re-export web-transport-proto as proto ([#1](https://github.com/n0-computer/web-transport-iroh/issues/1)) - ([e9471f5](https://github.com/n0-computer/web-transport-iroh/commit/e9471f545c7e5be196e1a38c6e4b747d132e1489))

### 🐛 Bug Fixes

- More Debug impls - ([4f423a7](https://github.com/n0-computer/web-transport-iroh/commit/4f423a70f70a4453da3a9f178904b807fb3ab730))

### ⚙️ Miscellaneous Tasks

- Prepare 0.2.2 release - ([ea3d5da](https://github.com/n0-computer/web-transport-iroh/commit/ea3d5daaf559a43c9a1540740f7a618ab9824773))

## [0.2.1](https://github.com/n0-computer/web-transport-iroh/compare/v0.2.0..v0.2.1) - 2026-02-13

### Deps

- Set correct minimal version of web-transport-trait - ([1262f9d](https://github.com/n0-computer/web-transport-iroh/commit/1262f9d4cb7855f31b50bbc59177479cab417986))

## [0.2.0](https://github.com/n0-computer/web-transport-iroh/compare/v0.1.1..v0.2.0) - 2026-02-13

### 🚜 Refactor

- Cleanup imports - ([a346c7c](https://github.com/n0-computer/web-transport-iroh/commit/a346c7c9fba1025a08dc3ca7c63c53c6feda5aad))
- Replace thiserror with n0-error - ([481aa52](https://github.com/n0-computer/web-transport-iroh/commit/481aa52c9438e93d73729a91045d93d13c5842f8))

### 📚 Documentation

- Improve docs - ([1acc639](https://github.com/n0-computer/web-transport-iroh/commit/1acc63952de247422a734b6a1a0e5a6902a076e9))

### ⚙️ Miscellaneous Tasks

- Move web-transport-iroh into repo, add basic CI - ([d177dba](https://github.com/n0-computer/web-transport-iroh/commit/d177dbae5025a378c62e9f4c0ea89810fd476238))
- Format - ([5ccf168](https://github.com/n0-computer/web-transport-iroh/commit/5ccf1686f43852843d4ca8ec69182cda9c4e7cc8))
- Clippy - ([fd04c55](https://github.com/n0-computer/web-transport-iroh/commit/fd04c5587500253cf8a74b26c3e234078b30d734))
- Align imports - ([51d4bb3](https://github.com/n0-computer/web-transport-iroh/commit/51d4bb3891d5ee830691af95ecb879218c2b35b3))
- Fixup license files - ([681733d](https://github.com/n0-computer/web-transport-iroh/commit/681733dccdcafc507f5f00004fdeb6f7e9087a61))
- Prepare 0.2.0 release and add changelog - ([5cff5ad](https://github.com/n0-computer/web-transport-iroh/commit/5cff5adcc10345041165bf2a87078635b4945a13))

### Deps

- Update to iroh 0.96 - ([e4e6bb5](https://github.com/n0-computer/web-transport-iroh/commit/e4e6bb500d6919805ac1db65b1432d23854ed6c6))
- Update web-transport-proto - ([b4e9ec2](https://github.com/n0-computer/web-transport-iroh/commit/b4e9ec2c941c79970e330025f2c70663afc595b5))

## [0.1.1] - 2026-01-06

### ⛰️  Features

- *(web-transport-iroh)* Add Client::connect_url - ([8d647c4](https://github.com/n0-computer/web-transport-iroh/commit/8d647c4d0d6592983fad4b8dc0647705d4d48758))
- Add web-transport-iroh crate - ([19613a9](https://github.com/n0-computer/web-transport-iroh/commit/19613a94b9b402f47c6b97538c2968181aa91097))
- Better rooms, among other things - ([106790a](https://github.com/n0-computer/web-transport-iroh/commit/106790a853229ca79ecebbe0dd486860547fafc3))

### 🐛 Bug Fixes

- Fix web-transport-iroh http3 protocol ([#21](https://github.com/n0-computer/web-transport-iroh/issues/21)) - ([4b7230e](https://github.com/n0-computer/web-transport-iroh/commit/4b7230e389e0a4baffe052df7b2611e3e1958260))

### 🚜 Refactor

- *(web-transport-iroh)* Remove unneeded h3 code - ([6b8505c](https://github.com/n0-computer/web-transport-iroh/commit/6b8505cf866097f4753ca8d1ae1b27520d4facc8))
- Support HTTP/3 and WebTransport in web-transport-iroh ([#20](https://github.com/n0-computer/web-transport-iroh/issues/20)) - ([1c02088](https://github.com/n0-computer/web-transport-iroh/commit/1c0208841b75378caf293f350ffb5204e3c60b49))

### ⚙️ Miscellaneous Tasks

- Release web-transport-iroh 0.1.1 - ([3c3c469](https://github.com/n0-computer/web-transport-iroh/commit/3c3c469bf65084b2cc656f0a5f44679aa94ad3d9))

### Deps

- Update web-transport, moq, hang - ([f6b29fb](https://github.com/n0-computer/web-transport-iroh/commit/f6b29fb2d59567d9f6054ccaa5699398ae3412e3))


