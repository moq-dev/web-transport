# web-transport-rs

[![PyPI](https://img.shields.io/pypi/v/web-transport-rs)](https://pypi.org/project/web-transport-rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](https://github.com/moq-dev/web-transport/blob/main/LICENSE-MIT)

Python bindings for [web-transport-quinn](https://docs.rs/web-transport-quinn/) — a pure-Rust WebTransport library built on QUIC.

See the [package and backend selection guide](https://github.com/moq-dev/web-transport/blob/main/PACKAGE-SELECTION.md) for alternatives and integration boundaries.

## Features

- **Server and client** — one session per connection, no HTTP/3 pooling complexity
- **Streams** — bidirectional and unidirectional, with backpressure
- **Datagrams** — unreliable, low-latency messaging
- **Certificate pinning** — connect to self-signed servers by hash
- **Async-native** — built for `asyncio`, works with `async with` and `async for`
- **Rust core** — shared UniFFI bindings with a thin, typed Python wrapper

## Installation

```bash
pip install web-transport-rs
```

Requires Python 3.12+. Prebuilt wheels are available for Linux, macOS, and Windows.

Both `Client` and `Server` use the transport default when `congestion_control` is
omitted or set to `"default"`. Use `"throughput"` or `"low_latency"` to override it.

`Server` drops clients that take longer than 30 seconds to complete their handshake.
Set `handshake_timeout` to change the limit in seconds, or to `None` to remove it.
Only time spent waiting in `accept()` counts, so a slow accept loop does not drop
healthy clients.

## Quick start: Echo server

```python
import asyncio
import web_transport

async def main():
    cert, key = web_transport.generate_self_signed(["localhost"])

    async with web_transport.Server(
        certificate_chain=[cert],
        private_key=key,
        bind="[::]:4433",
    ) as server:
        print(f"Listening on {server.local_addr}")
        print(f"Certificate hash: {web_transport.certificate_hash(cert).hex()}")

        async for request in server:
            session = await request.accept()
            asyncio.create_task(handle(session))

async def handle(session: web_transport.Session):
    async with session:
        send, recv = await session.accept_bi()
        async with send:
            data = await recv.read()
            await send.write(data)

asyncio.run(main())
```

## Quick start: Client

```python
import asyncio
import web_transport

async def main():
    async with web_transport.Client(no_cert_verification=True) as client:
        session = await client.connect("https://localhost:4433")

        async with session:
            send, recv = await session.open_bi()
            async with send:
                await send.write(b"Hello, WebTransport!")
            response = await recv.read()
            print(response)

asyncio.run(main())
```

## Certificate verification

Without `server_certificate_hashes` or `no_cert_verification`, `Client()` verifies
servers with the operating system's trust store through
[rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier):
the Security framework on macOS, CryptoAPI on Windows, and the system CA bundle on
Linux. Construction fails on Linux when no system CA certificate can be loaded.

## Session lifetime

Keep the Session object alive while using its streams. Streams do not retain the Session: releasing the final Session reference closes the connection, even if stream objects remain. A helper that returns streams must also return or retain their Session. An explicit close already underway keeps its bounded graceful close after the Session is released; awaiting closure lets it finish, but timeout or cancellation can prevent capsule delivery.

## Unread streams

Each session buffers at most 10 MB of stream data you have not read. The limit is not
configurable. At that point the peer cannot send on any stream, so read every
incoming stream or `stop()` it; see
[the receive window](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#connection-receive-window) for details.

## API overview

Reject with ordinary response headers, retaining repeated values:

```python
await request.reject(403, headers=[("set-cookie", b"a=1"), ("set-cookie", b"b=2")])
```

`reject` also accepts keyword-only `protocol` when the peer offered a subprotocol.
Malformed or reserved generic fields raise `ValueError` before consuming the request.

| Name | Description |
|---|---|
| `Server` | Listens for incoming WebTransport sessions |
| `SessionRequest` | Inspect and accept/reject incoming sessions |
| `Client` | Opens outgoing WebTransport sessions |
| `Session` | Established session — open streams, send datagrams |
| `SendStream` | Write to a QUIC stream |
| `RecvStream` | Read from a QUIC stream |
| `generate_self_signed()` | Create a self-signed certificate and private key (DER bytes) |
| `certificate_hash()` | SHA-256 fingerprint of a DER-encoded certificate |

`Server` and `Client` accept DER-encoded `bytes` for certificates and keys, so you can use any TLS library (e.g. [`cryptography`](https://cryptography.io/)) to generate or load them.

Transport errors inherit from `web_transport.WebTransportError`; invalid arguments raise `ValueError` or `OverflowError`. See the [typed Python wrapper](https://github.com/moq-dev/web-transport/blob/main/py/web-transport/python/web_transport/__init__.py) for the full API reference.

## Certificate pinning

Connect to servers with self-signed certificates by pinning their SHA-256 hash:

```python
cert_hash = web_transport.certificate_hash(cert)  # or bytes.fromhex("ab12cd34...")

async with web_transport.Client(
    server_certificate_hashes=[cert_hash],
) as client:
    session = await client.connect("https://localhost:4433")
```

## Datagrams

Send and receive unreliable datagrams over an established session:

```python
session.send_datagram(b"ping")
data = await session.receive_datagram()
```

The maximum payload size is available via `session.max_datagram_size`.

## Development

From the repository root, test the installed wheel, including unit tests,
Python client/server integration and headless Chromium interop:

```bash
nix develop --command ./py/web-transport/test-wheel.sh
```

This builds a UniFFI wheel with the release profile used for publishing and installs
it with locked dependencies into a temporary virtual environment. It verifies that
imports come from that installation. It downloads Playwright's Chromium;
Linux browser system dependencies must already be installed. On Ubuntu, pass
`--with-browser-deps` to install them (requires sudo).
Test execution is bounded to 15 minutes; pytest prints Python stacks when a
test runs for 60 seconds. The temporary environment and wheel are removed
on exit, and browser fixtures close their processes. Cargo and browser download
caches remain available for subsequent runs.

Arguments are passed to pytest, and test paths are relative to `py/web-transport`.
To repeat one test until it fails (a warm rebuild takes seconds):

```bash
until ! nix develop --command ./py/web-transport/test-wheel.sh \
    tests/browser_interop/test_error_propagation.py::test_server_close_all_connections; do :; done
```

For editable development:

```bash
# From py/web-transport/ in the monorepo:
uv sync
uv run maturin develop
uv run pytest
```

## License

MIT OR Apache-2.0

## Rejection diagnostics

`SessionRejected` exposes `status_code`, `protocol`, and
`headers: list[tuple[str, bytes]]`. The list preserves repeated field names;
convert it to a dictionary only when losing repeated values is acceptable.

```python
try:
    session = await client.connect(url)
except web_transport.SessionRejected as error:
    print(error.status_code)
    for name, value in error.headers:
        if name == "www-authenticate":
            print(value.decode("ascii"))
```

## Native crypto

The native library follows web-transport-quinn's TLS provider selection and supported
CPUs; see [its crypto section](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#crypto).
