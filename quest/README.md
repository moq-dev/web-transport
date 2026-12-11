# WebTransport quests

## Goal

Provide a consistent WebTransport API across native backends, browsers, and language bindings, with reliable, interoperable streams and datagrams.

## Plan

Keep living development plans under `quest/`, ordered by priority horizon. Each leaf quest completes in one PR; epics group related outcomes. Finished quests are deleted and git history preserves them.

The initial backlog prioritizes safety and regression foundations, then binding coverage/configuration/documentation, then optional metrics and measured optimization. External conditions remain visible as ready quests rather than hidden blockers. Existing PRs retain ownership of their implementation work.

Retire the legacy `a0` and `a1` acts after [the Noq PR](https://github.com/moq-dev/web-transport/pull/492) and [the Iroh PR](https://github.com/moq-dev/web-transport/pull/493) merge or release their claims. Use `quest mv` to move remaining quests to `m0`, then remove the emptied act READMEs.

QMux here gets bug fixes only. MoQ tracks its [Rust](https://github.com/moq-dev/moq/blob/main/quest/m3/release/qmux-rs-retire.md) and [JavaScript](https://github.com/moq-dev/moq/blob/main/quest/m3/release/qmux-js-retire.md) retirement plans.

Use `quest guide` for the format and workflow, `quest ready` for actionable work, and `quest check` after editing the tree. Plan with `$quest-plan` or `/quest-plan`; import issues with `$quest-import` or `/quest-import`. Feature changes carry their own API reference and examples; package and backend selection lives in the [selection guide](/PACKAGE-SELECTION.md).
