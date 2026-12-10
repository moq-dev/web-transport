# [S] Move feature-powerset checks to nightly and collapse redundant Rust compiles

## Goal

`just check` and `just test` stop paying ~7 minutes of 77-combination `cargo hack --feature-powerset` runs and redundant back-to-back `cargo check`, `cargo clippy`, `cargo doc`, and `cargo test` compiles on every local pre-push and merge gate, while keeping full feature-powerset coverage in a scheduled nightly/release workflow and a standalone `just check-powerset` recipe.

Non-goals: removing PR CI triggers (owned by open PR [moq-dev/web-transport#595](https://github.com/moq-dev/web-transport/pull/595)) or adding a main-seeded Actions cache (owned by open PR [moq-dev/web-transport#580](https://github.com/moq-dev/web-transport/pull/580)).

## Plan

Coordinate with open PRs [moq-dev/web-transport#580](https://github.com/moq-dev/web-transport/pull/580) and [moq-dev/web-transport#595](https://github.com/moq-dev/web-transport/pull/595) (both touch `justfile` and `.github/workflows/pr.yml`): build on whichever lands first rather than duplicating their changes.

Implementation guidance:

- Move only the three `cargo hack check --feature-powerset` invocations out of `just check` into a standalone `just check-powerset` recipe (`--feature-powerset --workspace --exclude web-transport-node`, plus the two `wasm32-unknown-unknown` `--feature-powerset` invocations), and run `just check-powerset` on a scheduled nightly/release workflow (hosted runner, read-only permissions) instead of blocking every local pre-push. Keep the cheap per-package `cargo hack check --workspace --all-targets --keep-going` check in `just check` so workspace feature unification cannot hide a missing per-crate feature on normal PRs.
- Collapse redundant Rust compiles in `just check` and `just test`:
  - Remove `cargo check --workspace --all-targets --all-features` and the two `cargo check --target wasm32-unknown-unknown ...` invocations that run immediately before identical `cargo clippy` invocations (clippy is a strict superset).
  - Fuse `RUSTC_WORKSPACE_WRAPPER=clippy-driver` + `CARGO_BUILD_WARNINGS=deny` into `just test` (or `just ci`) so the native and `wasm32-unknown-unknown` workspace builds lint and compile tests in one pass instead of twice, preserving `--cfg=web_sys_unstable_apis` and `-D warnings` while keeping standalone `just check` working for lint-only runs.
  - Check whether `cargo doc --workspace --no-deps --all-features` and the three `cargo test --doc` passes can share metadata cleanly or skip unchanged crates (for example via `quest.toml`).
- Measure warm `just ci` wall time and CPU-seconds before and after on the same host, and verify `just check-powerset` still passes standalone.

## Related

- [Audit scheduled CI and cold builds](/quest/m0/audit-ci.md) - reviews scheduled workflow coverage and cache behavior
- [Audit build and CI cost](/quest/m2/audit-cost.md) - tracks overall CI cost across workflows
