# web-transport (Kotlin)

Kotlin/Android bindings for [web-transport-ffi](../rs/web-transport-ffi) via [UniFFI](https://mozilla.github.io/uniffi-rs/).

Gradle selects the JVM or Android variant of `dev.moq:web-transport` for your target.

See the [package and backend selection guide](../PACKAGE-SELECTION.md) for alternatives and integration boundaries.

## Install

Replace `VERSION` with a version from [Maven Central](https://central.sonatype.com/artifact/dev.moq/web-transport).

```kotlin
// build.gradle.kts
dependencies {
    implementation("dev.moq:web-transport:VERSION")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
}
```

The library is built with Kotlin 2.5, so consumers compile with Kotlin 2.4 or newer.
Android consumers need `minSdk` 24 or higher, and a newer Kotlin than the 2.2 that
Android Gradle Plugin 9.5 bundles. Set it in the top-level build file:

```kotlin
// build.gradle.kts
buildscript {
    dependencies {
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.5.0")
    }
}
```

## Echo client

Call `echo` from a coroutine with an HTTPS URL. The peer should echo a
bidirectional stream after FIN and accept a one-way stream and a datagram.

```kotlin
import uniffi.web_transport.Client
import uniffi.web_transport.ClientConfig
import uniffi.web_transport.WebTransportException

suspend fun echo(url: String, config: ClientConfig = ClientConfig()) {
    try {
        Client(config).use { client ->
            try {
                client.connect(url).use { session ->
                    try {
                        val data = "hello".encodeToByteArray()
                        val stream = session.openBi()
                        stream.send.use { send ->
                            stream.recv.use { recv ->
                                send.write(data)
                                send.finish()
                                println(recv.readToEnd(1024uL).decodeToString())
                            }
                        }
                        session.openUni().use { send ->
                            send.write(data)
                            send.finish()
                        }
                        if (data.size.toULong() <= session.maxDatagramSize()) {
                            session.sendDatagram(data)
                        }
                    } finally {
                        session.close(0u, "done")
                        session.waitClosed()
                    }
                }
            } finally {
                client.close(0uL, "done")
                client.waitClosed()
            }
        }
    } catch (error: WebTransportException) {
        println("WebTransport failed: $error")
        throw error
    }
}
```

`use` calls the no-argument `close()` to release a native handle. Call
`close(code, reason)` explicitly to signal shutdown before releasing the handle.
Cancellation can interrupt `waitClosed()` before graceful shutdown completes.
Transport failures throw `WebTransportException`. Datagrams are unreliable.
`maxDatagramSize()` reports the current byte limit, which can grow as the path
MTU is discovered. Python caches the first value.

Omit `congestionControl` or pass `null` in `ClientConfig` or `ServerConfig` to
use the transport default. An explicit choice such as
`uniffi.web_transport.CongestionControl.THROUGHPUT` overrides it.

Servers drop clients that take longer than 30 seconds to complete their handshake.
Set `handshakeTimeoutSecs` in `ServerConfig` to change the limit, or to `null` to
remove it. Only time spent waiting in `accept()` counts, so a slow accept loop does
not drop healthy clients.

## Certificate verification

Without `serverCertificateHashes` or `noCertVerification`, clients verify servers with
the operating system's trust store through
[rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier),
including user-installed and enterprise roots where the OS allows them.

On Android the verifier needs the application `Context`. The AAR handles this with no
app code: a manifest-merged `ContentProvider` loads the native library with
`System.loadLibrary` during app startup, and the library's `JNI_OnLoad` initializes
the verifier from the Application. The AAR also bundles the verifier's Kotlin
component and ships the R8/ProGuard keep rules for it, JNA, and the UniFFI bindings,
so minified apps need no rules of their own. If initialization has not succeeded,
for example because the provider was removed from the merged manifest and the
library was first loaded by JNA, each new client retries it; a client built before
it succeeds trusts the bundled Mozilla roots from webpki-roots instead and keeps them.

To pin a self-signed certificate instead, obtain the leaf certificate from
a trusted source and pass its DER bytes to `pinned`. Use the returned config
with `echo`. The pin is the raw SHA-256 digest, not a hex string.

```kotlin
fun pinned(leafDer: ByteArray): ClientConfig {
    val hash = java.security.MessageDigest.getInstance("SHA-256").digest(leafDer)
    return ClientConfig(serverCertificateHashes = listOf(hash))
}
```

## Session lifetime

Keep the Session object alive while using its streams. Streams do not retain the Session: releasing the final Session reference closes the connection, even if stream objects remain. A helper that returns streams must also return or retain their Session. An explicit close already underway keeps its bounded graceful close after the Session is released; awaiting closure lets it finish, but timeout or cancellation can prevent capsule delivery.

A local binding alone does not guarantee JVM reachability through the end of its lexical scope. Keep a Session use after the last stream operation, for example `try { /* stream work */ } finally { session.close(code = 0U, reason = "") }` when that scope owns the connection. If another owner controls closure, use [`Reference.reachabilityFence(session)`](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/ref/Reference.html#reachabilityFence(java.lang.Object)) in `finally` on JVMs that provide that API.

## Unread streams

Each session buffers at most 10 MB of stream data you have not read. The limit is not
configurable. At that point the peer cannot send on any stream, so read every
incoming stream or `stop` it; see
[the receive window](../rs/web-transport-quinn/README.md#connection-receive-window) for details.

## Build

```sh
# Build host cdylib, regenerate UniFFI bindings, and test the packaged JVM JAR.
# Requires JDK 17 via JAVA_HOME or PATH; Nix supplies Rust, Just, and OpenSSL.
nix develop --command just test-kotlin

# Equivalent without Nix, with Rust, Just, OpenSSL, and JDK 17 installed:
just test-kotlin

# Assemble the KMP artifacts for publishing (requires per-target libs).
./kt/gradlew -p kt :web-transport:assemble
```

`kt/scripts/check.sh` uses the checksum-pinned Gradle wrapper, builds
`web-transport-ffi` in release mode for the host, regenerates UniFFI Kotlin
bindings, and stages the host library in the JNA resource layout. Missing tools
or an unsupported host fail the command. This focused smoke supports Linux GNU
x86_64 and aarch64. Other desktop platforms remain in the release packaging
matrix.

`check.sh` enables the smoke source set with `-PartifactSmoke=true`. Ordinary
Gradle `build`/`check` does not compile or run these externally staged tests.
The opted-in `:web-transport:jvmTest` loads main classes and native resources
from `jvmJar`,
with loose build outputs removed from its runtime classpath. The smoke test
checks JNA extraction, connects a loopback client/server on an ephemeral port,
exchanges a bidirectional stream, and closes sessions and endpoints. Fresh test
credentials live under `.tmp/` and are removed on exit; the loopback client
pins the generated certificate. No publishing or Android SDK is required.
Other staged platform libraries are preserved. The release matrix and packaging
remain separate.

After staging with `just test-kotlin`, rerun through that command so test
credentials are regenerated. Results are in
`kt/web-transport/build/reports/tests/jvmTest/index.html`.

Keep each generated `Session` handle alive while using its streams. To close a
session or endpoint, supply code and reason explicitly, for example
`session.close(0u, "done")` or `client.close(0uL, "done")`. Parameterless `close()`
is UniFFI's `AutoCloseable` handle destruction; `use { ... }` releases handles
after explicit lifecycle cleanup.

The Android target is opt-in via `-Pandroid.enabled=true`. Local dev without the Android SDK still builds the JVM variant.

With the Android target enabled and the bindings staged, `:r8-check:checkKeepRules` minifies a consumer app with R8 and fails if it removed or renamed anything in the JNA, UniFFI, or verifier packages. The Kotlin release workflow runs it on every `web-transport-ffi-v*` tag.

## Layout

```
kt/
  build.gradle.kts          Root config (group, version)
  settings.gradle.kts       include(":web-transport"), pins the Android plugin versions
  gradle.properties         Defaults: version, source-set hierarchy, verifier pin
  web-transport/
    build.gradle.kts        KMP plugin, jvm() always, Android target conditional
    consumer-rules.pro      R8 keep rules for JNA, the UniFFI bindings, and the verifier
    src/
      commonMain/           Public Kotlin facade (reserved for future K/N)
      jvmAndAndroidMain/    UniFFI-generated kotlin (populated, gitignored)
      jvmMain/resources/    Native libs at JNA paths (populated, gitignored)
      androidMain/          Startup provider that loads the library via System.loadLibrary
        jniLibs/            JNI .so per ABI (populated, gitignored)
      jvmArtifactTest/      Opt-in packaged-artifact lifecycle smoke
  r8-check/                 Minified consumer app that checks the keep rules (Android only)
  scripts/                  check.sh, package.sh
```

## Publishing

Publishing to Maven Central is CI-only via `.github/workflows/release-ffi.yml`, which runs on every `web-transport-ffi-v*` tag. The `ffi-release` environment must restrict deployments to `web-transport-ffi-v*` tags. The publish step runs only when the repository variable `PUBLISH_KOTLIN` is `true`, and then needs the `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD`, `SIGNING_KEY` and `SIGNING_PASSWORD` secrets.

## Rejection diagnostics

The generated `WebTransportException.SessionRejected` case includes the HTTP status,
selected protocol, and `headers`, a sequence of `HttpHeader` field lines with
lowercase names and byte values. Repeated names retain all values.

Generated `SessionRequest.reject` accepts defaulted `headers` (`HttpHeader`
field lines) and `protocol` arguments alongside the status code. The selected protocol must have been offered by the peer;
malformed or reserved generic fields fail before consuming the request.

## Native crypto

The native library follows web-transport-quinn's TLS provider selection and supported
CPUs; see [its crypto section](https://github.com/moq-dev/web-transport/blob/main/rs/web-transport-quinn/README.md#crypto).
