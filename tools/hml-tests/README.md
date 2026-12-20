# HML's tests on karui-node

HML's main-process tests are vitest files. These tools run them without vitest:

- `bundle.mjs` turns each test file into one self-contained ESM bundle;
- `shim/vitest.js` stands in for `vitest` inside each bundle;
- `run.mjs` runs the bundles on a runtime (karui-node, or node) and prints a table.

HML's sources are never copied into this repo. The tools read an HML checkout (HML 634a969, v1.12.3,
or later) and write bundles to a directory you choose, such as `/tmp/hml-bundles`.

## Use

```sh
cd tools/hml-tests
npm ci
node bundle.mjs --hml ~/Documents/GitHub/hml --out /tmp/hml-bundles
node run.mjs --out /tmp/hml-bundles --runtime ../../target/release/karui-node --compare-node
```

- `--hml` defaults to `~/Documents/GitHub/hml` for both scripts. The HML checkout needs its own
  `npm ci` done, as its dependencies are bundled in.
- `run.mjs --runtime node` checks the shim itself against real Node.
- `--compare-node` also runs every bundle on `node` and lists each test that passes on one runtime
  only.
- `--filter <text>` runs only test files whose path contains the text. `--timeout <ms>` (default
  300000) kills a bundle that hangs.
- `run.mjs` exits 1 if any test fails, if a bundle crashes or prints no `RESULT` line, or if no
  test file is selected.
- `bundle.mjs` empties `--out` first, but only a new or empty directory or one it wrote before
  (it leaves a `.hml-tests-bundle` marker); any other non-empty directory is refused.

## What gets bundled

`bundle.mjs` bundles every `tests/{main,shared,share}/**/*.test.ts` with esbuild:
`platform: 'node'`, `format: 'esm'`, `node:*` and the other built-ins external, `vitest` replaced by
the shim, and HML's `node_modules` packages bundled in. It also:

- gives the bundle a `require` (through `createRequire`), as bundled CommonJS code requires
  built-ins (`@sinonjs/fake-timers` requires `util` and `timers`);
- defines `__dirname` and `__filename` in each file under the HML checkout that uses them (tests
  reading fixtures, `7zip-bin`). They resolve against the current directory, so `run.mjs` runs each
  bundle with the HML checkout as its cwd;
- appends a call that starts the shim once the test file's top level has run.

`<out>/manifest.json` lists every test file as `{ test, bundle, status, reason }`:

| status     | meaning                                                                                                                                                |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `ok`       | `run.mjs` runs it.                                                                                                                                      |
| `vi.mock`  | The test calls `vi.mock` or `vi.hoisted`. Module mocking needs vitest's module loader, so it is not run.                                              |
| `electron` | The bundle imports `electron`, `electron-updater` or `@electron-toolkit/*`, which exist only inside Electron. Found in esbuild's metafile; not run. |

Type-only imports (`import type … from 'electron'`) are erased by esbuild and don't count.

## The shim

`shim/vitest.js` follows vitest 5.0.5, the version HML pins:

- `describe`, `it`/`test` (with `.skip`, `.only`, `.each`, `.todo`, `.skipIf`, `.runIf`), and
  `beforeAll`, `afterAll`, `beforeEach`, `afterEach`. Suite bodies are collected after the file's
  top level, as in vitest. `beforeEach` runs outer to inner and `afterEach` inner to outer; a hook's
  returned function runs as a cleanup.
- `expect` from `@vitest/expect`, with `expect.extend`, asymmetric matchers, `.resolves`/`.rejects`
  (an unawaited one fails the test), and `expect.assertions`/`expect.hasAssertions`.
- `vi.fn`, `vi.spyOn`, `vi.mocked`, `vi.restoreAllMocks` and friends from `@vitest/spy`. As vitest's
  default `clearMocks: true` does, every mock's calls are cleared before each test.
- `vi.useFakeTimers`/`useRealTimers`, `advanceTimersByTime(Async)`, `setSystemTime` and
  `getTimerCount` on `@sinonjs/fake-timers`. The default `toFake` list is vitest's: every timer
  fake-timers knows except `nextTick` and `queueMicrotask`, with `loopLimit: 10000` and
  `shouldClearNativeTimers: true`.
- `vi.waitFor` (interval 50 ms, timeout 1000 ms), `vi.stubGlobal`/`vi.unstubAllGlobals`.
- `vi.mock` and `vi.importActual` throw "unsupported".

Tests time out after 5000 ms and hooks after 10000 ms, timed on the real timers. Unhandled errors
and rejections count as failures. The output is `✓ name` or `✗ name` (with the error) per test, then
`RESULT <passed> <failed>`; the exit code is 1 if anything failed.

The shim uses only plain globals (timers, `queueMicrotask`, `Date`, `console`, `process.exitCode`),
so it behaves the same on karui-node as on node.

## Versions

`package.json` pins `@vitest/expect` and `@vitest/spy` 5.0.5 (HML's vitest version),
`@sinonjs/fake-timers` 15.4.0 (the version vitest 5.0.5 builds in) and `esbuild` 0.28.2.
