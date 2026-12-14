# [XS] Reach BLAKE3 without a C build

## Goal

web-transport-iroh's normal and build graph reaches no `cc` through blake3, so the [rind epic](/quest/a1/rind/README.md)'s graph check can pass for iroh.

## Plan

Wait for upstream. To keep the rind epic's no-C-crypto goal literal, `web-transport-iroh` keeps `ring` as an option and `aws-lc-rs` as the default until blake3 makes `cc` optional.

`Cargo.lock` resolves iroh 1.7.0 and iroh-relay 1.7.0, which require blake3 `^1.8.3` and `^1.8.2` respectively. Both resolve to blake3 1.8.9, which keeps `cc` as an unconditional build dependency, even with its `pure` feature, which compiles no C. So `cargo tree -e normal,build -i cc` still finds `blake3 -> cc` after the iroh migration. The draft [#493](https://github.com/moq-dev/web-transport/pull/493) found it.

Once a release clears it, bump the pin here and delete this quest. If blake3 makes `cc` optional, iroh may also need to select that feature, such as `pure`.

## Waiting

- BLAKE3-team/BLAKE3: release a blake3 whose `cc` build dependency is optional, for example dropped under `pure`. Check with `cargo tree -p web-transport-iroh -e normal,build -i cc` after `cargo update -p blake3`. No upstream issue exists yet; filing one is outside this repository's organizations.
