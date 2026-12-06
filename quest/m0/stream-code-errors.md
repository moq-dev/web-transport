# [L] Report a peer's stop or reset as an error, never a clean finish

## Goal

A peer STOP_SENDING or RESET_STREAM always reaches the caller as an error carrying its code, or an invalid-code error when the code is outside the WebTransport range (an HTTP/3 code such as `H3_REQUEST_CANCELLED`, or a GREASE codepoint). This holds for the quinn, noq, and iroh inherent methods, their trait `RecvStream::closed`/`poll_closed`, the `web-transport` router, the FFI (Python, Kotlin, Swift), and Node. A clean finish is the only case that returns `None` or `Ok(())`.

## Plan

Today `stopped()` and `received_reset()` in quinn, noq, and iroh return `Result<Option<u32>, SessionError>` and map an undecodable code to `None`. So every caller reads it as a clean finish: `web_transport::SendStream::closed` and `RecvStream::closed` (`rs/web-transport/src/quinn.rs`), the FFI's `wait_closed` (`rs/web-transport-ffi/src/{send,recv}_stream.rs`), Node's `NapiSendClosed::wait` (`rs/web-transport-node/src/lib.rs`), and quinn's async trait `SendStream::closed`. Separately, the trait `RecvStream::closed`/`poll_closed` in all three does `received_reset()?; Ok(())`, which resolves Ok on any reset, even a valid code. quiche returns `Err(StreamError::Reset(code))` for the same event.

Settled in the 2026-12-06 import interview:

- Error shape: ✅ quinn-shaped errors (rejected: reuse `WriteError`/`ReadError`, non-breaking send-only fix). `stopped()` returns `Result<Option<u32>, StoppedError>` and `received_reset()` returns `Result<Option<u32>, ResetError>`, each mirroring quinn's type of the same name. Connection loss becomes a session-error variant, and an out-of-range code becomes an `InvalidCode` variant carrying the raw code in the same type `InvalidStopped`/`InvalidReset` use. Reason: the current signature has no slot for an invalid code, and these crates mirror quinn's API, so the closest match to quinn wins over reusing error types with unreachable variants. This is a breaking (`!`) change to web-transport-quinn, -noq, and -iroh. Ship it in the same releases as their pending breaks (https://github.com/moq-dev/web-transport/pull/611, https://github.com/moq-dev/web-transport/pull/492, https://github.com/moq-dev/web-transport/pull/493) so callers take one break, and note the migration in each crate's changelog.
- Scope: ✅ fold in the trait `RecvStream::closed`/`poll_closed` fix (rejected: separate quest, leave to the conformance suite). quinn, noq, and iroh return `Err(ReadError::Reset(code))` for a valid reset and `Err(ReadError::InvalidReset(_))` for an invalid one, matching quiche. Reason: the same lines change once `received_reset()` returns `ResetError`, and code written against `web-transport-trait` sees different results per backend today. Before changing it, check moq-dev/moq's callers of `RecvStream::closed` for code that relies on Ok-on-reset, and fix them there if any.
- The FFI and Node keep their error types. Map the new variants onto the errors they already use for `InvalidStopped`/`InvalidReset` (`rs/web-transport-ffi/src/error.rs`, `rs/web-transport-node/src/lib.rs`). Update the `wait_closed` docs, which say `None` means "finished cleanly", only if the wording no longer holds.

Draft https://github.com/moq-dev/web-transport/pull/582 also edits quinn's async trait `SendStream::closed`, to agree with `poll_closed`. Whichever lands second rebases onto the other.

Test each backend with a peer that stops and resets with a valid code, an HTTP/3 code, and a GREASE codepoint, through both the inherent methods and the trait. Add one binding-level case (the FFI or Node) showing an invalid code surfaces as an error.

## Closes

- [#620](https://github.com/moq-dev/web-transport/issues/620) - stopped() and received_reset() read an undecodable stop or reset code as a clean finish
