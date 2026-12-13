Cross-platform WebTransport + HTTP/3 + QUIC + QMux library (`rs/` Rust crates, `js/` TypeScript/Bun packages, `py/`/`kt/`/`swift/` bindings generated from `rs/web-transport-ffi`). See `README.md` for the workspace map.

# Commands

```bash
just check  # lint, formatting, compile checks
just test   # Rust and WASM tests
just fix    # auto-fix formatting/lints
```

JavaScript/TypeScript uses Bun (never npm, pnpm, or Yarn).

# Rules

- Shared protocol or public API changes must update all affected backends, wrappers, bindings (`py/`, `kt/`, `swift/`), examples, and READMEs in the same PR.
- WASM builds require `--cfg=web_sys_unstable_apis` (configured in repo/CI); preserve native and `wasm32` conditional compilation in the platform router.

# Upstreams & Downstreams

- **Upstreams**: `kixel-ai/rind` (`rind`, `rind-rustls`) and `kixel-ai/quest`.
- **Downstreams**: `moq-dev/moq` and `kixel-ai/kixel.ai` (private), and transitively `moq-dev/moq.pro` (private), `moq-dev/studio`, `moq-dev/moq.dev`, `moq-dev/hang.live`, and `kixel-ai/code` (private).

Quests: before any work, run `quest context` and follow it, unless this session already holds its rules.
