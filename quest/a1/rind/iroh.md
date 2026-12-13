# [S] Run iroh on rind

## Goal

web-transport-iroh compiles no ring or aws-lc-rs in what ships: iroh runs with `default-features = false` and rind-rustls's provider, and the crate's `aws-lc-rs`/`ring` features are removed.

## Plan

Per rind's MIGRATING.md, iroh 1.4 accepts a provider through `Endpoint::builder().crypto_provider(..)`. Pass the installed process provider, else rind. Require rind 0.5 and rind-rustls 0.23.5 or later, as web-transport-quinn does since [#611](https://github.com/moq-dev/web-transport/pull/611). iroh's noq calls the per-path `PacketKey::encrypt_in_place_for_path` even for path 0, and 0.23.5 is the first rind-rustls release that implements it; with 0.23.4 the handshake panics on `EncryptError`, as the draft [#493](https://github.com/moq-dev/web-transport/pull/493) found. iroh 1.6's `RustlsTokenKey` also seals Retry tokens with a 32-byte key under the provider's first TLS 1.3 suite, and rind-rustls 0.23.5 lists AES-128-GCM first on AES hardware, so a server issuing Retry panics in rind-rustls's `aead_key`. So hand iroh the provider with AES-256-GCM moved ahead of AES-128-GCM among its TLS 1.3 suites, the order ring and aws-lc-rs already use, keeping AES-128-GCM for QUIC Initial packets; hosts without AES hardware already list ChaCha20-Poly1305, also a 32-byte key, first. Test a Retry on an AES-capable host. iroh-relay's `server` feature still enables ring; keep it out of this crate's normal graph, and let the epic's CI guard check that. Dev-dependencies may keep `tls-ring` for relay test fixtures only if a test needs one. Confirm with `cargo tree -e normal,build -i ring` across the crate's feature sets.

## Required

- [BLAKE3 without a C build](/quest/a1/rind/blake3.md) - iroh and iroh-relay reach `cc` through blake3's build dependencies, which the epic's graph check forbids
