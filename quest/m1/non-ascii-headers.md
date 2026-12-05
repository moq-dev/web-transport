# [XS] Reject non-ASCII CONNECT header values whatever the http version

## Goal

web-transport-proto rejects CONNECT request and response header values containing non-ASCII UTF-8 with `InvalidHttpHeaderValue`, whichever `http` 1.x release resolves, and a test pins that. Values that aren't UTF-8 at all already fail earlier, in QPACK decoding, with `QpackError`; that stays.

## Plan

http 1.6's `HeaderValue::from_str` rejects non-ASCII, while 1.5 accepted it. The manifests say `http = "1"`, so decoding in `connect.rs` (`ConnectRequest` and response decoding) currently depends on the resolved version.

Settled in the 2026-12-04 import interview: keep rejecting, as an explicit check in our decoder (rejected: accept again with `HeaderValue::from_bytes`). The encoder already refuses such values through `to_str()`, RFC 9110 treats obs-text as obsolete, browsers send no custom headers, and moq-dev/moq ships the rejecting behavior. Document the rule on the header accessors, and test both a request and a response carrying `Montréal`.

## Closes

- [#606](https://github.com/moq-dev/web-transport/issues/606) - http 1.6 rejects non-ASCII CONNECT header values
