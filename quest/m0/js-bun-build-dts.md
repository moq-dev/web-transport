# [M] Build JS packages with Bun.build dts emit

## Goal

Every `js/*` package (`@moq/web-socket-stream`, `@moq/qmux`, and `@moq/web-transport`) builds consumer-valid ESM JavaScript and `.d.ts` declarations with Bun 1.5's `Bun.build({ dts: true })` instead of `tsc`, sharing one builder for the pure-TS `dist/` packages while preserving `@moq/web-transport`'s NAPI native-artifact, `prepack`, and `scripts/test-runtime.ts` flow, and removing redundant per-package `typescript` and `rimraf` devDependencies.

## Plan

Decided 2026-12-21 (maintainer, `/quest-import` of [#681](https://github.com/moq-dev/web-transport/issues/681)):
- Build architecture: ✅ follow [moq-dev/moq#12559](https://github.com/moq-dev/moq/pull/12559)'s shared `Bun.build({ dts: true })` pattern for the pure-TS `dist/` packages (`js/web-socket-stream` and `js/qmux`) and migrate `js/web-transport`'s `build:js` to `Bun.build({ dts: true })` while keeping its separate NAPI packaging and `scripts/test-runtime.ts` flow intact (rejected: keeping `tsc` for `.d.ts` emit; forcing `js/web-transport` onto `js/common/package.ts`'s `dist/` publish layout).
- Check `moq-dev/moq`'s `js/common/build.ts` if `moq-dev/moq`'s `js-bun-build-dts` quest has already landed so conventions stay aligned.

Implementation guidance:
1. **Shared builder for pure-TS `dist/` packages (`js/common/build.ts` + `js/common/package.ts`)**:
   - Combine or chain a shared `js/common/build.ts` with `js/common/package.ts` so `js/web-socket-stream` and `js/qmux` run a single script instead of `rimraf dist && tsc && bun ../common/package.ts` (skip `js/qmux` if it has already been retired per [the quest overview](/quest/README.md)).
   - Clean `dist/` via `rmSync("dist", { recursive: true, force: true })` so `rimraf` can be dropped from `js/qmux/package.json` and `js/web-socket-stream/package.json`.
   - Derive `entrypoints` from `package.json`'s `exports`, keep declared runtime dependencies (`dependencies`, `peerDependencies`, `optionalDependencies`, such as `@moq/web-socket-stream` in `@moq/qmux`) external, and invoke `Bun.build({ entrypoints, outdir: "dist", target: "browser", format: "esm", splitting: true, sourcemap: "linked", dts: true, external })` (fail loud if `!result.success`).
   - Keep `js/common/package.ts`'s manifest rewriting (`types`, `exports`, `workspace:*` -> `^x.y.z`, dropping `files`/`devDependencies`/`scripts`), `README.md` copy, and `publint` gate.
   - Strip or expose any generated `*.aot.ts` files cleanly based on `publint` and `moq-dev/moq`'s settled convention.
2. **Node NAPI package (`js/web-transport`)**:
   - Preserve package-root publishing (`files`, `exports` pointing at `./dist/index.js` and `./dist/index.d.ts`, `prepack: "bun run build:js"`, `scripts/release.ts`, `build:native`, and `just ci`'s `git diff --exit-code` check on `napi.cjs` / `napi.d.cts`).
   - Replace `"build:js": "tsc"` with a self-contained Bun 1.5 build inside `js/web-transport/` (e.g., `js/web-transport/scripts/build.ts` or direct `bun build` command) that cleans `dist/` and runs `Bun.build({ entrypoints: ["src/index.ts"], outdir: "dist", target: "node", format: "esm", sourcemap: "linked", dts: true, external: ["../napi.cjs"] })`.
   - Keep `../napi.cjs` external at both runtime (so the CJS NAPI loader resolves platform `@moq/web-transport-<platform>` optional dependencies) and in `dist/index.d.ts` (so `Session`'s `NapiSession` overload and `Request`'s `NapiRequest` constructor resolve against `../napi.d.cts`). Keep `build:js` self-contained without reaching into `../common/` because `js/web-transport/scripts/test-runtime.ts` copies only `js/web-transport/` into a temporary staging directory before running `bun pm pack` (`prepack`).
3. **Dependencies and `tsconfig.json` cleanup**:
   - Remove per-package `typescript` devDependencies from `js/qmux/package.json`, `js/web-socket-stream/package.json`, and `js/web-transport/package.json` (and `rimraf` from `js/qmux` and `js/web-socket-stream`), refreshing `bun.lock`.
   - Keep `typescript` in root `package.json`: `js/common/check-docs.ts` imports `typescript/ast` and `typescript/async`, and `js/web-transport/scripts/test-runtime.ts` runs `bunx --no-install tsc --module nodenext` against the packed package.
   - Keep each package's `tsconfig.json` (extended by `tsconfig.tests.json` for `bun check`); remove only dead emit-only options if desired while keeping `bun check` clean.
4. **Verification gates (fail loud on regressions)**:
   - Compare exported JS and `.d.ts` surfaces before vs after for `@moq/web-socket-stream`, `@moq/qmux`, and `@moq/web-transport` (exports, JSDoc comments, `WebTransport` / `WebSocketStream` types).
   - Run `bun run --cwd js/web-socket-stream build` and `bun run --cwd js/qmux build` (both run `publint` on `dist/`), and verify `publint` passes on packed `@moq/web-transport` as well.
   - Verify real TypeScript `nodenext` consumer typechecking (`tsc --noEmit --strict --module nodenext`) against the packed outputs of all three packages (`bun run --cwd js/web-transport test:runtime` covers `@moq/web-transport`'s `nodenext` consumer check plus real Node.js `natural` and `forced` runtime execution).
   - Run `just ci` and confirm `.github/workflows/release-js.yml`'s `nix develop` release jobs need no extra changes.
   - If an upstream Bun 1.5 `dts: true` bug blocks a package (for example, external `.d.cts` type imports or private class fields), record the minimal repro under PR `## Waiting` rather than shipping broken declarations.

## Required

- [Upgrade Bun to 1.5 and switch JS typechecks to bun check](/quest/m0/bun-1-5.md) - requires Bun 1.5's `Bun.build({ dts: true })` in the dev shell

## Closes

- [#681](https://github.com/moq-dev/web-transport/issues/681)
