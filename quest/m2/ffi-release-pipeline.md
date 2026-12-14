# [M] Trim the FFI release build

## Goal

`rs/web-transport-ffi/build.sh` and the Kotlin and Swift release workflows build each FFI artifact once, with no paths or flags that nothing consumes.

## Waiting

- Maintainer: The repository has no protected environment admitting FFI release tags. How should the workflow protect Maven signing and GitHub Release uploads?
  - Provision `ffi-release` for `web-transport-ffi-v*` tags only and scope signing and Maven credentials to it (Recommended) - isolates FFI publishing without changing the main-only bot environment.
  - Use a shared release environment with an approved tag policy - couples the FFI jobs to other release credentials and deployment rules.
