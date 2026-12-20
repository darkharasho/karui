# Rename later

Task 1 renamed the copied crates only (package, lib and bin names, `karui_js::` / `karui_electron::` /
`karui_bench::` paths, `CARGO_BIN_EXE_*` names, and the env var `KARUI_REQUIRE_NODE`). These identifiers
still carry the Rustron name and are left for a later pass:

- JS globals and markers: `__rustronDeliver`, the `\u{1}rustron:` transport marker, `__rustronVitestShimRun`,
  `Symbol.for('rustron.common.strict')`.
- Files and paths: `RustronSingleton` (single-instance lock file), `__rustron_probe.js`, `.rustron-electron-base`.
- CSS custom property `--rustron-app-region`.
- `process.versions.rustron`, `rustronVersion` op field, the `v24.22.3-rustron.0` version suffix of `karui-node`.
- Error codes `ERR_RUSTRON_NO_UI`, `ERR_RUSTRON_NO_APP`, `ERR_RUSTRON_SINGLE_INSTANCE`.
- Other env vars: `RUSTRON_TEST_HTTP`, `RUSTRON_EXPOSE_GC`, `RUSTRON_FAKE_DIALOG`, `RUSTRON_LOCK_TEST_DIR`,
  `RUSTRON_BENCH_URL`, `RUSTRON_OPS_PROCESS_TEST`.
- Test-only built-in module `rustron-test-ext`, and the `// rustron-only:` test headers (read by
  `crates/karui-js/tests/js_suite.rs`, `crates/karui-electron/tests/electron_suite.rs`, `tools/electron-ref/run.mjs`).
- Bench: `Engine::Rustron`, the `--rustron-host` flag, `"rustron"` JSON engine name, report text.
- User-facing strings in JS ("Rustron requires contextIsolation ...", and similar), the vendor package name
  `rustron-hml-tests` in `tools/hml-tests`, `bench/electron-base` package name, temp-dir prefixes.

Structural follow-up:

- Merge the fake renderer (`crates/karui-electron/src/fake/renderer.rs`) onto `karui-renderer` (Task 8 starts as a copy of it).
