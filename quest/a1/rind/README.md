# [S] Rust crates on rind

## Goal

Every Rust crate here except Quiche and QMux takes its TLS crypto only from [rind](https://github.com/kixel-ai/rind) through `rind-rustls` and compiles no C for TLS. Their `aws-lc-rs` and `ring` features are removed.

Non-goals: web-transport-quiche, which is BoringSSL (rind doesn't apply); qmux, which is being retired in favour of [moq-dev/moq's qmux](https://github.com/moq-dev/moq/blob/main/rs/qmux/MIGRATE.md), already on rind; and WASM, which uses the browser's TLS.

## Plan

Decided with the maintainer on 2026-11-06 (planning interview, following moq's [MoQ on rind](https://github.com/moq-dev/moq/blob/main/quest/m1/rind/README.md)):

- rind only: one provider, no exclusion gate. rind's MIGRATE.md advises libraries to keep their old backend as the default. The maintainer chose rind only anyway, and planned rind support for every target ring or aws-lc-rs builds (except wasm) in rind's own tree instead.
- Switch now, without waiting on rind's new targets. Every target this repo releases (Linux, macOS, Windows, iOS and Android on x86_64/aarch64/armv7) is one rind supports today.
- No CPU check: rind 0.4 dropped its runtime CPU check ([kixel-ai/rind#696](https://github.com/kixel-ai/rind/pull/696)) and runs on every CPU of each target, so there is no `UnsupportedCpu` error. This replaces the 2026-11-06 decision that a refused CPU is an `UnsupportedCpu` error at a builder's finishing method, made while rind still checked CPUs at runtime; [#611](https://github.com/moq-dev/web-transport/pull/611) applied it to web-transport-quinn. Crates require rind 0.5 and rind-rustls 0.23.5 or later, as #611 does; 0.23.5 adds the per-path packet keys noq calls. A rustls provider the process already installed is still used first.
- One child per crate. Each removes its own crate's features and updates its README and feature docs inline. There is no separate docs page.
- iroh-relay's `server` feature still enables ring. web-transport-iroh doesn't use it.

The epic's own work, once every child has merged:

- On every release target, CI checks each crate's normal and build dependencies with `cargo tree -e normal,build -i`. Reject aws-lc-sys and ring anywhere in the graph and `cc` on paths through TLS crypto crates. Quiche and QMux are exempt.
- Remove leftover aws-lc-rs and ring from the workspace, except QMux's and dev-dependencies that only tests use.

Decision prompts (✅ chosen):

- Goal: ✅ rind only, like moq / rind default, others opt-in / rind as opt-in feature.
- Library policy, given MIGRATE.md: ✅ rind only, and plan rind support for every target ring or aws-lc-rs builds, minus wasm, in kixel-ai/rind / rind default / opt-in rind.
- Crates: ✅ every crate / only qmux / all but iroh.
- Order: wait for rind targets / ✅ switch now.
- CPU refusal: ✅ error at finish / fallible `new()` / panic. Superseded: rind no longer refuses CPUs.
- Split: ✅ a1 epic, per crate / one quest / a2 epic.
- Docs: ✅ inline only / migration page.
- Decided 2026-12-21 (maintainer, /quest-run): ✅ Limit the `cc` guard to TLS crypto so web-transport-iroh can move to rind-rustls 0.23.5 now. Exempt blake3's build dependency on `cc` until upstream makes it optional. Even a pure Rust build pulls it in without compiling C. / Rejected keeping iroh blocked on that dependency.
