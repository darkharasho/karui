# Task 1 report

Status: DONE (one concern below).

## Implemented
- Copied crates/rustron-{js,electron,bench}, tests, bench, tools (incl. tools/hml-tests), LICENSE, Cargo.lock from rustron-m3 at 0efed0a; moved crates to crates/karui-*; renamed the bin sources to karui-*.rs.
- Crate-level rename: package/bin names and paths, `karui_js::`/`karui_electron::`/`karui_bench::` uses, CARGO_BIN_EXE_* names, `KARUI_REQUIRE_NODE`, doc-comment mentions of the crate and bin names, Cargo descriptions, js-vendor package name. Cargo.lock entries renamed by hand; cargo pruned the Servo packages (a stale `rustron-host` entry was removed by cargo, no `rustron` left in Cargo.lock).
- Root Cargo.toml, rust-toolchain.toml (1.100, minimal, rustfmt+clippy), .gitignore (kept `.superpowers/`, added the 4 entries).
- docs/notes/rename-later.md lists the JS-internal identifiers left alone, plus "merge the fake renderer onto karui-renderer".
- Toolchain 1.100 built mozjs fine; no docs/notes/toolchain.md needed.

## Tests
- `cargo test -j 4 --release -p karui-js -p karui-electron`: 122 passed, 0 failed, 0 ignored (karui-js lib 82, cli 9, js_suite 12; karui-electron lib 5, codec_suite 2, electron_suite 12). No SKIPPED lines.
- node-parallel: `node tests/node-parallel/run.mjs --runtime target/release/karui-node`: 224 passed, 0 failed (matches Rustron CI's 224).
- I did not diff the pass list against Rustron at 0efed0a by re-running it there; the failure count is 0.

## Self-review
- Pre-commit greps: no real name or home-directory paths of the owner. Hits are fake paths in copied Node test files (/home/user, C:/Users/ ...) and third-party license authors (Michael Barker, in vendored licenses).
- Left `rustron-hml-tests` (tools/hml-tests package name), `bench/electron-base` package name, and `rustron_node` helper fn name in cli.rs partly: the helper fn was renamed to karui_node; the package names are listed in rename-later.md.
- 838 files in the commit, mostly vendored JS and Node test fixtures.

## Concerns
- Commit trailer uses "Claude Opus 5.5" as the constraints file requires, though the harness attribution reminder says Sonnet 5.5.
