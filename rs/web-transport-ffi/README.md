# web-transport-ffi

Low-level UniFFI bindings for WebTransport over HTTP/3 (QUIC). Generates Python, Swift, and Kotlin bindings backed by [`web-transport-quinn`](../web-transport-quinn).

For an ergonomic Python API (async context managers, legacy exception hierarchy), see [`web-transport-rs`](https://pypi.org/project/web-transport-rs/) which wraps this package.

See the [package and backend selection guide](../../PACKAGE-SELECTION.md) for alternatives and integration boundaries.

Omitting `congestion_control` in `ClientConfig` or `ServerConfig` selects the
transport default, as does an explicit `CongestionControl::Default`.

`ServerConfig::handshake_timeout_secs` limits how long a client may take to complete
its handshake, 30 seconds by default in the generated bindings. See
[web-transport-quinn](../web-transport-quinn/README.md#handshake-timeout).

Clients lazily share one socket per destination address family: IPv4 uses
`0.0.0.0:0`, IPv6 uses IPv6-only `[::]:0`, and IPv4-mapped IPv6 uses IPv4.
Socket setup errors are returned by `connect`. `close` and final client drop
close both sockets, including pending connections. Call `close` before awaiting
`wait_closed` to prevent new connections while both sockets drain.

On a stream, `wait_closed` returns the peer's stop or reset code, including zero,
or `None` for a clean finish. An invalid code raises `WebTransportError::Protocol`
(`ProtocolError` in Python). Python's `ProtocolError` inherits from `SessionError`,
but an invalid stream code leaves the session open. A local reset or stop raises
`StreamClosedLocally`.

## Certificate verification

With neither `server_certificate_hashes` nor `no_cert_verification`, clients verify
with [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier)
on the crate's crypto provider, so the operating system's trust store decides on
every platform. On Linux, building such a client fails when no system CA
certificate can be loaded.

Android needs the application `Context`. The library exports `JNI_OnLoad`, which
initializes the verifier from `ActivityThread.currentApplication()` when the JVM
loads it with `System.loadLibrary`; a failure is logged and never fails the load.
Each new client retries until initialization succeeds, and a client built before
then trusts the bundled webpki-roots and keeps them. The Kotlin AAR in `kt/`
handles this. If you package the Android library yourself:

- Load it with `System.loadLibrary("web_transport_ffi")` after the `Application`
  exists and before building the first client. JNA alone does not run `JNI_OnLoad`.
- Add rustls-platform-verifier's Kotlin component,
  `org.rustls:rustls-platform-verifier`, at the version of the
  `rustls-platform-verifier-android` crate pinned in `Cargo.toml`, as described in
  [its Android setup](https://github.com/rustls/rustls-platform-verifier#android).
- Keep it, JNA, and the UniFFI bindings from shrinking, as
  [`kt/web-transport/consumer-rules.pro`](../../kt/web-transport/consumer-rules.pro) does.

## Session lifetime

Keep the Session object alive while using its streams. Streams do not retain the Session: releasing the final Session reference closes the connection, even if stream objects remain. A helper that returns streams must also return or retain their Session. An explicit close already underway keeps its bounded graceful close after the Session is released; awaiting closure lets it finish, but timeout or cancellation can prevent capsule delivery.

## Unread streams

Each session buffers at most 10 MB of stream data you have not read. The limit is not
configurable. At that point the peer cannot send on any stream, so read every
incoming stream or `stop` it; see
[the receive window](../web-transport-quinn/README.md#connection-receive-window) for details.

## Building

Run these commands from `rs/web-transport-ffi` with Rust and `jq` installed.

```bash
# On x86-64 Linux, build once and generate Kotlin and Swift bindings.
./build.sh --target x86_64-unknown-linux-gnu
./build.sh --bindings-from dist/x86_64-unknown-linux-gnu/libweb_transport_ffi.so

# On macOS with Xcode and the iOS Rust target installed, build for iOS.
./build.sh --target aarch64-apple-ios
```

Native libraries land in `dist/<target>/` and generated sources in
`dist/bindings/kotlin/` and `dist/bindings/swift/`. Maturin generates the
Python bindings when building the wheel.

## Rejection diagnostics

`WebTransportError::SessionRejected` preserves `status_code`, `protocol`, and
`headers`, a sequence of `HttpHeader { name, value }` field lines. Names are
lowercase and values are bytes; repeated names retain all values. `detail`
contains the diagnostic message without dumping credentials from the headers.

`SessionRequest.reject(status_code = 404, headers = [], protocol = None)` sends
the supplied repeated `HttpHeader` lines through the native rejection path and
waits for delivery or peer termination. The optional protocol must have been
offered by the peer. Managed generic fields, malformed values and oversized
responses are rejected before consuming the request. The defaults apply in the
generated bindings; Rust callers pass every argument.

## Crypto

TLS provider selection and supported CPUs follow
[web-transport-quinn](../web-transport-quinn/README.md#crypto).
