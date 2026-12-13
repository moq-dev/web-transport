# [S] Keep main building when a dependency release breaks it

## Goal

A semver-compatible dependency release that breaks the build, as rind-rustls 0.23.4 and rustls 0.23.48 did on 2026-11-29 and 2026-12-03, fails one dependency-update PR instead of `main` and every open PR.

## Plan

`Cargo.lock` has been gitignored since 2024 ("not recommended for libraries"), so every build resolves fresh. Cargo's guidance changed in 2023: commit the lockfile, and test the newest versions separately. rind's `STABILITY.md` lets an adapter's patch release break its API to match its upstream, so the `0.23` range on `rind-rustls` can't protect us, and an exact pin in a published crate would force moq-dev/moq and every other consumer onto the same patch.

Maintainer decision (2026-12-06, [#622](https://github.com/moq-dev/web-transport/pull/622)): ✅ commit `Cargo.lock` (rejected: exact-pin rind and rind-rustls, which leaves rustls floating and forces consumers onto the same patch; no guard). Dependabot's weekly `cargo` group then updates it in a PR, where a break fails before it reaches `main`. The workflows' `Cargo.lock` path filters start working again, and Rust caches key on a real lockfile. Run CI's Cargo commands with `--locked` (or an equivalent lockfile-drift check in `just ci`), so a PR that changes a manifest without the matching lockfile fails instead of resolving fresh on the runner. Update the [deps audit](/quest/m3/audit-deps.md)'s Plan, which relies on the lockfile being absent.
