# [M] Audit the quest tree

## Goal

Run the `tree` audit: `quest audit tree` prints what it checks, what each finding becomes, and how to plan its next run.

## Plan

- Runs weekly rather than once per milestone, so it carries no `Required`: it rechecks the outside waits that can hold a milestone open, so it must not wait on that milestone. Plan the next run the same way.
- Baseline: the previous run read every quest on 2026-12-06, plus the quest files that open PRs [#492](https://github.com/moq-dev/web-transport/pull/492), [#493](https://github.com/moq-dev/web-transport/pull/493), [#579](https://github.com/moq-dev/web-transport/pull/579) to [#582](https://github.com/moq-dev/web-transport/pull/582), [#604](https://github.com/moq-dev/web-transport/pull/604), [#610](https://github.com/moq-dev/web-transport/pull/610), and [#611](https://github.com/moq-dev/web-transport/pull/611) add or change.
- Check first the outside waits:
  - [quinn-rs/quinn#2341](https://github.com/quinn-rs/quinn/issues/2341) and quinn-proto's releases; 0.11.19 (2026-09-30) was the latest on 2026-12-06.
  - Whether a blake3 release makes its `cc` build dependency optional; 1.8.9 keeps it unconditional, and iroh 1.6.0 depends on blake3 ^1.8.3. The iroh migration's draft [#493](https://github.com/moq-dev/web-transport/pull/493) waits on it, and [#610](https://github.com/moq-dev/web-transport/pull/610) adds `quest/a1/rind/blake3.md` to record it.
- An outside wait holds its milestone open, and with it every audit whose `Required` names that milestone. Check that the milestone the other audits require can finish without an upstream release.
- The legacy `a1` act is being retired: once [#492](https://github.com/moq-dev/web-transport/pull/492) and [#493](https://github.com/moq-dev/web-transport/pull/493) merge or release their claims, `quest mv` what remains of `quest/a1` into m0 and `git rm` the emptied `quest/a1/README.md`. `quest mv` refuses claimed quests, since their branches would no longer name them.
- QMux here gets bug fixes only and its retirement is planned in moq-dev/moq's quest tree (`quest/m3/release/qmux-rs-retire.md`, `qmux-js-retire.md`); flag any quest here that plans new QMux features.
- The tree is small enough for one reader; split it across sub-agents only once it is not.

## Audit

- tree

## Scheduled

- 2026-12-13 - one week after the previous run
