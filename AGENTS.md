Cross-platform WebTransport + HTTP/3 + QUIC + QMux library (`rs/` Rust crates, `js/` TypeScript/Bun packages, `py/`/`kt/`/`swift/` bindings generated from `rs/web-transport-ffi`). See `README.md` for the workspace map.

# Commands

CI runs no checks on pull requests, so run these before pushing, inside the Nix dev shell so tooling matches the pinned versions:

```bash
just check  # lint, formatting, compile checks
just test   # Rust and WASM tests
just fix    # auto-fix formatting/lints
just ci     # check and test with fewer compiles (what the pre-push hook runs)
just check-powerset  # every feature combination; not in check or ci, so run it before pushing a Cargo feature change
```

JavaScript/TypeScript uses Bun (never npm, pnpm, or Yarn).

# Rules

- Shared protocol or public API changes must update all affected backends, wrappers, bindings (`py/`, `kt/`, `swift/`), examples, and READMEs in the same PR.
- Keep documentation and examples accurate in the same change that alters behavior. Describe the current design, not its history: migration notes go in the PR description, and a README links to another's section instead of copying it.
- WASM builds require `--cfg=web_sys_unstable_apis` (configured in `.cargo/config.toml`); preserve native and `wasm32` conditional compilation in the platform router.
- Read nested `AGENTS.md` before editing [`rs/`](rs/AGENTS.md), [`js/`](js/AGENTS.md), or [`rs/web-transport-ffi/`](rs/web-transport-ffi/AGENTS.md).

# Upstreams & Downstreams

- **Upstreams**: `kixel-ai/rind` (`rind`, `rind-rustls`) and `kixel-ai/quest`.
- **Downstreams**: `moq-dev/moq` and `kixel-ai/kixel.ai` (private), and transitively `moq-dev/moq.pro` (private), `moq-dev/studio`, `moq-dev/moq.dev`, `moq-dev/hang.live`, and `kixel-ai/code` (private).

Quests: before any work, run `quest context` and follow it, unless this session already holds its rules.
