[![crates.io](https://img.shields.io/crates/v/web-transport-iroh)](https://crates.io/crates/web-transport-iroh)
[![docs.rs](https://img.shields.io/docsrs/web-transport-iroh)](https://docs.rs/web-transport-iroh)

# web-transport-iroh

Run [WebTransport] over [iroh](https://github.com/n0-computer/iroh).

WebTransport is a protocol that layers QUIC semantics on top of HTTP/3, which itself is layered on top of QUIC.
This crate allows to perform an HTTP/3 handshake and express WebTransport semantics over iroh connections.
It implements the [`web-transport-trait`] traits for iroh connections and streams.

The crate was originally derived from [`web-transport-quinn`].

See the [package and backend selection guide](../../PACKAGE-SELECTION.md) for alternatives and integration boundaries.

See [stream closure](../web-transport-trait/README.md#stream-closure) for the
results of `stopped()`, `received_reset()` and the stream traits' `closed()`.

## TLS provider

Configure endpoints before passing them to `Client` or accepting connections.

```rust,no_run
use web_transport_iroh::{Client, crypto, iroh::{Endpoint, endpoint::presets}};
async fn example() -> Result<(), Box<dyn std::error::Error>> {
let endpoint = Endpoint::builder(presets::Empty)
    .crypto_provider(crypto::default_provider())
    .bind()
    .await?;
let client = Client::new(endpoint);
client.close().await;
Ok(())
}
```

`crypto::default_provider()` uses the installed rustls provider or
[rind-rustls](https://github.com/kixel-ai/rind) without installing a global
provider. It puts AES-256-GCM ahead of AES-128-GCM for iroh's 32-byte Retry
key and retains AES-128-GCM for QUIC Initial packets. A custom provider needs
both capabilities. ChaCha20-Poly1305 stays first on hosts without hardware AES.

The default features are `metrics` and `portmapper`. Enable `qlog` for QUIC logs.
With iroh's built-in TLS providers disabled, use `presets::Empty` and configure
relays and address lookup as needed.

## Handshake timeout

`H3Request::accept` waits as long as the client keeps the connection open. Bound it
yourself so a stalled client cannot hold the connection. Cancelling it drops the
connection, which closes it unless you kept a clone:

```rust,no_run
use std::time::Duration;
use web_transport_iroh::{iroh::endpoint::Connection, H3Request, Session};
async fn accept(conn: Connection) -> Result<Session, Box<dyn std::error::Error>> {
let request = tokio::time::timeout(Duration::from_secs(30), H3Request::accept(conn)).await??;
Ok(request.ok().await?)
}
```

## Connection receive window

iroh does not limit how much unread stream data a peer can make one connection buffer
unless you set `receive_window`. Outgoing and incoming connections take it separately:
`Client::new` uses iroh's default transport configuration instead of the endpoint's.

```rust,no_run
use web_transport_iroh::{Client, crypto, iroh::{Endpoint, endpoint::{QuicTransportConfig, presets}}};
async fn example() -> Result<(), Box<dyn std::error::Error>> {
let transport = QuicTransportConfig::builder()
    .receive_window(10_000_000u32.into())
    .build();
let endpoint = Endpoint::builder(presets::Empty)
    .crypto_provider(crypto::default_provider())
    .transport_config(transport.clone()) // Connections you accept.
    .bind()
    .await?;
let client = Client::with_transport_config(endpoint, transport); // Connections you open.
client.close().await;
Ok(())
}
```

A full window [stalls every stream](../web-transport-quinn/README.md#connection-receive-window)
until the application reads or stops an unread one.

## Session closure

A peer close capsule reports `WebTransportError::Closed` with its application code
and reason. A clean CONNECT FIN without a capsule reports code 0 and an empty reason.
Malformed capsule data reports `WebTransportError::CapsuleError(String)` and closes
HTTP/3 with H3_MESSAGE_ERROR (0x10e). An existing connection failure keeps its cause.

Dropping a receive stream sends application code 0 in the session's code space:
HTTP/3 maps the code, while raw QUIC sends it unchanged.

## License

Copyright 2025 N0, INC.

This project is licensed under either of

 * Apache License, Version 2.0, ([LICENSE-APACHE](../../LICENSE-APACHE) or
   http://www.apache.org/licenses/LICENSE-2.0)
 * MIT license ([LICENSE-MIT](../../LICENSE-MIT) or
   http://opensource.org/licenses/MIT)

at your option.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

[WebTransport]: https://www.ietf.org/archive/id/draft-ietf-webtrans-overview-11.html
[`web-transport-quinn`]: https://github.com/moq-dev/web-transport/tree/main/rs/web-transport-quinn
[`web-transport-trait`]: https://github.com/moq-dev/web-transport/tree/main/rs/web-transport-trait


## CONNECT response metadata

`H3Request::respond` and `H3Request::reject` accept a
[`proto::ConnectResponse`](../web-transport-proto/README.md#connect-response-headers)
with ordinary headers, including repeated values.
Inspect successful headers with `Session::response()`. A rejected CONNECT
is a structured `ConnectError::ErrorStatus(Box<ConnectResponse>)` error; inspect
`response.status` and `response.headers.get_all(name)`. The response stays inside
the backend's `ClientError`, with no string conversion needed. Raw QUIC has no
CONNECT response.
