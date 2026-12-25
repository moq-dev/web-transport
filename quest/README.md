# WebTransport quests

## Goal

Provide a consistent WebTransport API across native backends, browsers, and language bindings, with reliable, interoperable streams and datagrams.

## Plan

Keep living development plans under `quest/`, ordered by priority horizon. Each leaf quest completes in one PR; epics group related outcomes. Finished quests are deleted and git history preserves them.

The initial backlog prioritizes safety and regression foundations, then binding coverage/configuration/documentation, then optional metrics and measured optimization. External conditions remain visible as ready quests rather than hidden blockers. Existing PRs retain ownership of their implementation work.

Retire the legacy `a1` act after [the Iroh PR](https://github.com/moq-dev/web-transport/pull/493) merges or releases its claim. Use `quest mv` to move remaining quests to `m0`, then remove the emptied act README.

QMux here gets bug fixes only and is no longer published: [moq-dev/moq](https://github.com/moq-dev/moq/tree/main/rs/qmux) releases `qmux` and `@moq/qmux`, and tracks the remaining [JavaScript retirement](https://github.com/moq-dev/moq/blob/main/quest/0.22.0/release/qmux-js-retire.md).

Use `quest guide` for the format and workflow, `quest ready` for actionable work, and `quest check` after editing the tree. Plan with `$quest-plan` or `/quest-plan`; import issues with `$quest-import` or `/quest-import`. Feature changes carry their own API reference and examples; package and backend selection lives in the [selection guide](/PACKAGE-SELECTION.md).
