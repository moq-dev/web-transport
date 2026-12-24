[![crates.io](https://img.shields.io/crates/v/web-transport-noq)](https://crates.io/crates/web-transport-noq)
[![docs.rs](https://img.shields.io/docsrs/web-transport-noq)](https://docs.rs/web-transport-noq)
[![discord](https://img.shields.io/discord/1124083992740761730)](https://discord.gg/FCYF3p99mr)

# web-transport-noq
A wrapper around the Noq API (a Quinn fork), abstracting away the annoying HTTP/3 internals.
Provides a QUIC-like API but with web support!

See the [package and backend selection guide](../../PACKAGE-SELECTION.md) for alternatives and integration boundaries.

## WebTransport
[WebTransport](https://developer.mozilla.org/en-US/docs/Web/API/WebTransport_API) is a new web API that allows for low-level, bidirectional communication between a client and a server.
It's [available in the browser](https://caniuse.com/webtransport) as an alternative to HTTP and WebSockets.

WebTransport is layered on top of HTTP/3 which itself is layered on top of QUIC.
This library hides that detail and exposes only the QUIC API, delegating as much as possible to the underlying QUIC implementation (Noq, a Quinn fork).

QUIC provides two primary APIs:

## Streams

QUIC streams are ordered, reliable, flow-controlled, and optionally bidirectional.
Both endpoints can create and close streams (including an error code) with no overhead.
You can think of them as TCP connections, but shared over a single QUIC connection.

See [stream closure](../web-transport-trait/README.md#stream-closure) for the
results of `stopped()`, `received_reset()` and the stream traits' `closed()`.

## Datagrams

QUIC datagrams are unordered, unreliable, and not flow-controlled.
Both endpoints can send datagrams below the MTU size (~1.2kb minimum) and they might arrive out of order or not at all.
They are basically UDP packets, except they are encrypted and congestion controlled.

# Usage

Use `ClientBuilder::new().with_system_roots()?` to build a reusable client,
then call `client.connect(url).await?` to establish a session. Clones share the
client's endpoints. The first connection to each address family binds an
IPv4 `0.0.0.0:0` or IPv6-only `[::]:0` socket. IPv4-mapped IPv6 destinations
use IPv4. Socket setup failures are returned by `connect`, so building a client
does not require IPv6 support or a running async runtime. Both sockets use the
runtime present at construction, or at the first connection if constructed
outside a runtime. Keep that runtime alive while using the client.

`with_system_roots()` verifies server certificates with
[rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier),
so the operating system's trust store decides, including enterprise-installed
roots and revocation where the platform supports it. It returns an error when the
verifier cannot load a trust store, such as on a Linux host with no CA
certificates installed.

On Android, the verifier needs the application `Context`. If the application has
not [initialized the verifier](https://github.com/rustls/rustls-platform-verifier#android),
`with_system_roots()` initializes it from the current `Application`, and returns an
error when it cannot, such as before the `Application` exists or when no `jni` 0.22
`JavaVM` is registered in the process. The application must bundle the verifier's
Kotlin component either way. This crate leaves noq's `platform-verifier` feature
off. `noq::ClientConfig::try_with_platform_verifier` also needs Noq's ring or
aws-lc-rs feature; without them, build the verifier on this crate's provider as
the manual setup below shows.

For an existing `noq::ClientConfig`, `Client::new(endpoint, config)` keeps
the caller's endpoint and address handling. Set its ALPN to `h3`.

See the [examples](examples) for certificate setup and server construction.

## Crypto and migration

TLS uses the process-wide rustls provider if one is installed, otherwise
[rind-rustls](https://github.com/kixel-ai/rind/tree/main/rind-rustls). Stateless
resets and handshake tokens always use rind. The normal and build
dependency graph contains no ring or aws-lc-rs; aws-lc-rs is a development dependency for
interop tests. The `ring` and `aws-lc-rs` crate features have been removed.

rind supports x86_64, aarch64 and 32-bit ARM, with no runtime CPU check.
`Client::default()` unwraps `with_system_roots()` and panics when it fails, such as
on a host with no CA certificates; use `ClientBuilder::new().with_system_roots()` to
handle the error.

Manually configured endpoints keep Noq's `crypto::rustls` types, including
`QuicClientConfig::try_from` and `HandshakeData`. The provider must include
TLS13_AES_128_GCM_SHA256, which QUIC requires for initial packets. Use
`crypto::server_config(Arc::new(crypto))?` instead of `noq::ServerConfig::with_crypto`,
and `noq::Endpoint::new` with `crypto::endpoint_config()?` instead of
`Endpoint::client` or `Endpoint::server`. Those Noq convenience methods, and
`EndpointConfig::default`, require Noq's ring or aws-lc-rs feature.
`crypto::sha256()` now returns a `Result`.

```rust,no_run
# #[tokio::main]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
use std::sync::Arc;
use web_transport_noq::{crypto, noq};

let provider = crypto::default_provider();
let verifier = rustls_platform_verifier::Verifier::new(provider.clone())?;

let mut tls = rustls::ClientConfig::builder_with_provider(provider)
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(verifier))
    .with_no_client_auth();
tls.alpn_protocols = vec![web_transport_noq::ALPN.as_bytes().to_vec()];
let tls = noq::crypto::rustls::QuicClientConfig::try_from(tls)?;
let endpoint = noq::Endpoint::new(
    crypto::endpoint_config()?,
    None,
    std::net::UdpSocket::bind("0.0.0.0:0")?,
    Arc::new(noq::TokioRuntime),
)?;
let client = web_transport_noq::Client::new(endpoint, noq::ClientConfig::new(Arc::new(tls)));
# Ok(())
# }
```

On Android, initialize rustls-platform-verifier before a manually configured
client's first handshake; unlike `with_system_roots()`, this path does not check it.

`crypto::ResetKey` and `crypto::TokenKey` accept persistent secrets, each with at
least 32 bytes of entropy, for endpoints whose reset and Retry tokens must survive
restarts: pass them to `EndpointConfig::new` and `ServerConfig::new`.

## Transport configuration

`ClientBuilder::with_transport_config` and `ServerBuilder::with_transport_config` take a
`noq::TransportConfig`. When omitted, the builders use `default_transport_config()`:
Noq's defaults with a finite connection receive window. An explicit `LowLatency` or
`Throughput` congestion choice overrides only the configuration's congestion
controller, regardless of builder call order.

### Connection receive window

`default_transport_config()` limits each connection to `DEFAULT_RECEIVE_WINDOW`
(10 MB) of stream data that the application has not read, where Noq alone sets no
limit. A configuration passed to `with_transport_config` replaces this one, so its
own `receive_window` applies, including Noq's unbounded default. Start from
`default_transport_config()` to keep the limit.

**Unread streams can stall the whole session.** Each stream can hold up to 1.25 MB
(Noq's `stream_receive_window`), so 8 full unread streams use up the 10 MB and block
every other stream, including new ones and the HTTP/3 control and CONNECT streams.
Datagrams are unaffected. Reading an unread stream or calling `stop()` on it
recovers its share. Noq announces freed space only once it reaches an eighth of the
window, so freeing less than that may not unblock the peer.

Quinn's README covers [throughput](../web-transport-quinn/README.md#connection-receive-window);
Noq's flow control uses the same rules.

## Handshake timeout

`Server::accept` closes a client's connection when its handshake (QUIC, the HTTP/3 SETTINGS exchange and the CONNECT request) takes longer than 30 seconds. Use `with_handshake_timeout` on `ServerBuilder` or `Server` to change the limit, or pass `None` to remove it.

Handshakes only progress inside `Server::accept`, so only that time counts: a slow accept loop does not drop healthy clients. QUIC's idle timeout still applies in between.

## API
The `web-transport-noq` API is almost identical to the Noq API, except that [Connection](https://docs.rs/noq/latest/noq/struct.Connection.html) is called [Session](https://docs.rs/web-transport-noq/latest/web_transport_noq/struct.Session.html).

When possible, `Deref` is used to expose the underlying Noq API.
However some of the API is wrapped or unavailable due to WebTransport limitations.
- Streams expose the underlying QUIC stream ID through `quic_id()`; its index need not be consecutive, since HTTP/3 and other sessions share the connection.
- Error codes are not full VarInts (62-bits) and significantly smaller.

A clean FIN on the HTTP/3 CONNECT stream without a close capsule reports
`WebTransportError::Closed(0, "")`. Malformed or interrupted capsule data reports
`WebTransportError::CapsuleError`, while an already closed native connection retains
its connection error. Explicit local `close` remains `ConnectionError::LocallyClosed`.
`WebTransportError::CapsuleError(String)` adds a diagnostic variant to the public
enum; exhaustive matches must handle it. Dropping a receive stream sends
application code 0 in the session's code space, preserving raw QUIC code 0 for raw sessions.

Session clones share ownership of the connection. Dropping the final `Session`
closes it immediately, including raw QUIC sessions, even if streams or native
`noq::Connection` handles remain. Keep a `Session` clone while using those handles.
Call `close` explicitly to send a best-effort close capsule; its entire graceful
close is bounded by three round trips (at least 100 ms), including flow-controlled
writes, and continues if the final Session is dropped. The first close wins.

Cancelling the graceful-close task, including before its first poll or during
runtime shutdown, closes the native connection and requests waiter wakeups
synchronously, then cancels the capsule reader. The capsule carries the full
UTF-8 reason; the native fallback carries a prefix of at most 16 bytes at a character
boundary. Already observed native errors are preserved. Peer delivery, endpoint
draining and execution of awakened tasks require a live runtime. Forgotten
futures, non-yielding tasks and process abort are outside this guarantee.

Raw QUIC stream reset and stop codes are sent unchanged, matching Quinn and Iroh.
Raw receivers also accept HTTP/3-mapped codes from older peers. HTTP/3 stream codes
continue to use the reserved WebTransport mapping, including code 0 on receive drop.

## CONNECT response metadata

`Request::respond` and `Request::reject` accept a
[`proto::ConnectResponse`](../web-transport-proto/README.md#connect-response-headers)
with ordinary headers, including repeated values.
Inspect successful headers with `Session::response()`. A rejected CONNECT
is a structured `ConnectError::ErrorStatus(Box<ConnectResponse>)` error; inspect
`response.status` and `response.headers.get_all(name)`. The response stays inside
the backend's `ClientError`, with no string conversion needed. Raw QUIC has no
CONNECT response.
