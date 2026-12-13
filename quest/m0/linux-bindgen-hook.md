# [XS] Fix Linux dev shell boring-sys bindgen

## Goal

Make `boring-sys` bindgen succeed inside the Linux Nix dev shell so `just ci` and `.githooks/pre-push` pass on Linux without breaking macOS or Linux Python wheel runtime loading.

Non-goals: changing CI workflows, bumping `boring-sys` or `quiche` versions, or folding in the macOS fixes tracked by [PR #619](https://github.com/moq-dev/web-transport/pull/619).

## Plan

Decided 2026-12-08 (maintainer, `/quest-import` + `/quest-plan`):

- ✅ Confirm goal (rejected: drop). Linux `just ci` fails on `main` and blocks pushes via `.githooks/pre-push`.

Culprit: [PR #596](https://github.com/moq-dev/web-transport/pull/596) (`aabed36`), which switched `flake.nix`'s `nixpkgs` to follow `quest/nixpkgs`.

Implementation guidance:

- Replace the manual `pkgs.llvmPackages.libclang.lib` package and `LIBCLANG_PATH` export in `flake.nix` with `pkgs.rustPlatform.bindgenHook` (matching `moq-dev/moq` and `moq-dev/kodecs`), which exports both `LIBCLANG_PATH` and `BINDGEN_EXTRA_CLANG_ARGS` so libclang finds Nix's libc and compiler headers on Linux hosts without `/usr/include`.
- Keep `LD_LIBRARY_PATH` providing `pkgs.stdenv.cc.cc.lib` on Linux for Python extension wheels, and check whether `pkgs.llvmPackages.libclang.lib` is still needed in `LD_LIBRARY_PATH` once `bindgenHook` is active.
- Reproduce first on Linux with `nix develop --command cargo check -p web-transport-quiche --all-features` (fails in `boring-sys` with `'stdlib.h' file not found`), then verify `just ci` passes on Linux and confirm the macOS dev shell still evaluates cleanly (and builds on macOS if a macOS host is available).

## Hosts

- linux - reproduces and verifies the Linux `boring-sys` bindgen failure

## Closes

- [#624](https://github.com/moq-dev/web-transport/issues/624)
