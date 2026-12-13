# [M] Audit dependencies

## Goal

Audit dependencies across Cargo, Bun, GitHub Actions, uv, Gradle, Nix flake pins, and CI toolchains for outdated or vulnerable versions, planning follow-up upgrades and recording the updated baseline for the next run.

## Plan

- Baseline: the previous run covered releases through 2026-11-22.
- `Cargo.lock` is not committed, so `cargo upgrade --dry-run --incompatible` (from `cargo-edit` in the dev shell) lists the only Rust bumps that need work: the semver-incompatible ones.
- The previous run found Dependabot's uv entry, then at `/`, had never run a version update job, and pointed it at `/py/web-transport`; first confirm that entry and the new Gradle one list recent jobs at https://github.com/moq-dev/web-transport/network/updates.
- Dependabot covers Cargo, Bun, GitHub Actions, uv (`/py/web-transport`), and Gradle (`/kt`); check first what it cannot: the flake's tool versions (`nodejs_24`, `python312`, `wasm-bindgen-cli_0_2_130`, which pins with the `wasm-bindgen` harness dev-dependency), CI toolchain versions (`node-version`, `java-version`, `python-version`), `swift-tools-version`, and the `rustls-platform-verifier-android` pin shared by `rs/web-transport-ffi/Cargo.toml` and `kt/gradle.properties`.
- `cargo audit` reports unmaintained transitive crates; the previous run traced `basic-toml` to `uniffi` and `chrono`, `humantime`, and `yaml-rust` to `tokio-quiche` 0.20. Recheck them against the `tokio-quiche` the workspace then uses.
- The code audit ([#579](https://github.com/moq-dev/web-transport/pull/579)) left these unused declarations to this audit: `rs/web-transport-ffi`'s `[build-dependencies] uniffi` (the crate has no `build.rs`; `cargo shear` misses it because `uniffi` is also a normal dependency), the `web-sys` features `WebTransportErrorOptions` and `DomException` in `rs/web-transport-wasm` (unused since #369; `WebTransportError` already enables `DomException`), and the flake's `pkgs.glib` and `pkgs.gtk3` (added in #113; no crate or CI step appears to link them).
- `rind` and `rind-rustls` are maintained in [kixel-ai/rind](https://github.com/kixel-ai/rind) (moq-dev/rind redirects there); plan their fork work there, not here.

## Role

- advice

## Scheduled

- 2026-11-29 - one week after the previous run
