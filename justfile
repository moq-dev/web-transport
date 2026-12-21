#!/usr/bin/env just --justfile

# Using Just: https://github.com/casey/just?tab=readme-ov-file#installation

export RUST_BACKTRACE := "1"
export RUST_LOG := "debug"

# List all of the available commands.
default:
  just --list

# Run the CI checks
check: lint check-static

# Lint every Rust target, natively and for WASM. `just ci` lints during its test build instead.
lint:
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo clippy --target wasm32-unknown-unknown -p web-transport --all-targets --all-features -- -D warnings
	cargo clippy --target wasm32-unknown-unknown -p web-transport-wasm --all-targets --all-features -- -D warnings

# Check before tools such as cargo-hack can refresh a stale lockfile.
[private]
check-lock:
	cargo metadata --locked --format-version 1 > /dev/null

# Check the license texts shipped by every publishable crate.
check-licenses:
	#!/usr/bin/env python3
	import json
	from pathlib import Path
	from subprocess import check_output

	metadata = check_output(["cargo", "metadata", "--offline", "--no-deps", "--format-version=1"])
	for package in json.loads(metadata)["packages"]:
	    if package["publish"] == []:
	        continue
	    root = Path(package["manifest_path"]).parent
	    files = check_output(
	        ["cargo", "package", "--offline", "--list", "--allow-dirty"], cwd=root, text=True
	    ).splitlines()
	    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
	        copy = root / name
	        if copy.is_symlink() or copy.read_bytes() != Path(name).read_bytes():
	            raise SystemExit(f"{copy} must be a copy of {name}")
	        if name not in files:
	            raise SystemExit(f"{copy} missing from cargo package --list")

# The checks other than clippy.
[private]
check-static: check-licenses
	quest check

	# Local Markdown links and anchors must resolve; quest check covers quest/.
	# Absolute links into this repository's main branch, which published READMEs need, are checked against the checkout.
	git ls-files -z '*.md' ':!:quest/' | xargs -0 lychee --offline --include-fragments --no-progress --remap '^https://github\.com/moq-dev/web-transport/(blob|tree)/main/ file://{{ justfile_directory() }}/'

	# Make sure the formatting is correct.
	cargo fmt --all --check

	# Rustdoc warnings fail the build. Setting RUSTDOCFLAGS replaces build.rustdocflags
	# from .cargo/config.toml, so the wasm cfg is repeated here.
	RUSTDOCFLAGS="--cfg=web_sys_unstable_apis -D warnings" cargo doc --workspace --no-deps --all-features

	# requires: cargo install cargo-hack
	# Each package's examples and tests on their own, so workspace feature unification
	# cannot hide a feature a single package forgets to enable.
	cargo hack check --workspace --all-targets --keep-going

	# requires: cargo install cargo-shear
	cargo shear

	# requires: cargo install cargo-sort
	cargo sort --workspace --check

	just check-python-docs

	# Check JavaScript/TypeScript with biome
	bun install
	bun run check
	bun run --filter '*' check
	bun js/common/check-docs.ts

# Check docstrings in the handwritten bindings, including public names re-exported from private modules.
check-python-docs:
	#!/usr/bin/env bash
	set -eu
	cd py/web-transport/python/web_transport
	ruff check .
	# Ruff skips D1 in private modules. Give their contents public filenames for this check.
	for file in _[!_]*.py; do
	    ruff check --config ../../pyproject.toml --stdin-filename "${file#_}" - < "$file"
	done

# Check every feature combination; slow, so the nightly workflow runs it instead of `just check`.
check-powerset: check-lock
	# requires: cargo install cargo-hack
	cargo hack check --feature-powerset --workspace --keep-going --exclude web-transport-node --exclude web-transport-iroh
	# Iroh's features only forward to iroh and gate no code here, so its powerset
	# (36 runs) would test iroh's feature combinations rather than ours. Move it
	# back into the powerset if it gains `cfg(feature)` code.
	cargo hack check --each-feature -p web-transport-iroh --keep-going
	cargo hack check --feature-powerset --target wasm32-unknown-unknown -p web-transport --keep-going
	cargo hack check --feature-powerset --target wasm32-unknown-unknown -p web-transport-wasm --keep-going

# Run any CI tests
test: test-rust test-js

[private]
test-rust:
	cargo test --workspace --all-targets --all-features
	cargo test --target wasm32-unknown-unknown -p web-transport --all-targets --all-features
	cargo test --target wasm32-unknown-unknown -p web-transport-wasm --all-targets --all-features

	# --all-targets excludes doctests, so run them separately. These also exercise
	# the rustdoc path, which needs `rustdocflags` in .cargo/config.toml.
	cargo test --workspace --doc --all-features
	cargo test --target wasm32-unknown-unknown -p web-transport --doc --all-features
	cargo test --target wasm32-unknown-unknown -p web-transport-wasm --doc --all-features

[private]
test-js:
	# `check` installs too, but the tests also run on their own.
	bun install
	bun run --cwd js/qmux test
	bun run --cwd js/qmux test:interop
	bun run --cwd js/web-socket-stream test

	# The Node polyfill's tests load its native module.
	bun run --cwd js/web-transport build
	bun run --cwd js/web-transport test

