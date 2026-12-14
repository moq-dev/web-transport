# [XS] Verify Python wheel imports under a symlinked temporary directory

## Goal

The installed-wheel check accepts files from the test environment when its path contains a symlink and still rejects imports from the source tree.

## Plan

While testing [stream closure](https://github.com/moq-dev/web-transport/pull/645) on macOS, `py/web-transport/test-wheel.sh` failed before collection. The module and distribution paths in `tests/conftest.py` resolve to `/private/tmp/...`, but the comparison uses an unresolved `sys.prefix` under `/tmp`. Running the same suite with a canonical temporary directory passed the import check.

Resolve the prefix too. Exercise the check with a symlinked `TMPDIR` and verify that an import outside the installed distribution still fails.
