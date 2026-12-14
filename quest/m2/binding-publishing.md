# [S] Publish the Python and Kotlin bindings

## Goal

Each `web-transport-ffi-v*` tag publishes `web-transport-rs` to PyPI and `dev.moq:web-transport` to Maven Central, as the root, Python, Kotlin and FFI READMEs already promise, and every binding release workflow attaches its assets to an existing GitHub Release without failing.

## Plan

- GitHub restricts the `ffi-release` and `pypi` environments to `web-transport-ffi-v*` tags. Only `ffi-release` holds `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD`, `SIGNING_KEY` and `SIGNING_PASSWORD`. PyPI has registered `moq-dev/web-transport`’s `release-py.yml` workflow in the `pypi` environment as the trusted publisher for `web-transport-rs`. The repository variables are set to `PUBLISH_PYTHON=true` and `PUBLISH_KOTLIN=true`.
- `.github/scripts/release.sh` passes `--notes-start-tag` to `gh release edit`, which has no such flag, so a workflow that finds the release already created fails; the Swift release failed this way on `web-transport-ffi-v0.3.0`. Only `gh release create` takes that flag.
- After the first publish, check the `pip install web-transport-rs` and Gradle snippets against the published artifacts, and replace the Kotlin README's stale `0.1.0` coordinate with one that cannot drift.
