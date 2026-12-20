# Task 3 report: CI

Status: DONE_WITH_CONCERNS

## Implemented
- `.github/workflows/ci.yml`: workflow CI, push only, contents: read; job `build` matrix linux
  `[self-hosted, Linux, X64, karui]` / windows `windows-latest`, fail-fast false, timeout 180.
  Windows prerequisites copied from Rustron (LLVM 20.1, MozTools 4.0, clang-cl, STL mismatch flags,
  rust-cache, Node 24.22.3). Linux: clean false, CARGO_BUILD_JOBS=4, nice -n 19.
  Steps: test karui-js, test karui-electron (KARUI_REQUIRE_NODE=1), build karui-host + karui-bench
  (all --release), Windows-only `target/release/karui.exe --smoke`.
- Lint: no YAML lib or action-validator available locally (npx failed); GitHub accepted/ran the file.

## Commits
- 03c3e09 ci: Linux (self-hosted, karui label) and Windows builds and tests
- 3093c91 test: track karui-js module fixtures under node_modules

## Runs (darkharasho/karui, branch m1-spike)
- 50657949186 (03c3e09): linux FAILED at "Test karui-js": `modules` js_suite test, MODULE_NOT_FOUND
  for pkg fixtures. Cause: root .gitignore `node_modules/` hid the 18 fixture files in
  crates/karui-js/tests/js/modules/node_modules (Task 1 copy lost them; Rustron force-added them).
  Windows run cancelled by me.
- 50658153170 (3093c91, fixtures force-added): both green.
  - linux (3m26s, warm target): all steps success.
  - windows (11m, cold cache): LLVM/MozTools, karui-js tests, karui-electron tests, release build
    (5m08s), `karui.exe --smoke` all success (exit 0, so WARP gave GPUI a device).
    The step printed nothing to the log after the command line.

## Concerns
- Windows --smoke passes silently in CI log; exit code 0 is the only evidence.
- No local workflow lint (tool unavailable).
- Runner "Node.js 20 deprecated" warning for checkout@v4/setup-node@v4 (cosmetic).
- Branch m1-spike pushed to origin; main untouched.
