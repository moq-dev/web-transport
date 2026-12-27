# [S] Adopt quest.lib.mkFlake in flake.nix

## Goal

`flake.nix` delegates system iteration, `rust-overlay`, and the `mbx` shell hook to `quest.lib.mkFlake`, dropping the direct `flake-utils` and `rust-overlay` inputs and the inline `mbx` shell hook while preserving exact Rust (`wasm32-unknown-unknown` and minimal components), `wasm-bindgen-cli_0_2_130`, Python/Node/native build tools, Linux `LD_LIBRARY_PATH`, and `packages.quest` parity across `x86_64-linux`, `aarch64-linux`, and `aarch64-darwin`.

## Plan

Settled 2026-12-26 (triage of [#730](https://github.com/moq-dev/web-transport/issues/730)):

- ✅ Adopt `quest.lib.mkFlake` with explicit Rust/Python/package parity and Quest's default 3 systems (`x86_64-linux`, `aarch64-linux`, `aarch64-darwin`), dropping `x86_64-darwin` (no CI job runs Nix on Intel macOS; matches `moq-dev/moq` and `kixel-ai/quest`) (rejected: hand-rolled flake using only `quest.lib.mbxShellHook`; deferring).

Implementation steps:

1. **Migrate `flake.nix` onto `quest.lib.mkFlake`**:
   - Drop the direct `flake-utils` and `rust-overlay` inputs from `flake.nix` (keeping `nixpkgs.follows = "quest/nixpkgs"` and `quest.url = "github:kixel-ai/quest"`), which also removes the duplicate `rust-overlay_2` lock node from `flake.lock`.
   - Pass explicit language preset options so the dev shell keeps exact toolchain parity:
     - `rust = { targets = [ "wasm32-unknown-unknown" ]; extensions = [ "clippy" "rustfmt" "rust-src" "rust-analyzer" ]; };` (keeps `minimal` profile without `llvm-tools`; `rust.tools` default supplies `cargo-shear` and `cargo-sort`).
     - `python = false;` so `mkFlake`'s Python preset stays disabled (avoiding `pyright`/`pytest` even if a root `pyproject.toml` is added later), keeping `pkgs.python312`, `pkgs.ruff`, and `pkgs.uv` in `perSystem.shell.packages`.
   - Keep repo-specific packages in `perSystem.shell.packages`: `cargo-edit`, `cargo-hack`, `lychee`, `wasm-bindgen-cli_0_2_130`, `openssl`, `xxd`, `python312`, `ruff`, `uv`, `pkg-config`, `cmake`, `rustPlatform.bindgenHook`, and `nodejs_24` (`mkFlake` presets already provide `git`, `just`, `bun`, `cargo-shear`, `cargo-sort`, `typescript`, `biome`, `treefmt`, and lint tools).
   - Keep the Linux `LD_LIBRARY_PATH` export (`${pkgs.stdenv.cc.cc.lib}/lib`) in `perSystem.shell.shellHook` and delete the inline `mbx setup --status` hook (`mkFlake`'s `mkShell` appends `quest.lib.mbxShellHook` after `shell.shellHook`).
   - Explicitly export `packages.quest = quest.packages.${system}.default;` from `perSystem` (`mkFlake` consumes `own.quest` for `checks.quest` and strips it from outputs rather than exporting `packages.quest`).
2. **Evaluate the `quest` flake pin**:
   - `flake.lock` currently pins `quest` to `3347622ae0b526db176ec2d750a7fe9b7d7f10f6` (`v0.39.16`). Check whether keeping that pin suffices or bumping `quest` to the latest release (`v0.39.36`+) is needed for `mk-flake.nix` fixes (such as `mkShell` passed to `perSystem` and faster `checks.quest`).
   - Before bumping `quest`, verify `pkgs.wasm-bindgen-cli_0_2_130` remains available in the updated `quest/nixpkgs` and that `checks.bun-version` passes against root `package.json`. Note [kixel-ai/quest#2226](https://github.com/kixel-ai/quest/issues/2226) (Bun 1.5) is still open, so bumping `quest` does not collide with [Upgrade Bun to 1.5](/quest/m0/bun-1-5.md).
3. **Measure CI closure impact**:
   - Measure the Nix closure/download delta of `mkFlake`'s added preset packages (`treefmt`, `actionlint`, `zizmor`, `shellcheck`, `shfmt`, `nixfmt`, `taplo`, `gh`, `direnv`, `cargo-nextest`, `cargo-deny`, `typescript`, `biome`) for hosted `ubuntu-latest` jobs in `.github/workflows/nightly.yml` and `.github/workflows/release-js.yml`.
   - If closure growth materially slows `.github/workflows/release-js.yml`'s `release-native` job, switch its `nix develop` invocations to `nix develop .#js` (from `mkFlake`'s task shells) after verifying `bun install` and `bun run release` do not require packages outside `.#js`.
4. **Verify**:
   - Run `nix flake check` (covers `mkFlake`'s generated `checks.quest`), `nix build .#quest`, `nix develop --command just ci`, and `nix develop --command just check-powerset`.
   - Exercise `nix develop`'s `shellHook` both with and without `mbx` on `PATH` (confirming the `mbx` Cargo shim takes precedence over Nix's toolchain when installed, and cleanly skips when absent).

## Hosts

- nix - validates flake evaluation, checks, and dev shell builds

## Closes

- [#730](https://github.com/moq-dev/web-transport/issues/730)

## Related

- [Upgrade Bun to 1.5 and switch JS typechecks to bun check](/quest/m0/bun-1-5.md) - shares the `quest` flake input
- [Path-scope release-rs.yml and cache Rust CI workflows](/quest/m1/ci-cache-and-scoping.md) - updates `nightly.yml`, which runs inside `nix develop`
