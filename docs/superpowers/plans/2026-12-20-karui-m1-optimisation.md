# KarUI M1: Optimisation Pass Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bring the HML grid screen on KarUI under the spike bar (warm caches: memory ≤ 50% of Electron's, launch no slower than Electron + 5%; about ≤ 189 MB and ≤ 539 ms on the Task 14 numbers). First fix the bench so it measures warm and cold runs correctly. Then apply the measured levers one at a time, each with its own bench delta, and re-run the Linux gate.

**Architecture:** This plan continues `docs/superpowers/plans/2026-12-20-karui-m1-spike.md`. Its tasks are numbered 17 and up so the SDD ledger stays unambiguous. Tasks 15 (Windows bench) and 16 (results) of that plan still run after this pass. Task 17 fixes the bench and records a baseline. Tasks 18–23 are one lever each, in order of value for effort from the NO-GO analysis. Each lever task measures its own delta on Linux, warm and cold, and logs it to `docs/notes/m1-optimisation-log.md`. Task 24 re-runs the full gate. Task 25 is an optional heap investigation that runs only if memory still fails.

**Tech Stack:** Rust 1.100, GPUI 0.3.0 (vendored at `vendor/gpui`), gpui_renderer_wgpu 0.3.0 (vendored in Task 20), wgpu 31.0.1, mozjs 0.26.14 (SpiderMonkey 153), glibc malloc, Electron 44.8.0 (baseline only).

**Spec:** `docs/superpowers/specs/2026-12-20-karui-design.md` §6 (first gate). Inputs:
- the cost analysis `.superpowers/sdd/2026-12-20-karui-m1-spike/nogo-analysis.md` (controller-local, not committed; the numbers this plan needs are copied below)
- the ledger `progress.md` in the same directory

### Analysis numbers this plan relies on (Task 14, Linux, HML grid)

| Condition | KarUI launch | KarUI PSS | Electron launch | Electron PSS |
|---|---|---|---|---|
| Cold (Task 14 bench) | 902 ms | 260.8 MB | 611 ms | 399.8 MB |
| Warm GPU caches (by hand) | 686 ms | 231.8 MB | 513 ms | 378 MB |

Where the warm KarUI launch goes: about 0–100 ms main runtime plus the HML main eval; 105–305 ms GPUI window and wgpu device, with the page load waiting behind it; 305–378 ms renderer runtime, bundle and first render; 537–650 ms the JS IPC codec encoding the 369-game reply (about 113 ms in SpiderMonkey).

Where the warm KarUI memory goes: binary 41.7 MB, NVIDIA driver 34.5 MB, Mesa ICDs and libLLVM 18.9 MB, UI-thread heap 41.0 MB, SpiderMonkey 1 MB chunks 32.9 MB, ≥ 4 MB anon (malloc arenas) 43.9 MB, < 4 MB anon 16.6 MB. Cold adds 28.7 MB.

| # | Lever | Estimate (lower bound used for the 1/3 rule) | Task |
|---|---|---|---|
| 1 | Native IPC codec | −100 ms warm launch | 18 |
| 2 | Renderer start in parallel with window/GPU creation | −50 ms warm launch | 19 |
| 3 | Vulkan-only, chosen adapter only | −25 MB, −20 ms | 20 |
| 5 | SpiderMonkey GC tuning, both runtimes | −10 MB | 21 |
| 6 | Allocator (glibc arenas + trim) | −6 MB | 22 |
| 4 | Persisted wgpu pipeline cache | −100 ms cold-driver-cache launch | 23 |
| 7 | UI-thread heap profile | needs a profile first | 25 (optional) |

## Global Constraints

