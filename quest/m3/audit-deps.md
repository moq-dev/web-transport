# [M] Audit dependencies

## Goal

Audit dependencies across Cargo, Bun, GitHub Actions, uv, Gradle, Nix flake pins, and CI toolchains for outdated or vulnerable versions, planning follow-up upgrades and recording the updated baseline for the next run.

## Plan

- Baseline: the previous run covered releases through 2026-12-06.
- Run `cargo upgrade --dry-run --incompatible` (from `cargo-edit` in the dev shell) to list semver-incompatible manifest upgrades. To catch breaking releases inside an allowed range, such as rind-rustls 0.23.4 under `0.23`, run `cargo update` in a disposable worktree and inspect `cargo check --locked --workspace --all-features` errors and deprecation warnings.
- Dependabot covers Cargo, Bun, GitHub Actions, uv (`/py/web-transport`), and Gradle (`/kt`), and every entry listed recent jobs at https://github.com/moq-dev/web-transport/network/updates on 2026-12-06 (uv's ran weekly with no PR, since nothing had cleared its 7-day cooldown). Check first what it cannot: the flake's tool versions (`nodejs_24`, `python312`, `wasm-bindgen-cli_0_2_130`, which pins with the `wasm-bindgen` harness dev-dependency), CI toolchain versions (`node-version`, `java-version`, `python-version`), `swift-tools-version`, and the `rustls-platform-verifier-android` pin shared by `rs/web-transport-ffi/Cargo.toml` and `kt/gradle.properties`.
- Run `cargo audit` on the committed `Cargo.lock` and again after the disposable worktree’s `cargo update`. Compare both with the previous audit, which reported only unmaintained transitive crates, all upstream: `basic-toml` through `uniffi_bindgen`'s askama; `chrono` through iroh's netwatch and quiche's `foundations`; `humantime` through noq-proto's `n0-qlog` and quiche's `qlog`; `yaml-rust` through `foundations`; and `proc-macro-error2` through rind 0.3's `libcrux-aes`, which rind 0.5 drops.
- `rind` and `rind-rustls` are maintained in [kixel-ai/rind](https://github.com/kixel-ai/rind) (moq-dev/rind redirects there); plan their fork work there, not here. rind's `STABILITY.md` lets an adapter such as `rind-rustls` break its API in a patch release that restores parity with its upstream, so read each `rind-rustls` patch's notes as if it were a minor release.
- `kio` is published from [moq-dev/moq](https://github.com/moq-dev/moq/tree/main/rs/kio) (kixel-ai/kio is archived); its `MIGRATE.md` lists each breaking change. The quinn, noq, and quiche crates re-export it and take its `Waiter` in public `poll_*` methods, so a kio major is a breaking change of each crate whose public API names a kio type.

## Role

- advice

## Required

- [m2](/quest/m2/README.md) - the audit runs after it

## Scheduled

- 2026-12-13 - one week after the previous run
