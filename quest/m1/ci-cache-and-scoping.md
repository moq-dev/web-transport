# [S] Path-scope release-rs.yml and cache Rust CI workflows

## Goal

`.github/workflows/release-rs.yml` skips non-Rust pushes to `main` (with a `workflow_dispatch` escape hatch), and both `.github/workflows/release-rs.yml` and `.github/workflows/nightly.yml` reuse cached Cargo build artifacts (and skip unchanged nightly runs) without widening release-credential trust boundaries.

## Plan

Settled 2026-12-26 (triage of [#723](https://github.com/moq-dev/web-transport/issues/723)):

- ✅ Path-scope `release-rs.yml`, add `Swatinem/rust-cache` to `release-rs.yml` so the `environment: bot` job gains no `id-token: write` permission, and add commit-range change gating plus `setup-mbx` OIDC caching to `nightly.yml` (rejected: XS fix for `paths:` only; wiring `setup-mbx` directly inside the privileged `environment: bot` job on `release-rs.yml`).

Implementation steps:

1. **Path-scope and cache `.github/workflows/release-rs.yml`**:
   - Add `paths:` under `on.push` covering `rs/**`, `Cargo.toml`, `Cargo.lock`, `release-plz.toml`, `.release-plz.toml`, and `.github/workflows/release-rs.yml` (both `release-plz.toml` and `.release-plz.toml` exist in the repository root, so include both).
   - Add `workflow_dispatch:` so maintainers can trigger a release check manually when needed.
   - Add commit-SHA-pinned `Swatinem/rust-cache` after `dtolnay/rust-toolchain@stable`, and set `CARGO_TARGET_DIR: ${{ github.workspace }}/target` on the `release-plz` step. Without an explicit `CARGO_TARGET_DIR`, `release-plz` runs `cargo-semver-checks` in a throwaway per-package temp directory (`TargetDir::PerPackage`), leaving `target/` nearly empty on pushes that do not publish; setting `CARGO_TARGET_DIR` switches it to `TargetDir::Configured` so compiled artifacts persist across runs. Verify during implementation that `rust-cache`'s cleanup preserves `target/semver-checks/` artifacts (where `cargo-semver-checks` builds) rather than pruning them. This avoids adding `id-token: write` alongside `environment: bot`'s `CARGO_REGISTRY_TOKEN` and `APP_PRIVATE_KEY` secrets, and matches `dtolnay/rust-toolchain@stable` (whose rustup compiler/sysroot hashes differ from Nix's `mbx-public` bucket). If shared `mbx` caching is ever desired for `release-rs.yml`, split an unprivileged verify/build job separate from the `environment: bot` publish job (as in `moq-dev/moq`) rather than combining `id-token: write` with release secrets.
2. **Gate and cache `.github/workflows/nightly.yml`**:
   - Set `permissions` on the `powerset` job to `contents: read` (explicitly preserved for `actions/checkout`, since a job-level `permissions` block resets workflow-level defaults), `actions: read` (required by the workflow-runs API lookup in the change gate), and `id-token: write` (for `setup-mbx` OIDC; triggers are `schedule` and `workflow_dispatch` on `main`, never untrusted PRs).
   - Set `fetch-depth: 0` on `actions/checkout` (hard requirement of `kixel-ai/quest/.github/actions/setup-mbx/configure.sh` when `WRITE=true` on protected `main` runs so `mbx` can seed manifests from `Cargo.lock` history).
   - Add a commit-range change gate before installing Nix or running `just check-powerset`: query the workflow-runs API (using `actions: read`) for the last successful `nightly.yml` run's commit on `main` and compare `HEAD` against it across `rs/**`, `Cargo.toml`, `Cargo.lock`, `flake.nix`, `flake.lock`, `justfile`, and `.github/workflows/nightly.yml`, skipping when nothing changed; always run on `workflow_dispatch` or when no prior passing commit is reachable.
   - Wire commit-SHA-pinned `kixel-ai/quest/.github/actions/setup-mbx@<sha>` with `auth: oidc` before `nix develop --command just check-powerset` so the `mbx` shell hook puts the Cargo shim ahead of Nix's toolchain on `PATH`.
3. **Verify and measure**:
   - Lint workflows with `actionlint` and `zizmor`, and run `nix develop --command just check`.
   - After merge, trigger `nightly.yml` via `workflow_dispatch` to verify OIDC `setup-mbx` and the change gate, and measure actual before/after durations for `release-rs.yml` and `nightly.yml` rather than citing unmeasured estimates as fact.

## Closes

- [#723](https://github.com/moq-dev/web-transport/issues/723)

## Related

- [Adopt quest.lib.mkFlake in flake.nix](/quest/m1/nix-mk-flake.md) - owns `flake.nix`'s `mbx` shell hook and dev shell used by `nightly.yml`
