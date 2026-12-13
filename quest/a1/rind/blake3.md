# [XS] Reach BLAKE3 without a C build

## Goal

web-transport-iroh's normal and build graph reaches no `cc` through blake3, so the [rind epic](/quest/a1/rind/README.md)'s graph check can pass for iroh.

## Plan

iroh 1.6.0, the newest, depends on blake3 ^1.8.3, directly and through iroh-relay. blake3 1.8.9, the newest, keeps `cc` as an unconditional build dependency, even with its `pure` feature, which compiles no C. So `cargo tree -e normal,build -i cc` still finds `blake3 -> cc` after the iroh migration. The draft [#493](https://github.com/moq-dev/web-transport/pull/493) found it.

Once a release clears it, bump the pin here and delete this quest. If blake3 makes `cc` optional, iroh may also need to select that feature, such as `pure`.

## Waiting

- BLAKE3-team/BLAKE3: release a blake3 whose `cc` build dependency is optional, for example dropped under `pure`. Check with `cargo tree -p web-transport-iroh -e normal,build -i cc` after `cargo update -p blake3`. No upstream issue exists yet; filing one is outside this repository's organizations.
- Maintainer: blake3's `cc` holds the iroh migration back, though it builds a hash, not TLS crypto. Should the rind epic wait for it or exempt it?
  - Wait for upstream (Recommended) - keeps the epic's no-C-crypto goal literal; iroh stays on ring until blake3 changes
  - Exempt blake3 from the graph check - iroh lands on rind now, but its build still needs a C toolchain
