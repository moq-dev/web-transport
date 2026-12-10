# [S] Keep main building when a dependency release breaks it

## Goal

A semver-compatible dependency release that breaks the build, as rind-rustls 0.23.4 and rustls 0.23.48 did on 2026-11-29 and 2026-12-03, fails one dependency-update PR instead of `main` and every open PR.

## Plan

`Cargo.lock` has been gitignored since 2024 ("not recommended for libraries"), so every build resolves fresh. Cargo's guidance changed in 2023: commit the lockfile, and test the newest versions separately. rind's `STABILITY.md` lets an adapter's patch release break its API to match its upstream, so the `0.23` range on `rind-rustls` can't protect us, and an exact pin in a published crate would force moq-dev/moq and every other consumer onto the same patch.

Recommended: commit `Cargo.lock`. Dependabot's weekly `cargo` group then updates it in a PR, where a break fails before it reaches `main`. The workflows' `Cargo.lock` path filters start working again, and Rust caches key on a real lockfile. Update the deps audit stub's Plan, which relies on the lockfile being absent.

## Waiting

- Maintainer: How should `main` be protected from a semver-compatible dependency release that breaks the build, as rind-rustls 0.23.4 did on 2026-11-29 (it now resolves fresh on every build)?
  - Commit Cargo.lock (Recommended) - Dependabot's weekly PR surfaces a break instead of `main`; reverses the 2024 choice to ignore it, which Cargo's 2023 guidance no longer backs
  - Exact-pin rind and rind-rustls - also protects downstream fresh resolves of those two, but leaves rustls itself floating (its 0.23.48 broke the build too), forces consumers onto the same patch, and each rind-rustls fix needs a release here
  - No guard - the next breaking release lands on `main` again and blocks every PR until a fix merges
