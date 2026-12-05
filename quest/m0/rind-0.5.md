# [S] Build web-transport-quinn on rind 0.5

## Goal

`main` compiles again on a fresh resolve: web-transport-quinn requires rind 0.5 and rind-rustls 0.23.5, and the `UnsupportedCpu` errors rind no longer produces are deleted. Non-goal: moving noq or iroh to rind, which [their quests](/quest/a1/rind/README.md) own.

## Plan

There is no committed `Cargo.lock`, so `rind-rustls = "0.23"` resolves to 0.23.4 or later. Since 0.23.4, rind-rustls matches rustls's aws-lc-rs provider item for item: `default_provider()` returns `CryptoProvider`, not a `Result`, and it needs rind 0.4 or later. rind-rustls 0.23.5 requires rind 0.5. The `.map(Arc::new).map_err(..)` in `rs/web-transport-quinn/src/crypto.rs` fails with E0599. That breaks the pre-push hook and any release cut from `main`. The adapter came from [#488](https://github.com/moq-dev/web-transport/pull/488), whose open `0.23` range let the patch release in.

Settled in the 2026-12-04 import interview:

- Require `rind = "0.5"` and `rind-rustls = "0.23.5"`, the newest releases. A floor below 0.23.4 cannot compile.
- rind 0.4 removed `rind::cpu::check()` ("rind needs no runtime CPU check"). Delete `crypto::UnsupportedCpu`, `ConfigError::UnsupportedCpu`, `ClientError::UnsupportedCpu`, and `ServerError::UnsupportedCpu`. `crypto::default_provider()` returns `Provider`. Update their dependents: the FFI mapping in `rs/web-transport-ffi/src/error.rs`, its callers in the FFI, `rs/web-transport` tests, examples, and READMEs, the `Client::default()` panic docs, and the `installed_provider_and_cpu_refusal` test. In the README, drop the refusal sentences but keep the supported-architecture line. This is a breaking (`!`) change; give migration notes.
- rind's HKDF extract and expand return `Result`, which fails only in rind-fips, a feature this crate doesn't enable. Agent recommendation: `expect()` that error, and make `TokenKey::new` and `ResetKey::new` infallible.
- The installed process provider still wins over rind.

## Closes

- [#607](https://github.com/moq-dev/web-transport/issues/607) - Quinn adapter fails to compile with rind-rustls 0.23.4
- [#608](https://github.com/moq-dev/web-transport/issues/608) - build against rind 0.4 / rind-rustls 0.23.4

## Related

- [Rust crates on rind](/quest/a1/rind/README.md) - drops its CPU-refusal plan for the same reason
