# WebTransport (Swift)

A Swift wrapper around the [web-transport-ffi](../rs/web-transport-ffi) UniFFI bindings for [WebTransport over HTTP/3](https://datatracker.ietf.org/doc/draft-ietf-webtrans-http3/).

See the [package and backend selection guide](../PACKAGE-SELECTION.md) for alternatives and integration boundaries.

## Install

Requires Swift 5.9 or later and macOS 12 or iOS 16 or later.

Download `web-transport-ffi-<version>-swift.tar.gz` from a
[web-transport-ffi release](https://github.com/moq-dev/web-transport/releases)
that includes the bundled XCFramework. Extract it and rename the extracted
directory to `Vendor/WebTransport` in your project. The archive includes the
generated Swift bindings and native libraries for macOS, iOS and iOS Simulator.

Add the local package to your `Package.swift` and its product to your target:

```swift
dependencies: [.package(path: "Vendor/WebTransport")],
targets: [
    .target(name: "MyApp", dependencies: [
        .product(name: "WebTransport", package: "WebTransport"),
    ]),
]
```

Use `import WebTransport` to access the generated API, including `Client` and `Session`.

## Echo client

Call `try await echo(url: "https://localhost:4433/echo")` with a server that
echoes a bidirectional stream after FIN and accepts a one-way stream and a datagram.

```swift
import Foundation
import WebTransport

func echo(url: String, config: ClientConfig = ClientConfig()) async throws {
    let client = try Client(config: config)
    do {
        defer { try? client.close(code: 0, reason: "done") }
        let session = try await client.connect(url: url)
        do {
            defer { session.close(code: 0, reason: "done") }
            let data = Data("hello".utf8)
            let stream = try await session.openBi()
            try await stream.send.write(data: data)
            try await stream.send.finish()
            let reply = try await stream.recv.readToEnd(limit: 1024)
            print(String(decoding: reply, as: UTF8.self))

            let send = try await session.openUni()
            try await send.write(data: data)
            try await send.finish()
            if UInt64(data.count) <= session.maxDatagramSize() {
                try session.sendDatagram(data: data)
            }
        }
        await session.waitClosed()
    } catch let error as WebTransportError {
        print("WebTransport failed: \(error)")
        throw error
    }
    await client.waitClosed()
}
```

Each `defer` initiates shutdown at the end of its scope, even on error. On
success, wait for the session to finish closing before closing the client.
Transport failures throw `WebTransportError`. Datagrams are unreliable.
`maxDatagramSize()` reports the current byte limit, which can grow as the path
MTU is discovered. Python caches the first value.

Omit `congestionControl` or pass `nil` in `ClientConfig` or `ServerConfig` to
use the transport default. An explicit choice such as `.throughput` overrides it.

Servers drop clients that take longer than 30 seconds to complete their handshake.
Set `handshakeTimeoutSecs` in `ServerConfig` to change the limit, or to `nil` to
remove it. Only time spent waiting in `accept()` counts, so a slow accept loop does
not drop healthy clients.

## Certificate verification

Without `serverCertificateHashes` or `noCertVerification`, clients verify servers with
the operating system's trust store, on iOS and macOS through the Security framework,
using [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier).

To pin a self-signed certificate instead, obtain the leaf certificate from
a trusted source and pass its DER bytes to `pinned`. Use the returned config
with `echo`. The pin is the raw SHA-256 digest, not a hex string.

```swift
import CryptoKit

func pinned(_ leafDER: Data) -> ClientConfig {
    ClientConfig(serverCertificateHashes: [Data(SHA256.hash(data: leafDER))])
}
```

## Session lifetime

Keep the Session object alive while using its streams. Streams do not retain the Session: releasing the final Session reference closes the connection, even if stream objects remain. A helper that returns streams must also return or retain their Session. An explicit close already underway keeps its bounded graceful close after the Session is released; awaiting closure lets it finish, but a timeout can prevent capsule delivery.

Swift can release a local after its last use, before its lexical scope ends. For async stream work, put `defer { withExtendedLifetime(session) {} }` in the scope that awaits the stream operations. This uses [`withExtendedLifetime`](https://developer.apple.com/documentation/swift/withextendedlifetime(_:_:)) at scope exit to retain the Session across those awaits. Close the Session explicitly when finished.

## Cancellation

Cancelling a Swift `Task` does not interrupt a call it is awaiting, because UniFFI
[does not forward cancellation](https://github.com/mozilla/uniffi-rs/issues/2771) to Rust.
A pending `accept()` keeps waiting and still returns the next request, so handle or
reject that request, or close the server to end the wait.

## Unread streams

Each session buffers at most 10 MB of stream data you have not read. The limit is not
configurable. At that point the peer cannot send on any stream, so read every
incoming stream or `stop` it; see
[the receive window](../rs/web-transport-quinn/README.md#connection-receive-window) for details.

## Local development

On macOS, from the repository root:

```sh
just test-swift
# Or, without Just:
./swift/scripts/check.sh
```

Requires the Swift 5.9+ toolchain, Rust/Cargo, Python 3, OpenSSL and Apple's
`install_name_tool` and `codesign` on `$PATH`. Unsupported hosts and missing tools are errors.
With the Nix development shell available, use `nix develop --command just test-swift`;
the Apple tools must still be installed on the host.

The command builds the native host library in release mode, generates bindings
from it, and stages an isolated Swift package under `.tmp/`. The package compiles
the generated Swift API and the wrapper, links that run's dynamic library, and
checks its loaded path at runtime. Tests open a loopback client/server session,
exchange bidirectional and unidirectional streams and datagrams, check FIN/EOF
and structured errors, and explicitly close sessions and endpoints. Test-only
credentials are generated for each run; the loopback client pins the generated certificate.

Staged packages and credentials are removed on success, failure or runtime
cancellation after stopping the test process group. Test output remains in
`.tmp/swift-test-results/`, with xUnit results for completed runs. Runtime execution
fails after 120 seconds if a native call hangs, allowing five seconds for graceful
termination before forcing exit. Interrupted runs may have partial logs and no XML;
unbuffered phase messages identify the last lifecycle operation. The command leaves `Package.swift` and
developer-generated bindings untouched.
It does not publish or test the release XCFramework platform matrix or iOS simulators.

To check a locally assembled release archive with Xcode, build an external
executable for macOS and iOS that imports the wrapper and references the generated `Client`:

```sh
nix develop --command just test-swift-package release-out/web-transport-ffi-*-swift.tar.gz
```

## Layout

```text
swift/
  Package.swift                       Release manifest referencing the bundled XCFramework
  WebTransportFFI.xcframework/        Native libraries and web_transportFFI C module (release only)
  Sources/
    WebTransport/                     Ergonomic shim re-exporting WebTransportFFI
    WebTransportFFI/                  UniFFI-generated Swift (populated in release packages, gitignored)
  Tests/WebTransportTests/            Package tests (included in release archives)
  Tests/HostTests/                    macOS host runtime tests (check.sh only)
  scripts/                            check.sh, package.sh, check-package.sh
```

## Rejection diagnostics

The generated `WebTransportError.SessionRejected` case includes the HTTP status,
selected protocol, and `headers`, a sequence of `HttpHeader` field lines with
lowercase names and byte values. Repeated names retain all values.

Generated `SessionRequest.reject` accepts defaulted `headers` (`HttpHeader`
field lines) and `protocol` arguments alongside the status code. The selected protocol must have been offered by the peer;
malformed or reserved generic fields fail before consuming the request.

## Native crypto

The native library follows web-transport-quinn's TLS provider selection and supported
CPUs; see [its crypto section](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#crypto).
