[![crates.io](https://img.shields.io/crates/v/web-transport-proto)](https://crates.io/crates/web-transport-proto)
[![discord](https://img.shields.io/discord/1124083992740761730)](https://discord.gg/FCYF3p99mr)

# web-transport-proto
The gritty WebTransport protocol implementation.
Not meant to be used directly, but as a dependency for the [Quinn](../web-transport-quinn), [Noq](../web-transport-noq), [Quiche](../web-transport-quiche), and [Iroh](../web-transport-iroh) backends.
[QMux](../qmux) also uses its shared framing primitives, including QUIC variable-length integers.

## Handshake compatibility

Rust backends advertise draft 15/16 `SETTINGS_WT_ENABLED` alongside legacy
settings, including draft 14's one-session limit for Safari. Servers accept
both `webtransport` and `webtransport-h3`. Clients use `webtransport-h3` only
when the server sends `SETTINGS_WT_ENABLED = 1`. A value above one closes the
connection with `H3_SETTINGS_ERROR`. When using the codec directly, call
`ConnectRequest::with_peer_settings` before `encode` or `write` to select the
token. New requests default to `webtransport`.

When decoding a CONNECT request, `ConnectRequest::decode` and `ConnectRequest::read`
require a host and optional port in `:authority`, without userinfo. The `:path`
must start with `/` and may include a query. Neither field may contain whitespace
or a fragment.

This covers HTTP/3 negotiation for a single session. Rust clients can connect
to webtransport-go v0.12 servers. Rust endpoints omit WebTransport flow-control
settings and the QUIC `reset_stream_at` transport parameter, so peers requiring
that parameter (including webtransport-go clients) cannot connect.

## Frame limits

CONNECT requests and responses accept a HEADERS payload and decoded field section
of at most 16 KiB. Decoded size counts every field line as its name and value
lengths plus 32 bytes, including repeated names. Literal and Huffman expansion
stop at the remaining budget, and an oversized declared HEADERS length is
refused before its payload is buffered. Encoding a request or response whose
field section exceeds the limit is refused before anything is written. All of
these paths report `ConnectError::FieldSectionTooLarge`.

`Settings::enable_webtransport` advertises this bound through
`MAX_FIELD_SECTION_SIZE`. SETTINGS, capsule, and GREASE frames retain their
64 KiB payload bound.

Encoding measures field sections and SETTINGS pairs before writing them directly
into the destination. Async writes allocate one frame buffer at its measured size.
Huffman decoding borrows contiguous encoded strings and coalesces fragmented
ones for the existing decoder. Decoding keeps owned header strings; synchronous decoding borrows the frame, and
async reads buffer only the bounded payload without consuming the next frame.

Run `cargo bench -p web-transport-proto --bench buffering` to measure allocations,
reallocations, requested allocation bytes and encode boundary copies for CONNECT
and SETTINGS. It covers header count, value size, Huffman strings, borrowed and
owned input, and partial async writes. Fixture and runtime setup are excluded.
The CSV records allocation totals and the iteration count without rounding.
`largest_encode_slice` is the largest `put_slice` into caller-provided storage,
not a count of all internal memory copies. Requested bytes include every allocation
and reallocation request, not peak live memory; header map order can affect buffer
growth. Timing includes allocation instrumentation and is diagnostic, not a gate.
The benchmark also runs under the existing `just test` all-targets check.

## CONNECT response headers

`ConnectResponse` uses the same `http::HeaderMap` representation and
`with_header` / `with_headers` builders as `ConnectRequest`. `with_header` and
`HeaderMap::append` preserve repeated field values in their original order for
each name; `with_headers` replaces existing values for names present in its map.
Read repeated values with `headers.get_all(name)` rather than `headers.get(name)`.

```rust
use web_transport_proto::{ConnectResponse, http::{header, HeaderValue, StatusCode}};

let response = ConnectResponse::new(StatusCode::FORBIDDEN)
    .with_header(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))
    .with_header(header::SET_COOKIE, HeaderValue::from_static("a=1; Secure"))
    .with_header(header::SET_COOKIE, HeaderValue::from_static("b=2; Secure"));
```

`status` and `protocol` own `:status` and `wt-protocol`. The encoder also manages
`sec-webtransport-http3-draft: draft02` for legacy peers. Generic response headers
containing either managed ordinary field return `ConnectError::ReservedHeader`,
even when their value agrees with the typed field. Request encoding rejects a
generic `wt-available-protocols` entry for the same reason. Pseudo-headers cannot
be inserted into `HeaderMap`. Encoding validates the entire response before
writing bytes, including the existing 16 KiB encoded and decoded size bounds.
QPACK encoding supports visible ASCII header values, with internal tabs allowed;
non-ASCII UTF-8 values such as `Montréal` (whichever `http` 1.x release resolves) and,
for responses, leading/trailing whitespace return `ConnectError::InvalidHttpHeaderValue`
when encoding or decoding; bytes that are not UTF-8 fail earlier with a QPACK error.

`decode` and `read` return well-formed responses of any status. Native consumers
establish sessions only for 200 and retain the complete response in a structured
rejection error otherwise. Missing, repeated or misplaced status fields, unknown
pseudo-headers, repeated selected-protocol fields, invalid structured protocol
values and malformed ordinary fields return a protocol error. Decoding and
reading consume exactly one HEADERS frame, including rejections and malformed
field sections. Both request and response debug output redact header values by
default, so diagnostic code must deliberately select fields to print.

### Backend rejections

`ConnectResponse::default()` is a 200 response. Quinn, Noq and iroh
`ConnectError::ErrorStatus`, and Quiche `h3::ConnectError::Status`, carry the
complete `Box<ConnectResponse>`: match `response.status` for the code and
`response.headers` for diagnostics. Their server `reject` methods accept
`impl Into<ConnectResponse>`, so a status code or a header-bearing response both
work. Quinn, Noq and iroh wait for response acknowledgement or the peer to stop
reading before releasing the handshake, so a final connection drop cannot discard
queued headers. Quiche waits for the rejected stream to retire. All native rejection futures
also complete if the peer terminates the connection; an unresponsive peer can
hold them until the transport idle timeout, so cancel the future to impose an
application deadline.

Request decoding rejects duplicate, unknown and misplaced pseudo-headers.
Repeated `wt-available-protocols` lines are combined as a structured list before
parsing, retaining all offered protocols in order.

The wire format is standard HTTP/3 HEADERS with static/literal QPACK and no
extension or setting. Repeated ordinary lines are preserved rather than collapsed.