# Run the checks and tests before pushing, then fail if Cargo.lock or the regenerated Node loader differs from HEAD.
# Leaves out the Kotlin, Python, Swift, Node-runtime, and browser tests: they need a JVM, a wheel build, macOS, or Chromium.
# Clippy wraps the Rust test build of workspace crates, linting and compiling each in one pass instead of
# running `just lint` first; build.warnings=deny fails it on any warning, like `-D warnings`.
ci: check-lock check-static
	RUSTC_WORKSPACE_WRAPPER=clippy-driver CARGO_BUILD_WARNINGS=deny just test-rust
	just test-js
	git diff --exit-code HEAD -- Cargo.lock js/web-transport/napi.cjs js/web-transport/napi.d.cts

# Automatically fix some issues.
fix:
	cargo fix --allow-staged --allow-dirty --workspace --all-targets --all-features
	cargo clippy --fix --allow-staged --allow-dirty --workspace --all-targets --all-features

	# Do the same but explicitly use the WASM target.
	cargo fix --allow-staged --allow-dirty --target wasm32-unknown-unknown -p web-transport --all-targets --all-features
	cargo fix --allow-staged --allow-dirty --target wasm32-unknown-unknown -p web-transport-wasm --all-targets --all-features
	cargo clippy --fix --allow-staged --allow-dirty --target wasm32-unknown-unknown -p web-transport --all-targets --all-features
	cargo clippy --fix --allow-staged --allow-dirty --target wasm32-unknown-unknown -p web-transport-wasm --all-targets --all-features

	# requires: cargo install cargo-shear
	cargo shear --fix

	# requires: cargo install cargo-sort
	cargo sort --workspace

	# And of course, make sure the formatting is correct.
	cargo fmt --all

	# Fix JavaScript/TypeScript with biome
	bun install
	bun run fix

# Build and serve the WASM browser harness for manual inspection.
harness port="8080": harness-build
	./dev/serve-harness {{port}}

# Shared build for the interactive page and automated Chromium runner.
harness-build:
	./dev/build-harness

# Execute every harness result row in Chromium; environment failures are errors.
test-browser: harness-build
	bun run test:browser

# Build and exercise generated Swift bindings against the native macOS host library.
test-swift:
	./swift/scripts/check.sh

# Compile a Swift release tarball as a path dependency for macOS and iOS.
test-swift-package archive:
	./swift/scripts/check-package.sh {{quote(archive)}}

# Build and exercise the Linux Kotlin/JVM JAR, including its packaged native library.
test-kotlin:
	./kt/scripts/check.sh

# Delete build artifacts and caches to reclaim disk space. web-transport keeps
# a single root justfile (unlike moq's per-language modules), so the per-language
# cleanups are inlined here. Sweeps the shared caches, then recurses into any
# agent worktrees under .claude/worktrees/.
clean:
	#!/usr/bin/env bash
	set -euo pipefail

	# Rust: workspace target dir (also used by maturin for the Python build).
	cargo clean

	# JS/TS: node_modules, bundler output, tsbuildinfo caches.
	find . -name .claude -prune -o \
		-type d \( -name node_modules -o -name dist -o -name out -o -name pkg \) \
		-prune -exec rm -rf {} +
	find . -name .claude -prune -o -type f -name '*.tsbuildinfo' -exec rm -f {} +

	# Python: virtualenv, build output, generated uniffi bindings, caches.
	rm -rf py/web-transport/.venv py/web-transport/dist \
		py/web-transport/python/web_transport/_uniffi
	find . -name .claude -prune -o -type d -name __pycache__ -prune -exec rm -rf {} +
	find . -name .claude -prune -o -type f -name '*.pyc' -exec rm -f {} +

	# Kotlin: gradle build dirs + generated bindings/native libs.
	find . -name .claude -prune -o -type d \( -name build -o -name .gradle -o -name .kotlin \) -prune -exec rm -rf {} +
	rm -rf kt/local.properties \
		kt/web-transport/src/jvmAndAndroidMain/kotlin/uniffi \
		kt/web-transport/src/jvmMain/resources \
		kt/web-transport/src/androidMain/jniLibs

	# Swift: SPM caches and optional developer-generated bindings/XCFramework.
	rm -rf swift/.build swift/.swiftpm swift/Package.resolved \
		swift/Sources/WebTransportFFI/Generated.swift swift/WebTransportFFI.xcframework

	# FFI: per-host staticlib/bindings output.
	rm -rf rs/web-transport-ffi/dist

	# Caches not owned by any one language: nix build result, direnv, wrangler.
	rm -rf result .direnv
	find . -name .claude -prune -o -type d -name .wrangler -prune -exec rm -rf {} +

	# Reclaim Nix store space too, if Nix is installed.
	if command -v nix-collect-garbage &> /dev/null; then nix-collect-garbage -d; fi

	# Agent worktrees each carry their own artifacts. Worktrees don't nest, so
	# this recurses exactly one level. Tolerate stale worktrees on branches that
	# predate this recipe.
	for wt in .claude/worktrees/*/; do
		[ -f "${wt}justfile" ] || continue
		echo "==> cleaning ${wt}"
		(cd "$wt" && just clean) || echo "    (skipped: just clean failed in ${wt})"
	done
