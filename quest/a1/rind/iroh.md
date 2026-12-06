# [S] Run iroh on rind

## Goal

web-transport-iroh compiles no ring or aws-lc-rs in what ships: iroh runs with `default-features = false` and rind-rustls's provider, and the crate's `aws-lc-rs`/`ring` features are removed.

## Plan

Per rind's MIGRATING.md, iroh 1.4 accepts a provider through `Endpoint::builder().crypto_provider(..)`. Pass the installed process provider, else rind. Require rind 0.5 and rind-rustls 0.23.5 or later, as web-transport-quinn does since [#611](https://github.com/moq-dev/web-transport/pull/611). iroh's noq calls the per-path `PacketKey::encrypt_in_place_for_path` even for path 0, and 0.23.5 is the first rind-rustls release that implements it; with 0.23.4 the handshake panics on `EncryptError`, as the draft [#493](https://github.com/moq-dev/web-transport/pull/493) found. iroh-relay's `server` feature still enables ring; keep it out of this crate's normal graph, and let the epic's CI guard check that. Dev-dependencies may keep `tls-ring` for relay test fixtures only if a test needs one. Confirm with `cargo tree -e normal,build -i ring` across the crate's feature sets.

## Required

- [BLAKE3 without a C build](/quest/a1/rind/blake3.md) - iroh and iroh-relay reach `cc` through blake3's build dependencies, which the epic's graph check forbids