- Heavy commands (cargo build/test, `npm ci`, Vite builds, the bench) run under `nice -n 19 taskset -c 0-3`. Cargo always gets `-j 4`. Long commands are wrapped in `timeout`: builds `timeout 3600`, tests `timeout 1800`, the bench `timeout 2400`.
- No interactive commands (no `git rebase -i`, no prompts, no `npm init` without `-y`).
- Local Rust builds that touch mozjs (`karui-js`, `karui-electron`, `karui-renderer`, `karui-host`) need `source ~/.cache/rustron-libs/env.sh` first (it sets `LIBRARY_PATH` and `CXX`).
- Every cargo command for `karui-renderer` and `karui-host`, tests included, uses `--release`. SpiderMonkey is then built once, and `target/release/karui` is never stale. Hand checks start with `cargo build -j 4 --release -p karui-host`.
- vitest always runs with `--maxWorkers=2`.
- The owner's real name never appears in code, docs, commits, fixtures, logs or results. The public name is `darkharasho`. Fixtures and committed docs must not contain home-directory paths either. Before every commit, run `git diff --cached | grep -inE "/home/|/Users/|C:\\\\Users"` and grep for the owner's real name. Both must print nothing.
- Commit after each task. Stage files by name and never stage `.superpowers/`. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` (subagents use their own model's trailer, per the ledger ruling). Never push `main`. Pushing branch `m1-spike` to origin for CI is allowed; push no other branch.
- Read-only outside this repo: `~/Documents/GitHub/rustron-m3`, `~/Documents/GitHub/hml` and `~/Documents/GitHub/sai-rs`. Never edit HML. Never touch the owner's real HML profile (`~/.config/hml`) or the owner's real caches. Every bench and measure-only run uses isolated `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and `APPDATA` (Task 17).
- Pin these exact versions: `gpui = "=0.3.0"`, `gpui_platform = { version = "=0.3.0", features = ["font-kit", "wayland", "x11"] }`, `mozjs = "=0.26.14"`. The vendored `gpui_renderer_wgpu` stays 0.3.0 and gets the smallest diff the lever needs.
- Spike gate (spec §6, verbatim): "**Go** if memory ≤ 50% of Electron's on both and launch is no slower; otherwise stop and report." Only these two rows gate. Launch tolerance is 5%, and the results always print the raw launch ratio. Completed runs is a validity precondition: `completed == runs && runs >= 6` per engine, otherwise INCOMPLETE and a rerun. JS errors are reported but don't gate.
- **The gate is evaluated on warm runs** (controller ruling, 2026-12-20: that's how users launch). Cold runs are always run and reported beside it.
- A GPU is required (spec §3). When no usable GPU is found, the process prints a message naming the problem and exits with code 3. No lever may change that, and Task 20 must keep it working with GL removed.
- The UI thread never blocks on JS (Rustron M3 D1). New background work (renderer prestart, GC hints, malloc_trim, pipeline-cache writes) never runs on, or waits on, the UI thread.
- **Bench conditions are the same every time.** Bench windows open on the owner's desktop: don't move, focus or cover them during a run. Before each bench, write `uptime`, `nvidia-smi --query-gpu=driver_version --format=csv,noheader` and `git rev-parse --short HEAD` into `<out>/conditions.txt`. If the 1-minute load average is ≥ 1.5, wait and re-check. If the machine is still busy after 10 minutes, stop and report to the controller; don't bench on a busy machine.
- **Lever bench** (the command each lever task runs; `<NN-name>` is given per task):
  ```bash
  source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo build -j 4 --release -p karui-host -p karui-bench
  timeout 2400 nice -n 19 taskset -c 0-3 target/release/karui-bench --karui target/release/karui --karui-app target/stage/karui --electron ~/Documents/GitHub/hml/node_modules/electron/dist/electron --electron-app target/stage/electron --profile bench/fixtures/hml-profile --runs 6 --condition both --only karui --out results/2026-12-m1-linux-opt/<NN-name>
  ```
  If `target/stage/` is missing, rebuild it first with `node scripts/stage-hml.mjs` (Task 7). `results/` is gitignored, so the numbers that matter go into `docs/notes/m1-optimisation-log.md`, which is committed.
- **Lever rules.** Every lever task appends one row to the log: the warm and cold KarUI medians (launch ms, PSS MB) before and after, the deltas, and whether the lever reached ⅓ of its estimate.
  - "Before" is the state of the code now in the tree, from the previous logged row: its "after" numbers if that lever was kept, its "before" numbers if it was reverted. Never an older row.
  - Noise threshold: 15 ms launch, 2 MB memory. A delta inside it is "no change".
  - If a lever gives less than ⅓ of its estimate, record that and move on. No second attempt or tuning loop past the variants the task lists.
  - Keep the change if it helps either gated measure beyond noise and regresses neither beyond noise. Otherwise revert the code and commit only the log row, with the reason. Reverting means `git checkout -- <tracked files>` (including `Cargo.toml`/`Cargo.lock`) **and** deleting every file and directory the task created (its "Create" list; `git status --short` must then show only the log). Nothing of a reverted lever is committed.
- **Hand checks are isolated too.** Any hand run of `target/release/karui` (including `--smoke`) and the IPC tool (`karui --app-dir bench/ipc`, Electron's `bench/ipc`) sets `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and `APPDATA` to a fresh `mktemp -d` dir. A hand run of the HML stage also seeds that dir first with `node bench/prepare-profile.mjs bench/fixtures/hml-profile <dir> --now <ISO time>`. Without this, the staged HML (package name `hml`) would open the owner's real `~/.config/hml`, and KarUI would write into the owner's real `~/.cache/karui`.

## Review Focus

1. **Warm state leaking where it shouldn't.** Cold runs must never see a warm cache. One engine's warm store must never feed the other. Warm runs must never carry an HTTP or image cache, because covers come from the network for both engines. Test: Task 17 `cold_env_never_points_at_warm_store` and `prune_keeps_only_gpu_and_code_caches`.
2. **IPC values the native codec could quietly change.** Errors with `cause` and stack, sparse arrays with extra keys, `-0`, a Node `Buffer` arriving as `Uint8Array`, shared references and cycles, and refused values (functions, symbols) must throw Electron's `An object could not be cloned.`. A page that replaced `JSON`, `Object` or `Map` after load must not break it. Test: Task 18 `wire_matches_codec_on_karui_js` (the whole corpus) and `wire_survives_replaced_globals`.
3. **A page load superseded or closed while its renderer was prestarted.** Cases: reload, a second `loadURL`, and window close before the UI handles `LoadUrl`. The result must be exactly one live renderer per page and no orphaned renderer thread at exit. Test: Task 19 `prestart_for_other_url_is_dropped`, `prestart_dropped_when_window_destroyed` and `close_all_drops_prestarted_pages`.
4. **Stale GPU state on disk.** Cases: a driver hint naming a GPU that is gone, a user who sets their own Vulkan loader env, and a corrupt or other-driver pipeline-cache file. The app must fall back to full adapter selection or an empty cache. It must never exit 3 while a working GPU exists, the retry must keep HML's single-instance lock working, and games HML launches must never inherit the pin. Test: Task 20 `pin_respects_user_vulkan_env`, `pin_respects_user_gpu_choice`, `stale_pin_retries_unpinned` and `children_lose_the_pin`, plus its stale-pin hand checks; Task 23 `corrupt_pipeline_cache_is_ignored` and its corrupt-file hand check.
5. **A long-running app after the idle hints.** The shrinking GC and `malloc_trim` run once per quiet period of a page, never once per batch, and never on the UI thread. Test: Task 21 `gc_hint_once_per_quiet_period`; Task 22 `trim_runs_off_the_ui_thread`.

---

## File structure (what this pass adds or changes)

```
crates/karui-bench/src/warm.rs        NEW (T17): Condition, WarmStore, run env, cache pruning
crates/karui-bench/src/{lib,gate,main}.rs   T17: condition-aware runs, report, gate on warm
crates/karui-host/src/bench.rs        T17: first_screen() decision (pure, testable)
crates/karui-js/src/engine/clone.rs   T18: cloneSerialize / cloneDeserialize natives
crates/karui-electron/js/shared/wire.js NEW (T18): v2 wire (native) with v1 codec fallback
crates/karui-host/src/prestart.rs     NEW (T19): prepare_page + command forwarder prestart
vendor/gpui_renderer_wgpu/            NEW (T20, or T23 if T20 was reverted): vendored 0.3.0, Vulkan-only, adapter hint, (T23) pipeline cache
crates/karui-host/src/gpu_pin.rs      NEW (T20): Vulkan driver pin from the adapter hint
crates/karui-js/src/ops/child.rs      T20: children don't inherit the pin (child_env_scrub)
crates/karui-js/src/gc.rs             NEW (T21): GcTuning, process default, shrink GC native
crates/karui-host/src/idle.rs         NEW (T21, or T22 if T21 was reverted): per-page quiet-period hints (GC, malloc_trim)
crates/karui-host/tests/pipeline_cache.rs NEW (T23): load/store tests of the vendored crate's pipeline_cache module
docs/notes/vendor-gpui-renderer-wgpu.md NEW (T20)
docs/notes/m1-optimisation-log.md     NEW (T17), one row per lever task
docs/results/2026-12-m1-linux-opt.md  NEW (T24)
```

---

### Task 17: Bench fixes (warm and cold, isolation, validity) and the baseline

**Files:**
- Create: `crates/karui-bench/src/warm.rs`, `docs/notes/m1-optimisation-log.md`
- Modify: `crates/karui-bench/src/lib.rs`, `src/gate.rs`, `src/main.rs`; `crates/karui-host/src/bench.rs`, `crates/karui-host/src/launch.rs` (`Ui::report_first_screen`, `Ui::open`, `Host::start`)
- Test: `crates/karui-bench/tests/gate.rs`, `crates/karui-bench/tests/warm.rs` (new), `crates/karui-host/tests/bench.rs`

**Interfaces:**
- Consumes: `run_once`, `measure_only`, `summarize`, `evaluate`, `verdict`, `render_markdown` (Task 14); `Ui::report_first_screen` (launch.rs:297)
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)] #[serde(rename_all = "lowercase")] pub enum Condition { #[default] Cold, Warm }` in `warm.rs`, re-exported from `lib.rs`. `RunResult` gains `#[serde(default)] pub condition: Condition`.
  - `pub struct WarmStore` in `warm.rs`:
    - `WarmStore::new(root: &Path) -> Result<WarmStore>`
    - `fn xdg_cache(&self, engine: Engine) -> PathBuf` (`<root>/<engine>/xdg-cache`, persistent)
    - `fn restore_into(&self, engine: Engine, user_data: &Path) -> Result<()>`
    - `fn save_from(&self, engine: Engine, user_data: &Path) -> Result<()>`
    - `fn prune(&self, engine: Engine) -> Result<Vec<String>>` returns the removed entries
  - `pub const ELECTRON_WARM_DIRS: &[&str] = &["GPUCache", "Code Cache", "GrShaderCache", "ShaderCache", "DawnGraphiteCache", "DawnWebGPUCache"]`. These are Chromium's GPU, shader and V8 code caches under userData (`<appData>/hml`). The HTTP `Cache` is deliberately excluded (network symmetry).
  - `pub const XDG_CACHE_KEEP: &[&str] = &["nvidia", "mesa_shader_cache", "mesa_shader_cache_db", "radv_builtin_shaders", "karui"]`. `prune` deletes every other top-level entry of a warm `xdg-cache` after each run (case-insensitive prefix match, so `radv_builtin_shaders64` is kept). For Windows' `LOCALAPPDATA` (same dir, Task 15) the list also keeps `d3dscache`, `amd` and `intel`; `nvidia` already covers `NVIDIA`. After the baseline run, list what each engine actually wrote there and extend the list only with GPU/shader caches, never with an HTTP or image cache. Record the final list in the report header.
  - `pub fn run_env(run_root: &Path, condition: Condition, warm: Option<(&WarmStore, Engine)>) -> Vec<(&'static str, PathBuf)>`:
    - `XDG_CONFIG_HOME` = `APPDATA` = `<run_root>/appdata`, always fresh
    - `XDG_CACHE_HOME` = `LOCALAPPDATA` = `<run_root>/cache` when cold, or `warm.xdg_cache(engine)` when warm. `LOCALAPPDATA` is set on every OS (harmless on Linux). On Windows (Task 15) it isolates the driver shader caches (`NVIDIA`, `D3DSCache`, `AMD`, `Intel`) and electron-updater's `<name>-updater` dir from the owner's real profile, the way `XDG_CACHE_HOME` does on Linux.
    - `run_once` and `measure_only` both use it.
  - CLI additions, on top of Task 14's:
    - `--condition cold|warm|both` (default `both`)
    - `--only karui|electron`
    - `karui-bench --measure-only [--warm-root <dir>] -- <cmd> [args…]`. Measure-only runs in a fresh isolated root. With `--warm-root`, `XDG_CACHE_HOME` is `<dir>/xdg-cache` and one warm-up launch runs first and is discarded. It prints `condition=cold|warm` before `memory_mb=`.
  - Warm runs per engine: one warm-up run (discarded, but logged), then `--runs` measured runs. Each run still gets a fresh stage copy and a fresh `prepareProfile` appData. In the warm block the stage copy goes to a stable path, `<warm root>/<engine>/stage`, deleted and re-copied before each run, so file URLs and script paths stay the same from run to run, as for an installed app (anything a cache keys by path can hit). Cold runs keep the per-run temp path. For Electron, `restore_into(<appData>/hml)` runs after `prepare_profile` and before spawn, and `save_from` runs after the `fetchedAt` check. `prune` runs after every warm run. Order: the cold block, then the warm block, alternating engine order per run as before.
  - `gate.rs`:
    - `spike_complete(k, e)` becomes `k.completed == k.runs && e.completed == e.runs && k.runs >= SPIKE_RUNS && e.runs >= SPIKE_RUNS`.
    - New `pub struct ConditionSummary { pub condition: Condition, pub karui: Summary, pub electron: Option<Summary> }`.
    - New `pub fn render_report(header: &str, warm: Option<&ConditionSummary>, cold: Option<&ConditionSummary>, tol: f64) -> String`.
      - Warm section first, headed `## Warm caches (gating)`. Its verdict line is `**Verdict (warm, gating): <V>**`.
      - Then `## Cold caches (reported, not gating)`, with the line `Cold verdict (reported, not gating): <V>`.
      - With no Electron summary, each section prints KarUI's medians and `no verdict (KarUI only)`.
      - A cold-only run prints `cold-only run: not the gate`.
  - `report.md` has the two sections, then the per-run table with a `Condition` column. `runs.jsonl` rows carry `condition`.
  - `karui-host/src/bench.rs`:
    - `pub enum FirstScreen { NotYet, WaitingForWindow(u32), Ready(u32) }`
    - `pub fn first_screen(candidates: &[(u32, usize, bool)]) -> FirstScreen`, where each tuple is `(web contents id, reachable Img count, window shown)`. It returns `Ready` when imgs ≥ `FIRST_SCREEN_IMGS` and the window is shown, `WaitingForWindow` when the count is reached but the window isn't shown, `NotYet` otherwise.
    - `Ui` remembers a waiting web contents id. `report_first_screen` checks the dirty set plus the waiting id. `Ui::open` sends `Msg::Wake` into the inbox when the window has opened (Ui keeps an `async_channel::Sender<Msg>` clone from `Host::start`), so a batch that arrived before the window still gets reported.

