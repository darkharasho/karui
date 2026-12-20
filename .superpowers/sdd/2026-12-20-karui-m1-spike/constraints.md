## Global Constraints

- Heavy commands (cargo build/test, `npm ci`, Vite builds, the bench) run under `nice -n 19 taskset -c 0-3`. Cargo always gets `-j 4`. Long commands are wrapped in `timeout` (builds `timeout 3600`, tests `timeout 1800`, the bench `timeout 2400`).
- No interactive commands (no `git rebase -i`, no prompts, no `npm init` without `-y`).
- Local Rust builds that touch mozjs (`karui-js`, `karui-electron`, `karui-renderer`, `karui-host`) need `source ~/.cache/rustron-libs/env.sh` first (it sets `LIBRARY_PATH` and `CXX`).
- Every cargo command for `karui-renderer` and `karui-host` (tests included) uses `--release`, so SpiderMonkey is built once and `target/release/karui` is never stale. Hand checks start with `cargo build -j 4 --release -p karui-host`.
- vitest always runs with `--maxWorkers=2`.
- The owner's real name never appears in code, docs, commits, fixtures, logs or release text; the public name is `darkharasho`. Fixtures must not contain home-directory paths either. Before every commit, run `git diff --cached | grep -inE "/home/|/Users/|C:\\\\Users"` and grep for the owner's real name; both must print nothing.
- Commit after each task. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push `main`. Pushing branch `m1-spike` to origin for CI is allowed (controller ruling 2026-12-20; the owner created the repo and runner for this).
- Read-only outside this repo: `~/Documents/GitHub/rustron-m3` (frozen at `0efed0a`), `~/Documents/GitHub/hml`, `~/Documents/GitHub/sai-rs`. Copy from them; never edit them. The one exception is the optional HML branch described above, and only if a task says so.
- Pin these exact versions: `gpui = "=0.3.0"`, `gpui_platform = { version = "=0.3.0", features = ["font-kit", "wayland", "x11"] }`, `mozjs = "=0.26.14"`, `react-reconciler@0.34.0`, `react@19.3.1`, `scheduler@0.28.0`, `tailwindcss@4.3.3`, `@tailwindcss/node@4.3.3`, `@tailwindcss/oxide@4.3.3`, `lightningcss@1.33.0`, `vite@8.3.4`, `@vitejs/plugin-react@6.1.2` (HML's installed versions).
- Spike gate (spec §6, verbatim): "**Go** if memory ≤ 50% of Electron's on both and launch is no slower; otherwise stop and report." Only these two rows gate. Launch tolerance is 5%, as in Rustron's bench, and the results always print the raw launch ratio. Completed runs is a validity precondition (INCOMPLETE → rerun); JS errors are reported, not gating.
- Skipped tests must say so: a test that can't run prints `SKIPPED: <reason>` and returns, and fails instead when `KARUI_REQUIRE_STAGE=1` (stage-dependent tests) or `KARUI_REQUIRE_HML=1` (`HML_DIR`-dependent tests) is set.
- A GPU is required (spec §3). When no usable GPU is found, the process prints a message naming the problem and exits with code 3. It never shows a blank window or crashes silently.
- The UI thread never blocks on JS (Rustron M3 D1).
- The spike supports only what the grid screen needs (inventory in Task 6/10/11). Anything else follows these rules:
  - unknown tag: rendered as `div`, with one `karui: unknown tag <x>` warning per tag
  - unknown class: ignored, with one warning per class
  - CSS declaration outside the subset: dropped, and listed in `karui-styles.report.txt`. This is a spike-only deviation from spec §5.5 (build-time error); M2 restores the error.

