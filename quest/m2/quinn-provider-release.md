# [XS] quinn releases provider-neutral rustls support

## Goal

A quinn release lets quinn-proto's `rustls` support run on any rustls provider without ring or aws-lc-rs, closing [quinn-rs/quinn#2341](https://github.com/quinn-rs/quinn/issues/2341). Delete this quest once that release exists.

## Plan

This waits passively on quinn-rs: we open no upstream PR, and rind no longer drives one (it dropped its quinn adoption quest in [kixel-ai/rind#635](https://github.com/kixel-ai/rind/pull/635)).

Decision prompt: ✅ wait passively on quinn-rs (rejected: we drive the upstream quinn PR; delete this quest and [quinn-adapter-removal](/quest/m2/quinn-adapter-removal.md)).

## Waiting

- quinn-rs: ship a quinn release that closes [quinn-rs/quinn#2341](https://github.com/quinn-rs/quinn/issues/2341); check the issue's state and quinn's releases.
- Maintainer: this upstream wait and `quest/m2/quinn-adapter-removal.md`, which requires it, keep m2 open until quinn ships, and the next code, cost, docs, tests, and instructions audits require m2, so they stall once m2's current audit runs land. quinn#2341 was still open on 2026-12-06, with quinn-proto 0.11.19 (2026-09-30) the latest release. Where should the two quinn quests sit?
  - Move both to m3 (Recommended) - m2 finishes once its audits land, so the next audits run on schedule; a later tree audit moves the pair again if it still waits when m3 is the last open milestone
  - Keep both in m2 - keeps the 2026-11-22 placement; every m3 audit but the weekly tree audit waits for the quinn release