- [ ] **Step 1: Write the failing tests.**
  - `gate.rs`:
    - `spike_complete_uses_runs`: (runs 6, completed 6) → complete; (7, 7) → complete; (7, 6) → `INCOMPLETE (rerun)`; (5, 5) → `INCOMPLETE (rerun)`. Update the `spike()` helper so `runs` is set; the existing 5-completed case stays INCOMPLETE.
    - `report_gates_on_warm`: warm passes and cold fails → contains `**Verdict (warm, gating): GO**` and `Cold verdict (reported, not gating): NO-GO`
    - `report_without_electron_has_no_verdict`: contains `no verdict (KarUI only)` and the KarUI medians
    - `cold_only_is_not_the_gate`
    - `run_result_without_condition_reads_as_cold`: a Task 14 `runs.jsonl` line parses with `Condition::Cold`
  - `warm.rs` (tests dir):
    - `cold_env_never_points_at_warm_store`: every path from `run_env(root, Cold, Some(..))` is under `root`
    - `warm_env_uses_engine_store`: Karui and Electron get different `XDG_CACHE_HOME`, `LOCALAPPDATA` equals `XDG_CACHE_HOME`, and `XDG_CONFIG_HOME` and `APPDATA` stay under the run root
    - `restore_then_save_round_trips_electron_dirs`: a userData with `GPUCache/a`, `Code Cache/b` and `Cache/c` → save → restore into a fresh dir → `GPUCache/a` and `Code Cache/b` are there and `Cache` is not
    - `prune_keeps_only_gpu_and_code_caches`: an xdg-cache with `nvidia/`, `mesa_shader_cache/`, `radv_builtin_shaders64/`, `hml/` and `fontconfig/` → only the first three remain, and the returned list names `hml` and `fontconfig`
    - `karui_restore_is_a_no_op`
  - `karui-host/tests/bench.rs`:
    - `first_screen_waits_for_the_window`: `[(2, 12, false)]` → `WaitingForWindow(2)`
    - `first_screen_ready_when_shown`: `[(2, 12, true)]` → `Ready(2)`
    - `first_screen_not_yet_below_ten`: `[(2, 9, true)]` → `NotYet`
- [ ] **Step 2: Run them and see them fail.**
  Run: `timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-bench && source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test bench`
  Expected: compile errors or FAIL on the new names.
