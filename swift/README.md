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

## Certificate verification

Without `serverCertificateHashes` or `noCertVerification`, clients verify servers with
the operating system's trust store, on iOS and macOS through the Security framework,
using [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier).

## Session lifetime

Keep the Session object alive while using its streams. Streams do not retain the Session: releasing the final Session reference closes the connection, even if stream objects remain. A helper that returns streams must also return or retain their Session. An explicit close already underway keeps its bounded graceful close after the Session is released; awaiting closure lets it finish, but timeout or cancellation can prevent capsule delivery.

Swift can release a local after its last use, before its lexical scope ends. For async stream work, put `defer { withExtendedLifetime(session) {} }` in the scope that awaits the stream operations. This uses [`withExtendedLifetime`](https://developer.apple.com/documentation/swift/withextendedlifetime(_:_:)) at scope exit to retain the Session across those awaits. Close the Session explicitly when finished.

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
credentials are generated for each run; verification is disabled only for the
loopback client.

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
