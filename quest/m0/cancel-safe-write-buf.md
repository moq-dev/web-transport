# [S] Preserve unsent bytes when cancelling Noq and Iroh writes

## Goal

Callers that cancel a blocked `SendStream::write_buf` and retry with the same buffer must deliver every byte exactly once on Noq and Iroh.

## Plan

The [backend conformance work](https://github.com/moq-dev/web-transport/pull/663) found that both trait implementations call `copy_to_bytes` on the entire first chunk before awaiting Noq's non-cancel-safe `write_chunk`. When flow control blocks a write, dropping the future loses the unaccepted suffix from the caller's buffer. Iroh 1.7 re-exports Noq's send stream.

Reproduce with a small receive window and a larger source buffer. Poll until blocked, cancel, drain the accepted prefix, then resume and verify the exact payload. Use the trait's default `write_buf` as Quinn does, keeping the owned `write_chunk` fast path.