- [ ] **Step 3: Implement** the interfaces above, wiring `run_env` into both `run_once` and `measure_only` (the Task 14 review: measure-only used the real profile and cache dirs).
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: PASS, with no warnings from `karui-bench`.
- [ ] **Step 5: Record the baseline** on the current code, before any lever (both engines, both conditions).
  - Run: `timeout 2400 nice -n 19 taskset -c 0-3 target/release/karui-bench --karui target/release/karui --karui-app target/stage/karui --electron ~/Documents/GitHub/hml/node_modules/electron/dist/electron --electron-app target/stage/electron --profile bench/fixtures/hml-profile --runs 6 --condition both --out results/2026-12-m1-linux-opt/00-baseline` (build first, as in the lever bench; write `conditions.txt` first).
  - Then run `karui-bench --measure-only -- target/release/karui --app-dir bench/empty` and the same with `--no-renderer`, each cold and with `--warm-root results/2026-12-m1-linux-opt/00-baseline/warm-measure`. Save the output to `00-baseline/baselines.txt`.
  - Run the IPC tool on both engines (as in Task 14, but isolated: `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and `APPDATA` set to a fresh `mktemp -d` dir, per Global Constraints) and save it to `00-baseline/ipc.txt`.
  - Expected: 6 completed runs per engine per condition. The KarUI cold medians should be near Task 14's (902 ms / 260.8 MB). If they are more than 10% off, stop and report.
- [ ] **Step 6: Start the log.** Create `docs/notes/m1-optimisation-log.md` with:
  - a header: what the log is, plus the noise threshold and lever rules from Global Constraints
  - the baseline row: warm and cold medians for both engines, and IPC medians
  - **the bars**, computed from this baseline's Electron **warm** medians: memory bar = 0.5 × Electron warm PSS, launch bar = 1.05 × Electron warm launch. These replace the 189 MB / 539 ms estimates.
  - the empty-renderer and no-renderer baselines, cold and warm
  - the lever table header: `| Task | Lever | Estimate | Warm launch (ms) | Δ | Warm PSS (MB) | Δ | Cold launch (ms) | Δ | Cold PSS (MB) | Δ | ≥ ⅓ estimate | Kept |`
- [ ] **Step 7: Commit.** Message: `fix(bench): warm and cold runs, gate on warm, isolated measure-only, first-screen race; optimisation baseline`.

### Task 18: Native IPC codec (lever 1)

**Files:**
- Create: `crates/karui-electron/js/shared/wire.js`, `crates/karui-electron/tests/codec/check-wire.js`
- Modify:
  - `crates/karui-js/src/engine/clone.rs` (natives), `crates/karui-js/Cargo.toml` (`base64 = "0.22"`)
  - `crates/karui-electron/js/electron/web_contents.js` (the `codec.encode` calls at :74 and :81, `codec.decode` at :237)
  - `crates/karui-electron/js/renderer/ipc_renderer.js` (:21, :32, :47)
  - `crates/karui-electron/js/renderer/runtime.js`
  - `crates/karui-electron/src/renderer.rs` (`BUNDLED`, capability capture)
  - `crates/karui-renderer/js/renderer_setup.js` and `crates/karui-electron/js/fake/renderer_setup.js` (hand over the capability)
  - `crates/karui-host/src/commands.rs` (`ipc_channel`)
- Test: `crates/karui-electron/tests/codec_suite.rs`; a new `#[cfg(test)] mod tests` at the end of `crates/karui-host/src/commands.rs` (there is no test module there today, and no existing `ipc_channel` test)

**Interfaces:**
- Consumes: `js/shared/codec.js` `encode`/`decode` (v1, unchanged); `clone.rs`'s `structuredClone` native (pattern to copy: callbacks, `report_error`, the `{ dataCloneError }` throw)
- Produces:
  - Natives on `internal.ops`, next to `structuredClone` in `clone::NATIVES`:
    - `cloneSerialize(value) -> string`: `JS_WriteStructuredClone` with `StructuredCloneScope::DifferentProcess` (so another runtime in the process can read it), the bytes as standard base64. An uncloneable value throws `{ dataCloneError: message }`, as `structuredClone` does.
    - `cloneDeserialize(text) -> value`: base64 → `JS_ReadStructuredClone` in the calling realm.
  - `shared/wire.js` (CommonJS, no requires except `shared/codec`; takes every built-in it uses once at load, like codec.js):
    - `createWire(native) -> { encode(message) -> string, decode(text) -> value }`, where `native` is `{ serialize, deserialize }` or `null`.
    - With a native, `encode` returns the v2 envelope `{"v":2,"channel":<message.channel if a string, else null>,"sc":"<base64>"}`. A `dataCloneError` becomes `new Error('An object could not be cloned.')` (Electron's message, as `cloneError()` in codec.js).
    - Without a native, `encode` is `codec.encode`.
    - `decode` reads v2 (needs the native; without one it throws `Error('karui: v2 IPC message without the native codec')`) and always reads v1.
  - Main side: `createWire({ serialize: internal.ops.cloneSerialize, deserialize: internal.ops.cloneDeserialize })`.
  - Renderer side: the user script is a page script with no `internal`. `renderer_setup.js` (both the karui-renderer one and the fake one) defines `globalThis.__karuiCloneNative = { serialize, deserialize }` with `Object.defineProperty(globalThis, '__karuiCloneNative', { value, enumerable: false, writable: false, configurable: true })` right before `run(boot.userScript, …)`. It must be `configurable: true`: the user script is strict mode, and `delete` of a non-configurable property throws a TypeError there. `renderer_user_script` emits, before `defs`: `var cloneNative = globalThis.__karuiCloneNative || null; delete globalThis.__karuiCloneNative;` and calls `req('renderer/runtime').start(<config>, preload, cloneNative)`. Right after `run(boot.userScript, …)` returns, `renderer_setup.js` also runs `delete globalThis.__karuiCloneNative;`, so the capability is gone even if the user script threw or returned early. Page scripts run after that, so they never see it. `BUNDLED` gains `"shared/wire"`.
  - `ipc_channel(payload)` also reads the v2 envelope's top-level `channel`.
  - `context_bridge.js:53` stays on the v1 codec (not a hot path).

- [ ] **Step 1: Write the failing tests.**
  - `codec_suite.rs`:
    - `wire_matches_codec_on_karui_js`: a `karui_js::Runtime::with_extensions(options, vec![wire_test_extension()])` running `tests/codec/check-wire.js` as its main script. Don't add `karui_electron::extension()`: its setup script (`electron/setup.js`) calls `appInfo` and starts the UI pump, and this test has no `AppSpec` or UI port.
      - `wire_test_extension()` is `Extension { ops: OpRegistry::new(), sources: &[("wiretest/setup.js", WIRE_SETUP)], builtins: &[], setup: Some("wiretest/setup.js") }`, where `WIRE_SETUP` is a `const &str` in `codec_suite.rs`: `globalThis.__cloneNative = { serialize: internal.ops.cloneSerialize, deserialize: internal.ops.cloneDeserialize };`. Setup scripts get `internal`; main scripts don't.
      - `check-wire.js` loads `js/shared/codec.js` and `js/shared/wire.js` from their files with `new Function('module', 'exports', 'require', source)`, the way `check-node.mjs` loads `codec.js`. The `require` it passes maps `'shared/codec'` to the loaded codec. It then builds `native = createWire(globalThis.__cloneNative)` and `js = createWire(null)`, and:
      - checks every `corpus` value from `corpus.js`, wrapped as `{ k: 'event', channel: 'c', args: [x] }`: `native.decode(native.encode(m))` deep-equals `js.decode(js.encode(m))`, including `identityShape` (copy it from check-node.mjs)
      - checks that every `refused` value throws an `Error` whose message is exactly `An object could not be cloned.` in both
      - checks that `native.encode` output parses as JSON with `v === 2` and `channel === 'c'`
      - exits 0 only if everything passed
    - `wire_survives_replaced_globals`: same harness. After `wire.js` has loaded, replace `globalThis.JSON`, `Object.keys` and `Map.prototype.set` with throwing functions, then round-trip `{ a: [1, new Map([[1, 2]])] }`. It must succeed.
  - `commands.rs` (new test module): `ipc_channel_reads_v1`: a v1 payload from `codec.encode({ k: 'send', channel: 'hml:searchGames', args: [] })` (paste the encoded text) → `Some("hml:searchGames")`. This passes before the change and guards it. `ipc_channel_reads_v2_envelope`: `{"v":2,"channel":"hml:searchGames","sc":"AA=="}` → `Some("hml:searchGames")`. `{"v":2,"channel":null,"sc":"AA=="}` → `None`.
- [ ] **Step 2: Run them and see them fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-electron --test codec_suite && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --lib ipc_channel`
  Expected: FAIL (no `wire.js`, no natives, no v2 reading in `ipc_channel`). `ipc_channel_reads_v1` passes.
- [ ] **Step 3: Implement** the natives, `wire.js` and the capability handover, then switch the use sites listed under Files.
  - If the corpus finds a kind SpiderMonkey's clone round-trips differently from the v1 codec (likely suspects: Error `stack`/`cause`, extra keys on arrays), try to fix it inside the native read/write.
  - If that can't be done without a JS walk over the value, stop and report BLOCKED with the list of differing cases. Never ship a semantic change.
- [ ] **Step 4: Run the tests and see them pass.**
  - Run Step 2's command. Expected: PASS.
  - Also run, all expected to PASS:
    - `cargo test -j 4 -p karui-electron` (the full `electron_suite`, whose `ipc` and `preload` `.out` files are Electron 44.8.0's recorded output, plus `codec_suite`)
    - `cargo test -j 4 -p karui-js`
    - `cargo test -j 4 --release -p karui-renderer`
    - `HML_DIR=~/Documents/GitHub/hml KARUI_REQUIRE_HML=1 KARUI_REQUIRE_STAGE=1 cargo test -j 4 --release -p karui-host --test headless_hml`
    - each under `nice -n 19 taskset -c 0-3 timeout 1800`
- [ ] **Step 5: Measure.**
  - Run the lever bench with `<NN-name>` = `18-native-codec`.
  - Run the IPC tool on KarUI, isolated as in Task 17 Step 5, and save it to `18-native-codec/ipc.txt`.
  - Append the log row with estimate −100 ms (⅓ = 33 ms), plus a note on the IPC median before and after. Apply the lever rules.
- [ ] **Step 6: Commit.** Message: `perf(ipc): native structured-clone wire (v2) with the JS codec as fallback`.

### Task 19: Start the renderer while the window and GPU are being created (lever 2)

**Files:**
- Create: `crates/karui-host/src/prestart.rs`, `crates/karui-host/tests/fixtures/prestart/` (`a.html`, `b.html`, one script, `karui-styles.json`)
- Modify:
  - `crates/karui-host/src/commands.rs`: split `load_url` (:532–624) into `prepare_page` and the part that installs the page; add the prestart map and cleanup on window destroy and in `close_all`; make `type Deliver` `pub`; add `pub(crate) fn retire(handle: RendererHandle)` (what `Page::drop` does today) and the test diagnostic `pub fn retired_renderers() -> Vec<String>` (thread names waiting in `RETIRED`)
  - `crates/karui-host/src/launch.rs` (`Host::start`: the command forwarder; `Host::finish`: join `karui-cmd`)
  - `crates/karui-host/src/lib.rs`
- Test: `crates/karui-host/tests/prestart.rs` (new)

**Interfaces:**
- Consumes: `karui_electron::channel` / `UiHandle.commands` (port.rs); `HostCore::load_url`; `karui_renderer::spawn`; `RendererHandle`; `Deliver = Arc<dyn Fn(u32, RendererOutput) + Send + Sync>`
- Produces:
  - `pub struct PreparedPage { pub url: String, pub renderer: Option<RendererHandle>, pub styles: StyleTable, pub early: Vec<RendererOutput> }` and `pub enum PageError { NotAFile, Read(String), Scripts(String) }` in `prestart.rs`.
    - `PreparedPage` implements `Drop`: if `renderer` is still `Some`, it calls `commands::retire(handle)` (close the inputs, push the thread on `RETIRED`), exactly as `Page::drop` does. A plain `RendererHandle` has no `Drop`, so without this a dropped prestart would detach its thread and `join_retired` would never see it. Adoption takes the handle out with `Option::take`.
    - `early` holds outputs that reached `on_renderer_output` for this wc before the page was adopted. They are replayed in order on adoption. (The forwarder sends `Msg::Wake` microseconds after the spawn, and a renderer needs milliseconds to produce output, so this is a guard, not the normal path. Without it an output ahead of the Wake would lose the page's first batch.)
  - `pub fn prepare_page(wc: u32, url: &str, preload: Option<&str>, viewport: (f32, f32), ipc_tap: UnboundedSender<UiEvent>, deliver: Deliver) -> Result<PreparedPage, PageError>`. `preload` is the preload **path**, from `UiCommand::CreateWindow`'s own `preload` field (not from `options`); `prepare_page` reads it with `read_preload`, as `load_url` does today. This is the body of today's `load_url` after `file_url_path`: read the HTML, run `page_scripts_from_html`, build the `RendererBoot` with a fresh nonce, `spawn` the renderer, load `karui-styles.json`. Errors are counted and printed as today, by the caller.
  - `pub type Prestarted = Arc<Mutex<HashMap<u32, PreparedPage>>>`
  - `pub struct PrestartParts { pub ipc_tap: UnboundedSender<UiEvent>, pub deliver: Deliver, pub map: Prestarted }`
  - `HostCore` gains:
    - `pub fn enable_prestart(&mut self) -> PrestartParts` (not called in `--no-renderer` mode)
    - `pub fn renderers_spawned(&self) -> usize` (diagnostic for tests)
  - `load_url(wc, url)` first takes `map[wc]`. If its `url` equals the new URL it adopts it: no spawn, then drain `c.queue` into it as today, then replay `early`. Otherwise it drops the entry and calls `prepare_page`. `WindowOp::Destroy` and `Close` remove `map[wc]`, and `close_all` clears the whole map. A dropped `PreparedPage` retires its renderer (its `Drop`, above), so exit still joins it.
  - `on_renderer_output(wc, out)`: when `wc` has no installed page but `map[wc]` exists, push `out` onto that entry's `early` instead of dropping it.
  - `pub struct Prestarter` with `fn observe(&mut self, cmd: &UiCommand)`. On `CreateWindow` it remembers `wc → (preload, (width, height))`: `preload` from the command's `preload` field, width and height from `options` with HostCore's defaults (800×600). On `LoadUrl` with a file URL for a known `wc` it calls `prepare_page` **without holding the map lock**, then locks only to insert the result (the UI thread locks the same map, and must never wait on file reads or a spawn). Errors are ignored here; HostCore reports them when it handles the command itself. With `KARUI_TRACE` set it prints `prestart: wc=<wc> <url>` to stderr when it inserts.
  - `Host::start` creates the karui-electron channel with a no-op waker, and spawns a thread `karui-cmd` that loops: `recv` → `prestarter.observe(&cmd)` → forward to the UI's own `mpsc` → `msgs.try_send(Msg::Wake)`. So the UI drains only after the command (and any prestart) is in place. The thread ends when the main process's command sender drops. `Host::finish` joins `karui-cmd` after the main thread has finished and before `close_all`, so a prestart still being inserted can't outlive `close_all` and miss `join_retired`. Headless mode is unchanged.

- [ ] **Step 1: Write the failing tests** (`tests/prestart.rs`, on a small static page fixture under `crates/karui-host/tests/fixtures/prestart/` with `a.html` and `b.html` (two pages sharing one script) and a `karui-styles.json`). Each test uses its own wc number (the tests share the process-wide `RETIRED` list):
  - `prestarted_page_is_adopted`: `enable_prestart`, `prepare_page` for `file://…/a.html` inserted for wc 2, then `handle(CreateWindow …)` and `handle(LoadUrl same url)` → `renderers_spawned() == 0` and the map is empty
  - `prestart_for_other_url_is_dropped`: prestart `a.html` for wc 3, LoadUrl `b.html` → `renderers_spawned() == 1`, the map is empty, and `retired_renderers()` contains `karui-renderer-3`
  - `prestart_dropped_when_window_destroyed`: prestart for wc 4, then `WindowOp::Destroy` before LoadUrl → the map is empty and `retired_renderers()` contains `karui-renderer-4` (proves the drop retired the thread rather than detaching it); after `close_all`, `join_retired(3 s)` returns `true`
  - `close_all_drops_prestarted_pages`: prestart for wc 5, `close_all` → the map is empty and `retired_renderers()` contains `karui-renderer-5`
  - `prestarter_starts_only_file_urls_of_known_windows`: `observe(LoadUrl https://…)` and a LoadUrl for an unknown wc → the map stays empty
- [ ] **Step 2: Run them and see them fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test prestart`
  Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run the tests and see them pass.**
  - Run Step 2's command. Expected: PASS.
  - Also run `cargo test -j 4 --release -p karui-host` in full, with `HML_DIR` and the `KARUI_REQUIRE_*` flags as in Task 18. Expected: PASS, including the `headless_hml`, `events`, `images` and `hml_interact` tests.
- [ ] **Step 5: Hand check.**
  - Isolate the run as Global Constraints say (fresh `XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`APPDATA`, seeded with `node bench/prepare-profile.mjs`; never the owner's `~/.config/hml`). Run `KARUI_TRACE=1 target/release/karui --app-dir target/stage/karui`. The grid shows, and closing the window exits 0.
  - Check that `prestart: wc=<n> …` is printed after `cmd: CreateWindow` and before `cmd: LoadUrl`. The UI prints `cmd:` lines only when it drains, after the window and GPU are up, so this order shows the renderer started while the window was being created.
- [ ] **Step 6: Measure.** Run the lever bench with `19-renderer-prestart`. Log the row with estimate −50 ms (⅓ = 17 ms) and apply the lever rules.
- [ ] **Step 7: Commit.** Message: `perf(host): prestart the page's renderer while the window and GPU are created`.

### Task 20: Vulkan-only, chosen adapter only (lever 3)

**Files:**
- Create:
  - `vendor/gpui_renderer_wgpu/`: a copy of `$(ls -d ~/.cargo/registry/src/*/gpui_renderer_wgpu-0.3.0)`, keeping `LICENSE-APACHE` and dropping `benches/` only if Cargo.toml doesn't reference it
  - `docs/notes/vendor-gpui-renderer-wgpu.md`
  - `crates/karui-host/src/gpu_pin.rs`
- Modify:
  - root `Cargo.toml` (`[patch.crates-io] gpui_renderer_wgpu = { path = "vendor/gpui_renderer_wgpu" }`), `Cargo.lock`
  - `vendor/gpui_renderer_wgpu/src/wgpu_context.rs` (`instance()` at :492–500; `select_adapter_and_device` at :526–600)
  - `crates/karui-host/src/main.rs`, `launch.rs` (`exit_no_gpu`) and `lib.rs` (`pub mod gpu_pin;`, needed by the integration test)
  - `crates/karui-js/src/ops/child.rs` (children don't inherit the pin; see below)
- Test: `crates/karui-host/tests/gpu_pin.rs` (new), `crates/karui-host/tests/smoke.rs` (existing)

**Interfaces:**
- Consumes: gpui_renderer_wgpu 0.3.0. `WgpuContext::instance` requests `Backends::VULKAN | Backends::GL`. `select_adapter_and_device` calls `enumerate_adapters(Backends::all())`, then sorts by device-id override, compositor GPU, type and backend, and takes the first adapter whose surface configures. Linux only: gpui_platform uses this crate only on `target_os = "linux"`, and Windows uses DirectX, so this task changes nothing on Windows.
- Produces:
  - Vendored-crate diff (keep it this small, and list every hunk in the notes file, the way `docs/notes/vendor-gpui.md` does):
    1. `instance()` uses `wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN)` (wgpu's standard `WGPU_BACKEND` env stays the escape hatch).
    2. After the adapter is chosen, when env `GPUI_ADAPTER_HINT_FILE` is set, the crate writes `<vendor hex> <device hex> <device_type:?> <driver>` (one line, from `AdapterInfo`) to that path, write-then-rename and errors ignored.
  - `gpu_pin.rs`:
    - `pub fn driver_glob(vendor: u32, device_type: &str) -> Option<&'static str>`: `0x10de` → `*nvidia*`, `0x1002` → `*radeon*`, `0x8086` → `*intel*`, `Cpu` or anything else → `None`. These match the ICD manifest names in `/usr/share/vulkan/icd.d/`, e.g. `nvidia_icd.x86_64.json`, `radeon_icd.x86_64.json`.
    - `pub fn pin_env(hint: Option<&str>, get: &dyn Fn(&str) -> Option<String>) -> Option<(&'static str, String)>`: returns `("VK_LOADER_DRIVERS_SELECT", glob)` only when the hint parses and maps to a glob, and none of these is set: the user's Vulkan loader env (`VK_LOADER_DRIVERS_SELECT`, `VK_LOADER_DRIVERS_DISABLE`, `VK_DRIVER_FILES`, `VK_ICD_FILENAMES`), the user's GPU choice (`GPUI_DEVICE_ID`, `DRI_PRIME`, `__NV_PRIME_RENDER_OFFLOAD`; a pin from an older hint would silently override it), or `KARUI_GPU_UNPINNED`.
    - `pub fn hint_path(xdg_cache: &Path) -> PathBuf` (`<xdg cache>/karui/gpu-adapter`).
    - `pub const CHILD_ENV_SCRUB: &[&str] = &["VK_LOADER_DRIVERS_SELECT", "KARUI_GPU_PINNED", "KARUI_GPU_UNPINNED", "GPUI_ADAPTER_HINT_FILE", "GPUI_PIPELINE_CACHE_DIR"]` and `pub fn child_env_scrub(get: &dyn Fn(&str) -> Option<String>) -> Vec<&'static str>`: the whole list when `KARUI_GPU_PINNED=1`, the list without `VK_LOADER_DRIVERS_SELECT` otherwise (then it is the user's own and children keep it). Put the list and the function in `karui-js` (`karui_js::child_env_scrub`, re-exported from `gpu_pin.rs`), because `ops/child.rs` applies it.
  - Children never inherit the pin. HML launches games and tools, and a game started with `VK_LOADER_DRIVERS_SELECT='*radeon*'` would be stuck on KarUI's GPU (Proton on a hybrid laptop would lose the NVIDIA GPU). `karui-js` `ops/child.rs` calls `command.env_remove(name)` for each name from `child_env_scrub(&|k| std::env::var(k).ok())`, after any `command.envs(...)`, so an explicit `env: { ...process.env }` is scrubbed too.
  - `main.rs` (Linux, GUI modes only, first thing in `main` before any thread starts; `std::env::set_var` is `unsafe` in edition 2024, so add a `// SAFETY:` comment saying no other thread exists yet):
    - set `GPUI_ADAPTER_HINT_FILE`
    - apply `pin_env`, and when it pins, also set `KARUI_GPU_PINNED=1`
    - the cache root is `$XDG_CACHE_HOME`, or `~/.cache` when unset
  - `exit_no_gpu`: when `KARUI_GPU_PINNED=1` (Linux), it doesn't exit. Instead it deletes the hint and **replaces the process** with `std::os::unix::process::CommandExt::exec` on `std::env::current_exe()` with the same args, `KARUI_GPU_UNPINNED=1` set and `VK_LOADER_DRIVERS_SELECT` and `KARUI_GPU_PINNED` removed (`Command::env`/`env_remove`, not the process env). Don't spawn a child and wait for it: HML takes the single-instance lock (`app.requestSingleInstanceLock()`, a Unix socket at `<userData>/RustronSingleton`) before it opens its window. A child would find the lock held by its waiting parent, hand over its argv and quit, and the app would exit without a window. `exec` keeps the pid, closes the lock's socket (Rust and tokio open sockets close-on-exec), and the new image takes the stale lock (`single_instance.rs` removes a socket nobody listens on). It also runs no static destructors, as `leave()` requires. If `exec` itself returns an error, print it and fall through to the normal exit 3. `KARUI_GPU_UNPINNED` prevents a second retry, so a machine with no GPU still exits 3 with the message.

- [ ] **Step 1: Measure first, with no code.**
  - Vendor the crate with only hunk 1 (Vulkan-only), build, and run the lever bench as `20a-vulkan-only`.
  - Find which adapter GPUI picks on this machine (it has an AMD iGPU and an NVIDIA GPU; GPUI prefers the compositor's GPU, so it may well be the AMD one). One way: temporarily add hunk 2 (it only writes a file when `GPUI_ADAPTER_HINT_FILE` is set) and read the hint after an isolated hand run.
  - Then run the bench again with `VK_LOADER_DRIVERS_SELECT` set to **that adapter's** glob (`*radeon*` for vendor `0x1002`, `*nvidia*` for `0x10de`) exported in the bench's shell (children inherit it) as `20b-pinned-by-env`. Pinning a different GPU than GPUI would pick measures a GPU switch, not the saving.
  - Also capture `grep -E "libLLVM|gallium|EGL_mesa|vulkan_radeon|vulkan_lvp|libnvidia" /proc/<karui pid>/maps | awk '{print $6}' | sort -u` for both, from a separate isolated hand run (Global Constraints) under the same env, and save it to the run dirs.
  - If the gain (20a − 20b) is under 3 MB and under 10 ms, skip `gpu_pin.rs`, hunk 2, the `main.rs` wiring, the `exit_no_gpu` retry and the `child.rs` scrub, and record "pinning not worth it" in the log. Otherwise continue.
- [ ] **Step 2: Write the failing tests** (`tests/gpu_pin.rs`):
  - `driver_glob_maps_known_vendors`: `(0x10de, "DiscreteGpu")` → `*nvidia*`; `(0x1002, "IntegratedGpu")` → `*radeon*`; `(0x10005, "Cpu")` → `None`
  - `pin_respects_user_vulkan_env`: with `VK_DRIVER_FILES` set → `None`
  - `pin_respects_user_gpu_choice`: with `GPUI_DEVICE_ID`, then `DRI_PRIME`, then `__NV_PRIME_RENDER_OFFLOAD` set → `None` each time
  - `stale_pin_retries_unpinned`: with `KARUI_GPU_UNPINNED=1` → `None`
  - `children_lose_the_pin`: `child_env_scrub` with `KARUI_GPU_PINNED=1` contains `VK_LOADER_DRIVERS_SELECT`; without it, it doesn't (the user's own value passes through)
  - `garbage_hint_does_not_pin`: hint `"not a hint"` → `None`
  - `pins_from_a_good_hint`: `"0x10de 0x2782 DiscreteGpu NVIDIA"` → `Some(("VK_LOADER_DRIVERS_SELECT", "*nvidia*"))`
- [ ] **Step 3: Run them and see them fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test gpu_pin`
  Expected: FAIL.
- [ ] **Step 4: Implement** hunk 2, `gpu_pin.rs`, `karui_js::child_env_scrub` and its use in `ops/child.rs`, the `main.rs` wiring and the `exit_no_gpu` retry. Write the notes file: why (Mesa GL, libLLVM and extra ICDs cost about 18–28 MB), each hunk with file and line, and when to drop the vendor copy (upstream exposes backend and adapter choice).
- [ ] **Step 5: Run the tests and see them pass.**
  - All hand runs below use one isolated cache: `export XDG_CACHE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)` first. Never the owner's `~/.cache`.
  - Run Step 3's command, then `cargo test -j 4 --release -p karui-host --test smoke`, and `target/release/karui --smoke` twice. The second run is pinned; check with `cat "$XDG_CACHE_HOME/karui/gpu-adapter"`.
  - The no-GPU path: `VK_DRIVER_FILES=/nonexistent.json target/release/karui --smoke; echo $?` → prints the GPU message and `3`.
  - A stale pin: write a hint naming vendor `0x8086` (no Intel GPU here; the Intel ICD is installed, so the loader loads it and finds no device), then run `target/release/karui --smoke`. It must succeed after one silent retry (same pid: `exec`), and the hint is rewritten.
  - The single-instance case: with the same stale hint, run the HML stage (isolated and seeded as Global Constraints say). The window must open after the retry; a spawn-and-wait retry would exit here without a window.
  - Run the full `karui-js` suite too (`child.rs` changed), flags as in Task 18.
  - Expected: all as described.
- [ ] **Step 6: Measure.** Run the lever bench with `20-vulkan-pinned`. The warm runs use the hint (the warm-up run writes it into the warm xdg-cache); cold runs never have one. Log the row with estimate −25 MB (⅓ = 8 MB), plus the 20a/20b numbers. Apply the lever rules.
- [ ] **Step 7: Commit.** Message: `perf(gpu): vendor gpui_renderer_wgpu; Vulkan only; load only the chosen Vulkan driver`.

### Task 21: SpiderMonkey GC tuning on both runtimes (lever 5)

**Files:**
- Create: `crates/karui-js/src/gc.rs`, `crates/karui-host/src/idle.rs`
- Modify:
  - `crates/karui-js/src/lib.rs` (re-exports), `crates/karui-js/src/engine/mod.rs` (`Engine::new`, after `JsRuntime::new` at :195; a native in `make_ops_object`'s list at :549)
  - `crates/karui-electron/src/protocol.rs` (`UiEvent::GcHint {}`), `crates/karui-electron/js/electron/pump.js`
  - `crates/karui-renderer/src/lib.rs` (`RendererInput::GcHint`, `next` at :256), `crates/karui-renderer/js/renderer_setup.js` (the `rendererNext` loop at :77–95: add a `gcHint` branch **before** the final `else`, which today treats every other kind as a protocol answer)
  - `crates/karui-host/src/main.rs`, `crates/karui-host/src/launch.rs` (`Ui::drain`: arm the idle timer on `effects.dirty`), `crates/karui-host/src/lib.rs` (`pub mod idle;`, needed by `tests/idle.rs`), `crates/karui-host/src/commands.rs` (`HostCore::gc_hint(wc)`: the renderer inputs live in HostCore's `Page`, not in `Ui`)
- Test: `crates/karui-js/tests/gc_tuning.rs` (new), `crates/karui-host/tests/idle.rs` (new)

**Interfaces:**
- Consumes: `mozjs::jsapi::{JS_SetGCParameter, JS_GetGCParameter, JSGCParamKey, NonIncrementalGC, GCOptions, GCReason}` (mozjs 0.26.14; the keys exist in mozjs_sys 153 `js/public/GCAPI.h`). Note that `JSGC_MAX_EMPTY_CHUNK_COUNT` doesn't exist in 153; use `JSGC_MIN_EMPTY_CHUNK_COUNT`.
- Produces:
  - `pub struct GcTuning { pub max_nursery_bytes: Option<u32>, pub min_empty_chunk_count: Option<u32> }`, with `Default` (all `None`, meaning SpiderMonkey's defaults) and `GcTuning::low_memory(nursery_mib: u32)` (sets `max_nursery_bytes` and `min_empty_chunk_count = 0`).
  - `pub fn set_default_gc_tuning(t: GcTuning)`: a process-wide `OnceLock`. `Engine::new` applies it with `JS_SetGCParameter` right after the runtime is created. When `JSGC_MIN_NURSERY_BYTES` exceeds the new max, set min first. Doing it process-wide keeps every `RuntimeOptions` constructor unchanged; karui-node and the test suites never call it.
  - `Runtime::gc_parameter(&mut self, key: GcKey) -> u32` with `pub enum GcKey { MaxNurseryBytes, MinEmptyChunkCount, Bytes }`, for tests and diagnostics.
  - The native `gcShrink()` on `internal.ops`: `NonIncrementalGC(cx, GCOptions::Shrink, GCReason::API)`.
  - The main runtime: `pump.js` handles event type `gcHint` by calling `internal.ops.gcShrink()`. The renderer: `RendererInput::GcHint` → `next` yields `{ kind: 'gcHint' }` → `renderer_setup.js` calls `ops.gcShrink()`.
  - `idle.rs`:
    - `pub struct QuietTimer`, a pure state machine: `fn batch(&mut self, wc: u32, now: Instant)`, `fn due(&mut self, now: Instant) -> Vec<u32>`, `pub const QUIET: Duration = Duration::from_millis(1000)`.
    - A page is due once, `QUIET` after its last batch. Further batches re-arm it, and it fires again only after another full quiet period that followed at least one batch.
    - `Ui` holds one, calls `batch` for each dirty wc in `drain`, and runs a GPUI timer (`cx.background_executor().timer`) that calls `due` and, for each due wc, sends `UiEvent::GcHint {}` to main and calls `HostCore::gc_hint(wc)`, which sends `RendererInput::GcHint` to that page's renderer if it has one (a no-op otherwise). Sends only; nothing waits.
  - `main.rs` calls `karui_js::set_default_gc_tuning(GcTuning::low_memory(N))` before `Host::start`. N is chosen in Step 5.

- [ ] **Step 1: Write the failing tests.**
  - `karui-js/tests/gc_tuning.rs` (its own process): `tuning_applies_to_new_runtimes`:
    - `set_default_gc_tuning(GcTuning::low_memory(2))`, then create a `Runtime`
    - `gc_parameter(MaxNurseryBytes) == 2 * 1024 * 1024` and `gc_parameter(MinEmptyChunkCount) == 0`
    - run a script that allocates 50k objects and then calls `structuredClone` on one, to prove the runtime still works
  - `karui-host/tests/idle.rs`:
    - `gc_hint_once_per_quiet_period`: batches for wc 2 at t = 0, 300 and 600 ms → `due(1500 ms)` is empty, `due(1600 ms)` is `[2]`, `due(5000 ms)` is empty; another batch at 6000 → `due(7000)` is `[2]`
    - `pages_are_independent`: wc 2 and wc 3 fire separately
- [ ] **Step 2: Run them and see them fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-js --test gc_tuning && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test idle`
  Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run the tests and see them pass.**
  - Run Step 2's command, then the full `karui-js`, `karui-electron` and `karui-renderer` suites and `karui-host --test headless_hml` (flags as in Task 18).
  - Expected: PASS, including the `karui-js` GC tests in `event_loop.rs` (`many_pending_promises_survive_gc`, finalization).
- [ ] **Step 5: Measure two variants**, and no others:
  - N = 1 MiB as `21a-gc-nursery-1m`, and N = 4 MiB as `21b-gc-nursery-4m`.
  - Keep the variant with the lower warm PSS unless its warm launch is more than 15 ms worse than the other's.
  - Log the row for the kept variant with estimate −10 MB (⅓ = 3.3 MB), naming both results. Apply the lever rules.
- [ ] **Step 6: Commit.** Message: `perf(js): smaller SpiderMonkey nursery, no cached empty chunks, shrinking GC when a page goes quiet`.

### Task 22: Allocator tuning (lever 6)

The approach is glibc tuning: cap the malloc arenas at process start, then trim once when a page goes quiet. Reasons:
- Most of the ≥ 4 MB anon memory (43.9 MB) is per-thread glibc arenas.
- SpiderMonkey and the GPU drivers allocate through the system malloc, so a Rust `#[global_allocator]` such as mimalloc would miss most of it.
- The analysis measured 6–10 MB for this family.

**Files:**
- Modify: `crates/karui-host/src/main.rs`, `crates/karui-host/src/idle.rs`, `crates/karui-host/src/launch.rs`
- Test: `crates/karui-host/tests/idle.rs`

**Interfaces:**
- Consumes: `QuietTimer` and the quiet-period hook (Task 21); `libc::mallopt`, `libc::M_ARENA_MAX`, `libc::malloc_trim` (`cfg(all(target_os = "linux", target_env = "gnu"))`; no-ops elsewhere)
- **If Task 21 was reverted** (its log row says "Kept: no"), `idle.rs` and the timer don't exist. Then this task creates them first, without the GC parts:
  - `crates/karui-host/src/idle.rs` with `pub struct QuietTimer`, a pure state machine: `fn batch(&mut self, wc: u32, now: Instant)`, `fn due(&mut self, now: Instant) -> Vec<u32>`, `pub const QUIET: Duration = Duration::from_millis(1000)`. A page is due once, `QUIET` after its last batch; further batches re-arm it, and it fires again only after another full quiet period that followed at least one batch.
  - `pub mod idle;` in `lib.rs`. `Ui` holds a `QuietTimer`, calls `batch` for each dirty wc in `drain`, and runs a GPUI timer (`cx.background_executor().timer`) that calls `due`. Here the firing only calls `trim_soon`.
  - Task 21's tests `gc_hint_once_per_quiet_period` (batches for wc 2 at t = 0, 300 and 600 ms → `due(1500 ms)` empty, `due(1600 ms)` is `[2]`, `due(5000 ms)` empty; another batch at 6000 → `due(7000)` is `[2]`) and `pages_are_independent`, in `tests/idle.rs`, renamed `quiet_fires_once_per_period`. Add `crates/karui-host/src/lib.rs` and `src/idle.rs` (Create) to this task's files.
- Produces (all in `crates/karui-host/src/idle.rs`, so `tests/idle.rs` reaches them as `karui_host::idle::…`):
  - `pub fn cap_malloc_arenas(n: i32)`, called first thing in `main` before any thread starts.
  - `pub fn trim_soon(after: Duration) -> std::thread::JoinHandle<()>` spawns a short-lived thread named `karui-trim` that sleeps `after`, then calls `malloc_trim(0)`. The quiet-period hook calls `trim_soon(TRIM_DELAY)` after sending the GC hints, once per firing (one trim per timer tick, however many pages were due), so the trim runs after the shrinking GCs.
  - `pub const TRIM_DELAY: Duration = Duration::from_millis(500)`, `pub const ARENA_MAX: i32` (chosen in Step 1).

- [ ] **Step 1: Measure first, with env only.** Run the lever bench twice with no code change, with `MALLOC_ARENA_MAX=2` and then `MALLOC_ARENA_MAX=4` exported in the bench's shell, as `22a-arena-2` and `22b-arena-4`. Pick `ARENA_MAX` from these: the lower warm PSS unless its warm launch is more than 15 ms worse.
- [ ] **Step 2: Write the failing test** `trim_runs_off_the_ui_thread`: `trim_soon(Duration::ZERO)` returns a handle whose thread name is `karui-trim` (assert through `handle.thread().name()`), and joining it succeeds.
- [ ] **Step 3: Run it and see it fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test idle`
  Expected: FAIL.
- [ ] **Step 4: Implement**, then run the test and see it pass (same command). Run the full `karui-host` suite as in Task 19. Expected: PASS.
- [ ] **Step 5: Measure.** Run the lever bench with `22-allocator` and no env override. Log the row with estimate −6 MB (⅓ = 2 MB), with the 22a/22b numbers. Apply the lever rules.
- [ ] **Step 6: Commit.** Message: `perf(host): cap glibc malloc arenas; trim once a page goes quiet`.

### Task 23: Persisted wgpu pipeline cache (lever 4, cold driver cache only)

**Why this is last and measured differently:** the bench's cold condition gives every run a fresh `XDG_CACHE_HOME`. A pipeline cache kept there is gone too, so the cold rows can't show this lever. In the warm condition, the NVIDIA and Mesa disk shader caches already hold the compiled pipelines. This lever only matters when the driver's own cache is cold but KarUI's survives. Measure exactly that condition: export `__GL_SHADER_DISK_CACHE=0` and `MESA_SHADER_CACHE_DISABLE=true` in the bench's shell (the bench passes env through) and compare warm runs with and without the patch. The normal warm and cold rows are logged too and are expected to be unchanged.

**Files:**
- Modify:
  - `vendor/gpui_renderer_wgpu/src/wgpu_context.rs` (request `Features::PIPELINE_CACHE` when the adapter has it; hold the `PipelineCache`)
  - `vendor/gpui_renderer_wgpu/src/wgpu_renderer.rs` (pipeline creation at about :807–840, where `cache: None` is today; save after the first presented frame)
  - `vendor/gpui_renderer_wgpu/src/gpui_renderer_wgpu.rs` (`pub mod pipeline_cache;`) and new `vendor/gpui_renderer_wgpu/src/pipeline_cache.rs`
  - `docs/notes/vendor-gpui-renderer-wgpu.md`, `crates/karui-host/src/main.rs`
- Test: `crates/karui-host/tests/pipeline_cache.rs` (new, `#![cfg(target_os = "linux")]`). karui-host already has `gpui_renderer_wgpu = "=0.3.0"` as a Linux dev-dependency, which the `[patch.crates-io]` entry points at the vendored copy. The tests can't live in the vendored crate: it isn't a workspace member, and cargo refuses to test a non-member package that has dev-dependencies (criterion, naga, image), so `cargo test -p gpui_renderer_wgpu` would fail before any test runs.

**Interfaces:**
- Consumes: wgpu 31 `Device::create_pipeline_cache` (unsafe), `PipelineCacheDescriptor { label, data, fallback: true }`, `PipelineCache::get_data`, `wgpu::util::pipeline_cache_key(&AdapterInfo) -> Option<String>` (`Some` only for Vulkan: `wgpu_pipeline_cache_vulkan_<vendor>_<device>`); the vendored crate from Task 20
- **If Task 20 was reverted** (its log row says "Kept: no"), the vendored crate doesn't exist. Then vendor it first, as Task 20 describes but with none of its hunks: copy `$(ls -d ~/.cargo/registry/src/*/gpui_renderer_wgpu-0.3.0)` to `vendor/gpui_renderer_wgpu/` (keep `LICENSE-APACHE` and `benches/`, which its `Cargo.toml` references), add `gpui_renderer_wgpu = { path = "vendor/gpui_renderer_wgpu" }` under `[patch.crates-io]` in the root `Cargo.toml`, update `Cargo.lock`, and create `docs/notes/vendor-gpui-renderer-wgpu.md` (why, each hunk with file and line, when to drop the copy). Add these to this task's files. Hunk 3 is then the only hunk.
- Produces:
  - Vendored hunk 3. When env `GPUI_PIPELINE_CACHE_DIR` is set and the adapter supports `PIPELINE_CACHE`:
    - load `<dir>/<pipeline_cache_key>` if present, create the cache with `fallback: true`, and pass `cache: Some(&cache)` to every render pipeline
    - after the first presented frame, write `get_data()` on a background thread (write-then-rename) when its length differs from what was loaded
    - unset env or no feature → upstream behaviour
  - `pub mod pipeline_cache` in the vendored crate (re-exported from its lib root) with `pub fn load_cache_bytes(dir: &Path, key: &str) -> Option<Vec<u8>>` and `pub fn store_cache_bytes(dir: &Path, key: &str, data: &[u8]) -> std::io::Result<()>`. These are the testable parts; list the added public module in the notes file.
  - `main.rs` (Linux, GUI modes, before any thread starts, with the same `// SAFETY:` note) sets `GPUI_PIPELINE_CACHE_DIR=<xdg cache>/karui/wgpu`, next to the Task 20 hint if that exists; on its own otherwise. The cache root is `$XDG_CACHE_HOME`, or `~/.cache` when unset. (Task 20's `child_env_scrub` already keeps it from children, if Task 20 was kept.)

- [ ] **Step 0: Measure "before" first, with no code change.** With the current build (the previous task's HEAD), run the lever bench with `--condition warm` and `__GL_SHADER_DISK_CACHE=0` and `MESA_SHADER_CACHE_DISABLE=true` exported, as `23a-no-driver-cache-before`. Doing it now avoids building an older commit later (a second SpiderMonkey build in a worktree).
- [ ] **Step 1: Write the failing tests** in `crates/karui-host/tests/pipeline_cache.rs`, calling `gpui_renderer_wgpu::pipeline_cache::*`:
  - `pipeline_cache_round_trips_bytes`
  - `missing_pipeline_cache_is_none`
  - `corrupt_pipeline_cache_is_ignored`: a file of random bytes loads as `Some(bytes)` (validation is wgpu's job, through `fallback: true`). The device-level half is the Step 4 hand check.
  - `store_is_atomic`: no `.tmp` file is left behind
- [ ] **Step 2: Run them and see them fail.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test pipeline_cache`
  Expected: FAIL (no `pipeline_cache` module).
- [ ] **Step 3: Implement** hunk 3 and the `main.rs` line, and add hunk 3 to the notes file.
- [ ] **Step 4: Run the tests and see them pass** (same command). Then, with `export XDG_CACHE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)` (never the owner's `~/.cache`), run `target/release/karui --smoke` twice. The second run reads `$XDG_CACHE_HOME/karui/wgpu/<key>`. Then overwrite that file with random bytes (`head -c 4096 /dev/urandom > <file>`) and run `--smoke` again. Expected: all three succeed, and the corrupt file is replaced after the third run.
- [ ] **Step 5: Measure.**
  - Run the lever bench with `23-pipeline-cache`.
  - Then run the lever bench with `--condition warm` and the two driver-cache env vars exported, as `23b-no-driver-cache-after`, and compare it with Step 0's `23a-no-driver-cache-before`.
  - Log the row with estimate −100 ms in the no-driver-cache warm condition (⅓ = 33 ms). Apply the lever rules, with this condition as the measure that has to improve; the normal warm and cold rows must not regress.
- [ ] **Step 6: Commit.** Message: `perf(gpu): persist the wgpu pipeline cache in KarUI's cache dir`.

### Task 24: Re-run the Linux spike gate and write the results

**Files:**
- Create: `docs/results/2026-12-m1-linux-opt.md`
- Modify: `docs/notes/m1-optimisation-log.md`
- Local, gitignored: `results/2026-12-m1-linux-opt/report.md`, `runs.jsonl`, `ipc.txt`, `baselines.txt`, `levers.md`, `conditions.txt`

**Interfaces:**
- Consumes: the bench from Task 17; the log rows from Tasks 17–23
- Produces: the Linux verdict. Task 15 (Windows) uses `--condition both` and gates on warm. On Windows, Electron's userData is `--user-data-dir` (the bench passes `<appData>/hml`, the same path as on Linux), so `WarmStore` restores into that dir, and `LOCALAPPDATA` is the isolated/warm cache dir (Task 17 `run_env`); KarUI has no wgpu there, so Tasks 20 and 23 don't apply. Task 16 reads `results/2026-12-m1-linux-opt/` instead of `results/2026-12-m1-linux/`. (Tasks 15 and 16 live in the spike plan; the controller carries these changes into their text.)

- [ ] **Step 1: Run the full gate.**
  - Build as in the lever bench, write `conditions.txt`, then run the Task 17 Step 5 command with `--out results/2026-12-m1-linux-opt`.
  - Then run the IPC tool on both engines (isolated as in Task 17 Step 5), and the cold and warm measure-only runs (empty renderer and no renderer) into `ipc.txt` and `baselines.txt`.
  - Expected: 6 completed runs per engine per condition. Otherwise rerun; INCOMPLETE is not a verdict.
- [ ] **Step 2: Write `levers.md`.** A before/after table, one row per lever (Tasks 18–23). Columns:
  - warm and cold launch and PSS before, after and Δ
  - the estimate, and ≥ ⅓ estimate yes/no
  - kept or reverted
  - for Tasks 20, 21, 22 and 23, the variant numbers
  Then a total row: baseline vs now. Then the bars from Task 17 and the distance to each.
- [ ] **Step 3: Write `docs/results/2026-12-m1-linux-opt.md`**: the pasted `report.md` (warm gating section, cold section, per-run table, header with OS, CPU, RAM, GPU driver version, HML commit `634a969`, Electron 44.8.0, the kept XDG cache list), then `levers.md`, IPC, the baselines, and the verdict with the raw launch ratio.
  - If the warm verdict is **GO**, say that Task 15 (Windows) is next.
  - If it is **NO-GO**, list the failing rows and how far each is from its bar. Say whether Task 25 applies (it applies only when memory fails), and stop for the owner.
- [ ] **Step 4: Check privacy.** Run `grep -rnE "/home/|/Users/|C:\\\\Users" docs/results docs/notes` and a grep for the owner's real name. Expected: no output.
- [ ] **Step 5: Commit.** Stage `docs/results/2026-12-m1-linux-opt.md` and `docs/notes/m1-optimisation-log.md` only. Message: `docs: M1 Linux gate after the optimisation pass`.

### Task 25 (optional, time-boxed): UI-thread heap profile (lever 7)

**Run only if** Task 24's warm verdict fails on **memory**. Time box: one profiling session plus at most one fix, about 2 hours of work. Stop at the box whatever the outcome.

**Files:**
- Create: `docs/notes/m1-ui-heap-profile.md`
- Modify: only what the single fix needs (likely `crates/karui-host/src/view.rs` / `style_map.rs`; the Task 11 deferred minor: cache an `Rc<StyleRefinement>` per class string instead of a per-render `Decl` deep clone and `StyleRefinement` rebuild)
- Test: whatever existing view/style tests cover the touched code, plus one new test for the fix

**Interfaces:**
- Consumes: the app at the grid screen (`target/release/karui --app-dir target/stage/karui` in an isolated `XDG_CONFIG_HOME`/`XDG_CACHE_HOME`, with the profile prepared by `node bench/prepare-profile.mjs`)
- Produces: a ranked list of UI-thread heap owners. Optionally one fix with its measured delta.

- [ ] **Step 1: Profile.**
  - Use `heaptrack target/release/karui --app-dir <stage>` if `heaptrack` is installed (`brew install heaptrack` if not; never `rpm-ostree` for this). Otherwise use `valgrind --tool=massif --pages-as-heap=no`. Either one runs under `nice -n 19 taskset -c 0-3 timeout 600`, in the isolated, seeded env from Interfaces.
  - Stop the app 3 s after the grid shows.
  - Write the top 10 allocation sites by retained bytes at that point, and the per-category totals, into `docs/notes/m1-ui-heap-profile.md`. Don't commit raw profiles: they contain home paths.
- [ ] **Step 2: Pick at most one fix**: the biggest owner that a change in KarUI's own code can shrink, not GPUI internals. Write its failing test, implement it, and run the `karui-host` suite as in Task 19.
- [ ] **Step 3: Measure** with the lever bench as `25-ui-heap`, log the row, and apply the lever rules.
- [ ] **Step 4: If the fix was kept**, re-run Task 24 Steps 1–5 in full, so the results doc reflects the final code, then commit with Task 24's message. Otherwise commit only the notes and the log row. Message: `docs: UI-thread heap profile of the grid screen` (and `perf(host): <fix>` for a kept fix, as a separate commit before the results).

---

## Self-review notes

- **Coverage of the brief:**
  - bench fixes from the Task 14 review: measure-only isolation, warm and cold, gate on warm, `completed == runs && runs >= 6`, the first-screen race → Task 17
  - baseline before any lever → Task 17 Step 5
  - one task per lever in the asked order (codec, prestart, Vulkan/adapter, GC, allocator, pipeline cache) → Tasks 18–23, each with its own delta and the ⅓ rule
  - lever 7 only if memory still fails → Task 25
  - the full Linux gate and `results/2026-12-m1-linux-opt/` with a per-lever table → Task 24
  - the hand-off to the original Tasks 15 and 16 → Task 24 Interfaces
- **Codec semantics:**
  - Electron 44.8.0's recorded `.out` files (`electron_suite` `ipc` and `preload`) and the v1 corpus (`codec_suite`) must still pass unchanged (Task 18 Step 4).
  - The native path is held to the v1 codec on the whole corpus.
- **Names used across tasks:**
  - `Condition`, `WarmStore`, `run_env`, `render_report`, `ConditionSummary` (T17)
  - `first_screen` / `FirstScreen` (T17)
  - `cloneSerialize`/`cloneDeserialize`, `createWire` (T18)
  - `prepare_page`, `PreparedPage` (with `early` and its `Drop`), `Prestarted`, `PrestartParts`, `enable_prestart`, `renderers_spawned`, `Prestarter`, `retire`, `retired_renderers`, `pub type Deliver` (T19)
  - `driver_glob`, `pin_env`, `hint_path`, `CHILD_ENV_SCRUB`/`child_env_scrub`, `GPUI_ADAPTER_HINT_FILE`, `KARUI_GPU_PINNED`/`KARUI_GPU_UNPINNED` (T20)
  - `GcTuning`, `set_default_gc_tuning`, `GcKey`, `gcShrink`, `UiEvent::GcHint`, `RendererInput::GcHint`, `HostCore::gc_hint`, `QuietTimer`, `QUIET` (T21)
  - `cap_malloc_arenas`, `trim_soon`, `TRIM_DELAY`, `ARENA_MAX` (T22)
  - `GPUI_PIPELINE_CACHE_DIR`, `pipeline_cache::{load_cache_bytes, store_cache_bytes}` (T23)
  - each is defined once, in the task that introduces it. Two fallbacks: if Task 21 was reverted, Task 22 defines `QuietTimer`/`QUIET`; if Task 20 was reverted, Task 23 vendors the crate.
- **Platform scope:** Tasks 20 and 23 are Linux-only by construction (gpui uses wgpu only on Linux). Tasks 21 and 22 apply on Windows too; Task 22's calls are no-ops there.
