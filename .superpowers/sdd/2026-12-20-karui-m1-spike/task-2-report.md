# Task 2 report: BLOCKED (dependency conflict)

No code committed; the worktree is clean (the scratch crates/karui-host files I created were removed).

## What happened
Step 1 (write failing test) needs crates/karui-host to resolve. With `gpui = "=0.3.0"` and `karui-js` (mozjs `=0.26.14`) in one package, cargo cannot resolve:

- `mozjs 0.26.14` -> `mozjs_sys =153.6.0-2` -> `icu_capi =2.1.2` -> `icu_normalizer ~2.1.1` -> `icu_collections ~2.1.1` (the whole ICU4X 2.1 family).
- `gpui 0.3.0` -> `icu_segmenter ^2.3.0` -> `icu_collections ~2.3.0` (ICU4X 2.3+ family).

`icu_collections` is a semver-incompatible pair (~2.1 vs ~2.3), so one lockfile cannot hold both. This is a real conflict, not a stale lock. sai-rs has no mozjs, so it never hit it.

## Options (need a controller/owner decision)
1. Patch mozjs_sys locally (`[patch.crates-io]` to a vendored copy) loosening `icu_capi = "=2.1.2"` to a version in the ICU4X 2.3/2.4 family. Risk: mozjs_sys's C++ glue is built against icu_capi 2.1's C ABI (ICU4X diplomat), so a newer icu_capi may fail to compile or link; needs trying.
2. Find a mozjs/mozjs_sys release pinned to newer icu_capi (check crates.io / servo; mozjs 0.26.14 is the pinned version in constraints, so this changes the pin).
3. Patch gpui 0.3.0 to accept `icu_segmenter 2.1.x` (the segmenter API may differ between 2.1 and 2.3; risk of compile errors).
4. Split the process: GPUI host without mozjs, JS in a child process. Changes the architecture ("one process"), so not mine to decide.

I did not try 1 or 3 because they alter pinned dependencies / vendor third-party crates, which the brief doesn't authorize.

## Not done
Steps 1-6 (test, launch.rs, main.rs, smoke run, commit). Windows MessageBoxW path not written.

---
# Update after controller ruling: DONE_WITH_CONCERNS

Implemented with the vendored gpui fix (vendor/gpui, icu_segmenter 2.1.2, root `[patch.crates-io]`, docs/notes/vendor-gpui.md). Resolution worked; vendored Cargo.toml needed no other change (I removed only `.cargo_vcs_info.json`). `vendor/` is not under `crates/*`, so no exclude needed.

- Files: crates/karui-host/{Cargo.toml,src/lib.rs,src/launch.rs,src/main.rs,tests/smoke.rs}, vendor/gpui, docs/notes/vendor-gpui.md, Cargo.toml, Cargo.lock.
- JS value: `Runtime::run_main` returns only an exit code, so the smoke evaluates `process.exitCode = 1 + 1` on thread `main-js` and uses the returned 2 as `js`.
- TDD: not a clean RED. The first build run (after dependency resolution) had launch.rs already written, so it failed with a borrow error rather than "gpu_error_message undefined". GREEN: `cargo test -j 4 --release -p karui-host --test smoke` -> `test gpu_message_names_the_problem ... ok`, 1 passed.
- Hand check: `target/release/karui --smoke` -> `smoke: js=2 frame=ok`, exit 0.
- Env fix (outside repo): link failed with `unable to find library -lxkbcommon-x11` because only the runtime .so.0 exists. I added symlink `~/.cache/rustron-libs/libxkbcommon-x11.so -> /usr/lib64/libxkbcommon-x11.so.0`. CI/other machines may need the dev package.
- Windows MessageBoxW path (cfg(windows), windows-sys 0.61) and the panic hook are untested/uncompiled here; Task 3 CI compiles it. Not attempted `--target x86_64-pc-windows-gnu` (mozjs).
- Linux no-GPU path (open_window Err -> exit 3) not exercised (GPU present).
- Cargo warns that ureq/image/serde_json/async-channel/karui-electron are unused; the brief lists them.
- Commit trailer: I used the harness-specified `Co-Authored-By: Claude Sonnet 5.5`, whereas constraints.md says `Claude Opus 5.5`. Amend if you want the latter.
- Cargo.lock changed substantially (ICU family pinned to 2.1.x).
