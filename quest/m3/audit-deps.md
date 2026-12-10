# [M] Audit dependencies

## Goal

Run the `deps` audit: `quest audit deps` prints what it checks, what each finding becomes, and how to plan its next run.

## Plan

- Baseline: the previous run covered releases through 2026-12-06.
- While `Cargo.lock` is not committed (the [break guard](/quest/m2/dependency-break-guard.md) may commit it, and then updates this line), `cargo upgrade --dry-run --incompatible` (from `cargo-edit` in the dev shell) lists the only Rust bumps that need work: the semver-incompatible ones. A fresh resolve is also what breaks `main` when a dependency ships a breaking patch; read `cargo check`'s deprecation warnings on one.
- Dependabot covers Cargo, Bun, GitHub Actions, uv (`/py/web-transport`), and Gradle (`/kt`), and every entry listed recent jobs at https://github.com/moq-dev/web-transport/network/updates on 2026-12-06 (uv's ran weekly with no PR, since nothing had cleared its 7-day cooldown). Check first what it cannot: the flake's tool versions (`nodejs_24`, `python312`, `wasm-bindgen-cli_0_2_130`, which pins with the `wasm-bindgen` harness dev-dependency), CI toolchain versions (`node-version`, `java-version`, `python-version`), `swift-tools-version`, and the `rustls-platform-verifier-android` pin shared by `rs/web-transport-ffi/Cargo.toml` and `kt/gradle.properties`.
- `cargo audit` reports only unmaintained transitive crates, all upstream: `basic-toml` through `uniffi_bindgen`'s askama; `chrono` through iroh's netwatch and quiche's `foundations`; `humantime` through noq-proto's `n0-qlog` and quiche's `qlog`; `yaml-rust` through `foundations`; and `proc-macro-error2` through rind 0.3's `libcrux-aes`, which rind 0.5 drops. Run it on a fresh resolve, not a lockfile pinned to work around a break.
- `rind` and `rind-rustls` are maintained in [kixel-ai/rind](https://github.com/kixel-ai/rind) (moq-dev/rind redirects there); plan their fork work there, not here. rind's `STABILITY.md` lets an adapter such as `rind-rustls` break its API in a patch release that restores parity with its upstream, so read each `rind-rustls` patch's notes as if it were a minor release.
- `kio` is published from [moq-dev/moq](https://github.com/moq-dev/moq/tree/main/rs/kio) (kixel-ai/kio is archived); its `MIGRATE.md` lists each breaking change. The quinn, noq, and quiche crates re-export it and take its `Waiter` in public `poll_*` methods, so a kio major is a breaking change of each crate whose public API names a kio type.

## Audit

- deps

## Required

- [m2](/quest/m2/README.md) - the audit runs after it

## Scheduled

- 2026-12-13 - one week after the previous run
