# [S] Upgrade Bun to 1.5 and switch JS typechecks to bun check

## Goal

The repository runs on Bun 1.5+ via the bumped `quest` flake input, `@types/bun` is updated to `^1.5.0`, all three `js/*` packages typecheck with `bun check --no-script -p tsconfig.tests.json`, and all `bun test` suites and the `Bun.serve()` interop harness pass cleanly under Bun 1.5.

## Plan

Decided 2026-12-21 (maintainer, `/quest-import` of [#681](https://github.com/moq-dev/web-transport/issues/681)):
- Scope and pin strategy: ✅ wait on [kixel-ai/quest#2226](https://github.com/kixel-ai/quest/issues/2226) to ship Bun 1.5.x in Quest's shared `nixpkgs` (which `flake.nix` follows) and split the Bun 1.5 toolchain upgrade from the `Bun.build({ dts: true })` packaging migration in [Build JS packages with Bun.build dts emit](/quest/m0/js-bun-build-dts.md), matching [moq-dev/moq#12559](https://github.com/moq-dev/moq/pull/12559) (rejected: overriding `bun` ahead of `NixOS/nixpkgs`; combining the flake pin and packaging rewrite into one PR).
- `js/web-transport` typecheck: ✅ switch all three `js/*` packages (`js/qmux`, `js/web-socket-stream`, and `js/web-transport`) to `bun check --no-script -p tsconfig.tests.json` (verified clean on `js/web-transport/tsconfig.tests.json`, including `../napi.cjs`/`napi.d.cts` and `exclude: ["tests/consumer.ts"]`), without incremental `-i` cache files because all 33 TS files already check cold in ~90 ms total. Keep root `package.json`'s `typescript` devDependency (`js/common/check-docs.ts` imports `typescript/ast` and `typescript/async`, and `js/web-transport/scripts/test-runtime.ts` invokes `tsc --module nodenext` to verify packed consumer declarations).

Implementation steps once `kixel-ai/quest#2226` closes:
1. Run `nix flake update quest` so the dev shell (and `release-js.yml`'s `nix develop` jobs) carries Bun 1.5+. Update `@types/bun` from `^1.4.5` to `^1.5.0` in `js/qmux/package.json`, `js/web-socket-stream/package.json`, and `js/web-transport/package.json`, and refresh `bun.lock`.
2. Switch `"check"` from `tsc --project tsconfig.tests.json --noEmit` to `bun check --no-script -p tsconfig.tests.json` in `js/qmux/package.json`, `js/web-socket-stream/package.json`, and `js/web-transport/package.json` (`just check` already runs `bun run --filter '*' check`).
3. Audit and fix Bun 1.5 breaking changes ([Bun 1.5 release notes](https://bun.com/blog/bun-v1.5)):
   - `bun test` async matchers: add the missing `await` on `expect(wss.opened).rejects.toThrow(/already closed/)` in `js/web-socket-stream/src/index.test.ts`, and audit all `.resolves`, `.rejects`, and async `toThrow()` assertions, fake timers (`jest.useFakeTimers()` in `js/web-socket-stream/src/index.test.ts` and `js/qmux/src/session.test.ts`), and spies (`spyOn` in `js/qmux/src/session.test.ts`) for cross-file leakage.
   - `setTimeout(fn, 0)` (no longer enforces a 1 ms floor): verify `js/web-socket-stream/src/index.test.ts`, `js/qmux/src/recv.test.ts`, `js/qmux/src/scheduler.test.ts`, and `js/qmux/src/session.test.ts` pass without relying on the old delay.
   - `Bun.serve()` defaulting to production (`NODE_ENV` no longer toggles dev mode): verify `js/qmux/tests/interop.test.ts` (`bun run --cwd js/qmux test:interop`).
   - `@types/bun` 1.5: verify `Bun.spawnSync()` call sites in `js/web-transport/tests/session.test.ts` against `exitCode: number | null` widening and resolve any new TypeScript 7.1 diagnostics from `bun check`.
4. Verify with `just ci` (covering `bun run check`, `bun run --filter '*' check`, `bun js/common/check-docs.ts`, `js/qmux` unit and interop tests, `js/web-socket-stream` tests, and `js/web-transport` build and tests).

## Waiting

- kixel-ai/quest: `NixOS/nixpkgs` (`nixpkgs-unstable`) ships Bun 1.5.x and [kixel-ai/quest#2226](https://github.com/kixel-ai/quest/issues/2226) updates Quest's shared `nixpkgs` Bun pin. Check the issue and run `nix flake update quest` once closed.

## Related

- [Build JS packages with Bun.build dts emit](/quest/m0/js-bun-build-dts.md) - follows this upgrade and closes [#681](https://github.com/moq-dev/web-transport/issues/681)
