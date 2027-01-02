Cross-platform WebTransport + HTTP/3 + QUIC + QMux library (`rs/` Rust crates, `js/` TypeScript/Bun packages, `py/`/`kt/`/`swift/` bindings from `rs/web-transport-ffi`). See `README.md` for the workspace map.

# Commands

Run inside the Nix dev shell before pushing (`just check`, `just test`, `just fix`, `just ci` for what Kixel Queue runs, and `just check-powerset` before any Cargo feature change). JS/TS uses Bun (never npm/pnpm/Yarn), `bun test` (`*.test.ts`), root Biome config, and `just harness` for real-browser WASM tests.

# Rules

- Shared protocol or public API changes update all affected backends, wrappers, bindings (`py/`, `kt/`, `swift/`), examples, and READMEs in the same PR. Describe current design, not history (link between READMEs instead of copying).
- **Rust (`rs/`):** Preserve the native/`wasm32` split (`--cfg=web_sys_unstable_apis` in `.cargo/config.toml`): never add unconditional `Send` bounds to interfaces supporting browser types, and preserve backend error details callers need.
- **JS/TS (`js/`):** Keep QMux wire changes aligned with `rs/qmux` (run QMux interop tests) and coordinate Node wrapper changes with `rs/web-transport-node`.
- **UniFFI (`rs/web-transport-ffi/`):** Follow `quest context uniffi`. Rust exports do not auto-update handwritten wrappers—keep `py/web-transport/python/web_transport/_uniffi` generated, update `py/web-transport`, `kt/`, and `swift/` (examples, docs, exception translation) in the same PR, and run `py/web-transport/tests/` via `uv` after rebuilding bindings.

# Upstreams & Downstreams

- **Upstreams**: `kixel-ai/rind` (`rind`, `rind-rustls`), `kixel-ai/quest`.
- **Downstreams**: `moq-dev/moq`, and transitively `moq-dev/moq.pro` (private), `moq-dev/studio`, `moq-dev/moq.dev`, and `moq-dev/demos`.

Quests: before any work, run `quest context` and follow it, unless this session already holds its rules.
