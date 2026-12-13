# [M] Print each error once along source chains

## Goal

In every Rust crate here, an error either shows its source in its `Display` or returns it from `source()`, never both. A reporter that walks the chain, such as anyhow's `{:#}`, prints each message once.

## Plan

Many variants combine `#[error("... {0}")]` with `#[from]` or `#[source]`, so a normal session close logs `closed: code=0 reason=` four times. web-transport-quinn has about 30, web-transport-noq about 30, web-transport-quiche about 15, and web-transport-proto, web-transport, and qmux have a few each.

Settled in the 2026-12-04 import interview:

- Cover all Rust crates, not only quinn, since callers switch backends behind one API.
- Pure wrappers that add no context become `#[error(transparent)]`. Variants that add context keep their prefix and drop `{0}`, as the `std::error::Error` docs recommend. A field that isn't a source today, such as `ClientError::IoError`'s or `SessionError::ConnectionError`'s, becomes `#[source]` before its `{0}` goes, so its cause stays visible.
- Types stay unchanged. Display text changes, which is a behavior change without `!`; say so in the changelog. Callers that print only the top-level `Display` lose the cause on context-adding variants.
- The bindings print only the top-level `Display`: the FFI's `err.to_string()` mappers (`rs/web-transport-ffi/src/error.rs`), napi's `Error::from_reason(e.to_string())` (`rs/web-transport-node/src/lib.rs`), and `NapiStreamError::session`, which carries a closed session's code and reason to stream reads and writes. Make them render the whole source chain, so Python, Kotlin, Swift, and Node users keep the cause.
- Add a test that walks the chain of a closed session's error and asserts that no message repeats.

## Closes

- [#587](https://github.com/moq-dev/web-transport/issues/587) - error variants include their source in Display
