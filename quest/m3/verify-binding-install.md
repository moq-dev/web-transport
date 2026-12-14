# [XS] Verify published Python and Kotlin installs

## Goal

Check the [Python](/py/web-transport/README.md) and [Kotlin](/kt/README.md) install examples after [publishing setup](https://github.com/moq-dev/web-transport/pull/671). In clean consumers, run `pip install web-transport-rs` and import `web_transport`, then resolve `dev.moq:web-transport:VERSION` from Maven Central with Gradle for JVM and Android. Confirm both packages match the release version.

## Waiting

- GitHub Actions: Wait for the next `web-transport-ffi-v*` tag after the publishing fix merges. Check the Release Py and Release Kotlin and Swift runs for that tag.
