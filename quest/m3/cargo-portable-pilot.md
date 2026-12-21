# [M] Pilot cargo-portable for Linux FFI and NAPI cross-builds

## Goal

Run a bounded, non-publishing pilot of [cargo-portable](https://github.com/messense/cargo-portable) on Linux `aarch64-unknown-linux-gnu` FFI (`rs/web-transport-ffi`) and NAPI (`rs/web-transport-node`) cross-builds, compare output equivalence, glibc floor pinning, build reproducibility, and CI complexity against the current toolchains, and conclude with an explicit go/no-go decision record and concrete migration follow-up issues only for targets where it clearly wins.

Non-goals: modifying or switching live release workflows ([release-ffi.yml](/.github/workflows/release-ffi.yml), [release-js.yml](/.github/workflows/release-js.yml), [release-py.yml](/.github/workflows/release-py.yml)), publishing any release artifacts, or migrating non-Linux/Python targets during the pilot.

## Plan

Settled 2026-12-21 (maintainer pick during `/quest-import` for [#687](https://github.com/moq-dev/web-transport/issues/687)):

- ✅ Scheduled non-publishing Linux FFI/NAPI pilot (rejected: immediate migration during `v0.8.x` churn, closing without evaluation). Delaying until `2027-01-18` (~4 weeks) lets `cargo-portable`'s CLI and release packaging stabilize before testing.

### Context and baseline

Release library builds for both `rs/web-transport-ffi` and `rs/web-transport-node` are pure Rust (`rind` + `rind-rustls` via `web-transport-quinn`; `cc` -> `ring` -> `rcgen` is dev-dependency only), making them clean pilot candidates without C/C++ cross-compilation friction:

- **Linux FFI baseline** ([release-ffi.yml](/.github/workflows/release-ffi.yml), [build.sh](/rs/web-transport-ffi/build.sh)): installs `gcc-aarch64-linux-gnu` on `ubuntu-latest`, sets `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`, and builds `libweb_transport_ffi.so` with an unpinned glibc floor (inheriting the runner's glibc).
- **Linux NAPI baseline** ([release-js.yml](/.github/workflows/release-js.yml)): uses `taiki-e/setup-cross-toolchain-action` on `ubuntu-latest` and runs `bunx napi build --platform --release --target aarch64-unknown-linux-gnu --manifest-path ../../rs/web-transport-node/Cargo.toml --output-dir .` inside `js/web-transport/`, producing `web-transport.linux-arm64-gnu.node`.
- **Downstream note**: `moq-dev/moq` closed its own `cargo-portable` issue ([moq-dev/moq#12625](https://github.com/moq-dev/moq/issues/12625)) because `moq-ffi` vendors C++ (OpenH264) and pins Rust `1.98.1`, whereas release workflows here use `dtolnay/rust-toolchain@stable` and pure Rust.

### Pilot procedure

Keep all pilot binaries, scratch target directories, and temporary toolchains under `.tmp/cargo-portable-pilot/` and remove them before committing. Do not edit live release workflows or tracked generated files.

1. **Toolchain and maturity check**
   - Record the tested `cargo-portable` release version, install method (prebuilt release binary / `cargo binstall` / `messense/setup-cargo-portable` / `nixpkgs` availability), and recent breaking-change cadence since Dec 2026.
   - Note that the local Nix dev shell ([flake.nix](/flake.nix)) provides `rust-overlay` without `rustup`, while CI uses `dtolnay/rust-toolchain@stable` (`rustup`). Run the pilot with a `rustup`-managed stable toolchain (e.g., an isolated `RUSTUP_HOME` under `.tmp/cargo-portable-pilot/` if not already installed) so the environment matches GitHub Actions runners.
   - Run `cargo portable doctor --target aarch64-unknown-linux-gnu.2.28 --project` and confirm no unexpected C/C++ or system-toolchain prerequisites are flagged.

2. **Linux FFI cross-build comparison (`aarch64-unknown-linux-gnu`)**
   - Obtain a baseline `libweb_transport_ffi.so` by building with the current path (`./rs/web-transport-ffi/build.sh --target aarch64-unknown-linux-gnu` using `gcc-aarch64-linux-gnu`, or downloading the latest published `web-transport-ffi-v*` artifact if identical commit/toolchain).
   - Build the candidate with `cargo-portable` targeting glibc `2.28` (matching [release-py.yml](/.github/workflows/release-py.yml)'s `manylinux: 2_28` baseline):
     ```sh
     CARGO_TARGET_DIR=.tmp/cargo-portable-pilot/target-ffi-1 \
       cargo portable build --release --audit \
       --manifest-path rs/web-transport-ffi/Cargo.toml --lib \
       --target aarch64-unknown-linux-gnu.2.28
     ```
   - Compare baseline vs candidate:
     - **ELF & glibc audit**: run `cargo portable audit --json --target aarch64-unknown-linux-gnu.2.28` on both and `cargo portable audit --diff <baseline> <candidate>`. Verify ELF64 `aarch64` architecture, `DT_NEEDED` list, absence of unexpected `RPATH`/`RUNPATH`, and whether the glibc floor drops from the runner's unpinned version to `<= 2.28`.
     - **UniFFI / symbol equivalence**: run `./rs/web-transport-ffi/build.sh --bindings-from <so> --output <dir>` on both libraries and diff the generated Kotlin and Swift bindings; compare exported dynamic symbols (`nm -D` / `readelf -Ws`).
     - **Reproducibility**: run a second clean candidate build into `.tmp/cargo-portable-pilot/target-ffi-2` (with warm `cargo-portable` sysroot cache) and compare binary size, exported symbols, audit JSON, and wall-clock time.
     - **Runtime smoke check**: if an `aarch64` Linux host (e.g., `azure-arm`) or `qemu-aarch64` is available, load the candidate `libweb_transport_ffi.so` by its explicit path via a minimal `dlopen` check (or stage that exact library into `kt/web-transport/src/jvmMain/resources/linux-aarch64/` and run `:web-transport:jvmTest` directly, since `kt/scripts/check.sh` rebuilds with the host toolchain); otherwise record explicitly that verification stopped at static ELF + `uniffi-bindgen` inspection.

3. **Linux NAPI cross-build comparison (`aarch64-unknown-linux-gnu`)**
   - Obtain a baseline `web-transport.linux-arm64-gnu.node` from the current cross-toolchain path (or the matching published `@moq/web-transport-linux-arm64-gnu` npm package at the same crate/dep state) and inspect its glibc floor with `cargo portable audit`.
   - Build the candidate in `js/web-transport/` using `cargo portable env` pinned to `2.28` (and, if the baseline targets an older floor such as `2.17`, also test that matching floor so the comparison proves no glibc regression). Keep `--target` unversioned for `napi`, which invokes `cargo metadata` directly:
     ```sh
     eval "$(cargo portable env --target aarch64-unknown-linux-gnu.2.28)"
     CARGO_TARGET_DIR=../../.tmp/cargo-portable-pilot/target-napi \
       bunx napi build --platform --release \
       --target aarch64-unknown-linux-gnu \
       --manifest-path ../../rs/web-transport-node/Cargo.toml \
       --output-dir ../../.tmp/cargo-portable-pilot/napi-out
     ```
   - Compare baseline vs candidate:
     - **ELF & glibc audit**: run `cargo portable audit --json` and `cargo portable audit --diff <baseline> <candidate>`. Confirm `aarch64` ELF64, clean `DT_NEEDED`/`RPATH`, and no glibc floor regression relative to `taiki-e/setup-cross-toolchain-action`.
     - **NAPI exports & repo cleanliness**: compare exported NAPI symbols (`nm -D` / `readelf -Ws`, including `napi_register_module_v1`) and verify `git diff --exit-code HEAD -- Cargo.lock js/web-transport/napi.cjs js/web-transport/napi.d.cts`.
     - **Runtime smoke check**: if an `aarch64` Linux host is available, load the candidate `.node` binary with Node (`NAPI_RS_NATIVE_LIBRARY_PATH`) and run `js/web-transport/tests/runtime.mjs`; otherwise record that verification was static-only.

4. **CI complexity and non-pilot target assessment**
   - Compare CI ergonomics, setup/cache steps (`messense/setup-cargo-portable` commit-pinned action vs `apt-get install gcc-aarch64-linux-gnu` and `taiki-e/setup-cross-toolchain-action`), build time, and supply-chain maturity.
   - Record a concise viability note (without changing workflows) on whether the remaining targets should stay on current tools or warrant later evaluation:
     - **macOS (`universal-apple-darwin` / `x86_64` + `aarch64-apple-darwin`)**: `release-ffi.yml` still requires `macos-latest` for XCFramework packaging ([swift/scripts/package.sh](/swift/scripts/package.sh)) and consumer verification ([swift/scripts/check-package.sh](/swift/scripts/check-package.sh)); assess whether `release-js.yml` macOS builds would benefit or should remain on `macos-latest`.
     - **iOS (`aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios`)**: `staticlib` cross-compilation vs keeping `macos-latest` for `xcodebuild -create-xcframework`.
     - **Android (`aarch64`/`armv7`/`x86_64-linux-android`)**: `cargo-ndk` (API 24) vs `cargo-portable` Android JNI `cdylib` support with `rustls-platform-verifier-android`.
     - **Windows (`x86_64-pc-windows-msvc`)**: `windows-latest` native MSVC vs `cargo-portable` MSVC cross-compilation and SDK handling.
     - **Python (`release-py.yml`)**: `PyO3/maturin-action` (`manylinux: 2_28`) vs `cargo portable env` + `maturin build` wheel-compatibility and `auditwheel` parity.

### Go/no-go decision record and exit criteria

- Delete this quest in a single PR closing [#687](https://github.com/moq-dev/web-transport/issues/687) with **no live release workflow changes**.
- Include the complete measured comparison table (baseline vs candidate glibc floors, `audit --diff`, UniFFI/NAPI symbol checks, reproducibility, build times, and CI complexity) and an explicit **Go / No-Go** verdict for Linux FFI, Linux NAPI, and each non-pilot target in the PR body.
- File concrete migration follow-up GitHub issues (linked in PR `## Follow-ups`) only for targets where `cargo-portable` passes equivalence, glibc pinning, and reproducibility checks and clearly simplifies CI without maturity or supply-chain regressions. If no target qualifies, record the No-Go verdict and file no migration issues.

## Hosts

- linux - runs the Linux cross-compilation pilot against the Ubuntu release runner baseline
- x86_64 - exercises cross-compilation to `aarch64-unknown-linux-gnu` rather than a native ARM64 build

## Scheduled

- 2027-01-18 - wait ~4 weeks for cargo-portable's early v0.8.x CLI and release packaging to settle

## Closes

- [#687](https://github.com/moq-dev/web-transport/issues/687)
