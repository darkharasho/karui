# KarUI M3: Speed First, plus the Electron-Layer Gaps — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** KarUI running HML scrolls, types and idles at least as well as Electron on Linux and on Titan (or closes half of each gap, with the cause written up), and the Electron-layer gaps, Tab focus navigation, automated replacements for every hand check, and the carried correctness must-dos land alongside.

**Architecture:** Measure first: a per-frame profile (KarUI's tree walk, style resolution and element build; GPUI's layout, paint and present) and a fair typing bench, then re-recorded baselines. Phase A trims the per-frame rebuild, each trim landing with before/after numbers. A checkpoint reads the numbers and fixes where Phase B's cached pieces go (GPUI `Entity::cached` views keyed by page subtrees, invalidated from the nodes each batch touched and from cascading style inputs). Animation and typing then use the pieces. Four tracks run beside the speed work: Electron-layer gaps, focus navigation, automated checks, and correctness must-dos.

**Tech Stack:** Rust (vendored GPUI 0.3.0 at `vendor/gpui`, renderers `vendor/gpui_renderer_wgpu` and `vendor/gpui_renderer_d3d11`, SpiderMonkey via `karui-js`), TypeScript (`@karui/react-dom`, `@karui/vite-plugin`), notify-rust 4.19.0 and tauri-winrt-notification 0.8.1 (both already in `Cargo.lock`), Node 24 (global `WebSocket` for CDP), vitest, cargo test on GPUI's test platform and `HeadlessAppContext`, cage for headless Electron.

**Spec:** `docs/superpowers/specs/2026-12-26-karui-m3-speed-design.md`. Inputs: `docs/results/m2.md` ("Carried to M3", the bench tables, "Why Windows scroll is slow", "Hand checks"), `docs/results/m2-handcheck.md`.

## Rulings on what the spec leaves open

- **R1 Stopping-rule gap.** A row's gap is measured at the A0 baseline (Task 4: both engines on this plan's starting commit, which is M2's code, with the fair typing bench), against the §2 bar computed from A0's Electron numbers. A row "closed at least half of its gap" when `karui_final ≤ karui_a0 − ½ (karui_a0 − bar_a0)`. Pass or fail against the full bar uses the final run's Electron numbers. Memory and launch are hard rows: the half-gap rule does not apply to them.
- **R2 Typing endpoint.** The gating typing row keeps M2's endpoint for both engines: from the keystroke to the start of the frame after the first frame that draws the page's answer (React's committed value). This is what `bench_drive_typing_waits_for_the_page_not_the_fields_echo` pins today. The text field already echoes typed text locally (`in_flight.rs`), and that echo doesn't count. Task 16, which would make the echo count, runs only if the owner approves (see "For the owner").
- **R3 Fair Electron keystroke.** Electron's probe asks its main process, through the existing console-token hook, to send `Input.dispatchKeyEvent` (keyDown, then keyUp) over `webContents.debugger`. That is CDP in-process, with no debug port. The sample starts at the page's capture-phase `keydown` `event.timeStamp`.
- **R4 Profile always on.** The frame timing is a small vendored-GPUI patch (a few `Instant::now()` calls per frame) plus counters in the view. It is not behind a feature, so the profile and the gate numbers come from the same release build.
- **R5 Idle CPU.** Measured as in M2: HML stage plus one `animate-pulse` dot, built by `stage-hml.mjs --pulse-dot` into a separate stage dir. The dot is never committed to HML.
- **R6 Tab is a default action.** react-dom's default action for an unprevented Tab `keydown` queues `__focusNext` (±1). The host, which knows what is drawn, picks the next node. This keeps `preventDefault` semantics, for one round trip of latency.
- **R7 Linux deep links.** These write `$XDG_DATA_HOME/applications/karui-<app>-<scheme>.desktop` and `$XDG_CONFIG_HOME/mimeapps.list` directly (no `xdg-mime`), so tests isolate everything through the environment.
- **R8 Windows stale lock.** The lock file gains the holder's pid and process creation time. A dead pid, or a reused one, is stale at once, with no connect attempt.
- **R9 Trim-thread spawn failure** is already fixed (`idle::trim_soon` returns `Option` and logs once; `tests/idle.rs::trim_runs_off_the_ui_thread`). No task.
- **R10 Parity tolerance.** 4 px per edge by default. An element whose edge depends on text shaping may set up to 8 px in the screen spec, with a comment saying why.
- **R11 Content-sized pieces.** GPUI's cached views aren't measured from their contents. A piece is drawn uncached (measured) when it is dirty or has no size yet, and cached at its last measured size otherwise.

## For the owner

- **Typing endpoint (R2).** Should the gating typing row end at "the field shows the typed text" for both engines (Task 16)? Today it ends at "the page's answer is drawn".
- **Titan needs the commit.** Titan runs need `m3-speed` on origin. The controller asks before the first push of the milestone branch.

## Conventions

- **Where.** Execution happens in the worktree `~/Documents/GitHub/karui-m3` on branch `m3-speed`. The ledger is `.superpowers/sdd/2026-12-26-karui-m3-speed/`. After merge, the worktree is removed and its `target/` deleted.
- **Cargo.** Every cargo command runs as `source ~/.cache/rustron-libs/env.sh && nice -n 19 taskset -c 0-3 cargo … -j 4`. Steps write `cargo …` for short; the prefix and `-j 4` are always meant.
- **vitest:** `npx vitest run --maxWorkers=2 <path>`.
- **Stage:** `node scripts/stage-hml.mjs --hml ~/Documents/GitHub/hml-karui --ref c6b247d2d42aa6d6e5d1151470129f8c576dc6ef`.
- **Linux bench** (`BENCH_LINUX <label>`). It runs headless: cage, a private D-Bus, never the desktop.
  `nice -n 19 taskset -c 0-3 target/release/karui-bench --karui target/release/karui --karui-app target/stage/karui --electron ~/Documents/GitHub/hml-karui/node_modules/electron/dist/electron --electron-app target/stage/electron --profile bench/fixtures/hml-profile --runs 6 --gate speed --condition warm --baseline bench/baselines/m3-a0-linux.json --out results/m3-linux-<label>`
  Task 4 runs it without `--baseline`.
- **Titan bench** (`BENCH_TITAN <label>`). In a sai-rs peer chat with the agent in Titan's desktop session: check out the commit to measure, then `pwsh -File scripts\titan-bench.ps1 -Gate speed -Baseline bench\baselines\m3-a0-titan.json -OutName m3-titan-<label>`. The agent returns `results\m3-titan-<label>\report.md` and `summary.json`.
- **Bench log.** Every bench result is appended to `docs/results/m3-bench-log.md` as one dated section per run. Each section has the commit, the warm rows, the frame-profile medians and the load average.
- **Commits** end with a blank line and `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **CI.** Every new `--test` target gets a Linux and a Windows step in `.github/workflows/ci.yml`, next to its neighbours. Targets that need the stage go in the Linux job's stage section.

## Global Constraints

Copied from the spec:

- **Scroll:** scroll frame median ≤ Electron's on the same machine, and long frames (> 25 ms) ≤ 2× Electron's count (or ≤ 5 of 360, whichever is larger).
- **Typing:** typing median ≤ Electron's and typing p95 ≤ Electron's p95 × 1.25, measured fairly: Electron's sample also starts at a real keystroke (CDP `Input.dispatchKeyEvent` or equivalent), like KarUI's, and Electron's baseline is re-recorded.
- **Idle:** with one `animate-pulse` dot on screen, ≤ 5% of one core on Linux (measured as in M2).
- **Memory and launch** stay within the M2 gate (memory ≤ 0.5× Electron, launch ≤ 1.05×).
- **Stopping rule:** M3 may close with a speed row still missing only if that row closed at least half of its gap to Electron (measured from the M2 numbers) and the remaining cause is written up in the results; otherwise M3 stays open. The other goals don't wait for the speed gate; they run alongside it.
- **Anti-goals:**
  - No stale screen. No cached part of the view may show old content after its nodes changed.
  - No caches that push memory past 0.5× Electron.
  - No special-casing the bench.
  - No changing HML to hide KarUI slowness. HML adaptations stay limited to the `karui` branch's existing kinds.
- **Deep-link tests** isolate `XDG_DATA_HOME` / `mimeapps.list` / the registry key, so they never take over the installed Electron HML's handler. HML's own Register button end to end is M4.
- **The milestone spec's rules still hold:**
  - One JS engine; no webview for app UI.
  - The UI thread never blocks on JS.
  - Every HML adaptation also runs on Electron, and HML's adaptation stays under 10% of renderer lines.
  - Strict CSS stays on.
- **The owner's real name never appears** in code, docs, commits, CI logs or artifacts. Use `darkharasho`.
- **Tests never open a window on the desktop.** They use GPUI's test platform, `HeadlessAppContext`, or cage with `WLR_BACKENDS=headless` inside `dbus-run-session` (`karui_bench::headless::Headless`). Kill only PIDs you started.
- **Electron DevTools ports** are random (`--remote-debugging-port=0`), never 9333.

## Review Focus

1. **An image that finishes decoding inside a cached piece.** The image pump notifies only the root view today, so a cover in an untouched piece would stay blank. The image node's piece must repaint. Test: Task 9 `image_ready_inside_cached_piece_repaints`.
2. **Layout reads of nodes in a reused piece.** A reused piece skips its children's prepaint, so their recorders don't run. `getBoundingClientRect` and `scrollTop` must still answer current bounds, not "not visible". Test: Task 9 `layout_read_of_node_in_reused_piece_is_current`.
3. **Hover and focus-visible inside a cached piece.** Pointer moves over a card, and Tab onto a control, in an untouched piece must still restyle. Tests: Task 10 `hover_inside_cached_piece_repaints`, Task 21 `focus_ring_inside_cached_piece_shows`.
4. **Raised boxes inside pieces.** Menus, popovers and the select popup inside a cached piece must still draw above the page and take the click (deferred draws replayed from cache). Test: Task 9 `raised_menu_inside_cached_piece_draws_above_and_takes_click`.
5. **Resizing with cached pieces.** Width variants (`max-[1000px]:`) and auto-fill column counts must re-resolve inside cached pieces when the window narrows. Test: Task 10 `width_variant_restyles_cached_piece_on_resize`.

## Order and parallelism

- **Speed track (strictly ordered, measurement-gated):**
  - Tasks 1–4 run in order: no trim starts before Task 4's baselines are committed.
  - Tasks 5–7 run one at a time, in any order, so their numbers don't mix.
  - Task 8 gates Phase B.
  - Then Tasks 9 → 10 → 11 → 12 (12 only if Task 8 or 11 says so).
  - Task 13 runs after Task 10. Task 15 runs after Tasks 11 and 14. Task 16 is conditional.
  - Task 29 is last.
- **Independent tracks.** These can run at any time, in any order relative to the speed track:
  - Electron-layer gaps: Tasks 17, 18, 19.
  - Focus navigation: Tasks 20 → 21.
  - Automated checks: Task 22, then Tasks 23, 24, 25, 26 in any order. Task 23's keyboard-only row needs Tasks 20–21.
  - Correctness: Tasks 14, 27, 28.
- **Shared files.** These need serialising in the one worktree:
  - `view.rs`: Tasks 5, 6, 9, 13, 20, 21.
  - `commands.rs`: Tasks 9 and 27. Land 27 before 9 when both are pending.
  - `interact.rs` / `in_flight.rs`: Tasks 14 and 15.

---

## Phase A0 — Measurement first

### Task 1: Per-frame profile

**Files:**
- Modify:
  - `vendor/gpui/src/window.rs`: time `draw()`'s request-layout, prepaint and paint phases and `present()`. Mark the change `KarUI`.
  - `docs/notes/vendor-gpui.md`: a "Frame timing" section.
  - `crates/karui-host/src/view.rs`: time the whole-tree passes, style resolution and the build; count nodes.
  - `crates/karui-host/src/text_flow.rs`: count `styled_decl` calls.
  - `crates/karui-host/src/bench_drive.rs` and `crates/karui-host/src/bench.rs`: the drive collects the profiles; `interactive_body` sends them.
  - `crates/karui-host/src/lib.rs`.
- Create: `crates/karui-host/src/frame_profile.rs`, `crates/karui-host/tests/frame_profile.rs`
- Test: `crates/karui-host/tests/frame_profile.rs`, `crates/karui-host/tests/bench.rs`

**Interfaces:**
- Produces (gpui):
  - `pub struct FrameTiming { pub request_layout: Duration, pub prepaint: Duration, pub paint: Duration, pub present: Duration }`
  - `impl Window { pub fn last_frame_timing(&self) -> FrameTiming }`: the last frame that was drawn and presented. `present` is the platform draw call: encode, submit and the swap-chain acquire or present wait.
- Produces (host): `#[derive(Clone, Copy, Debug, Default, serde::Serialize)] pub struct FrameProfile`. Durations are in ms as `f64`:
  - `walk` (whole-tree passes)
  - `style` (style resolution)
  - `build` (render minus walk and style)
  - `layout` (GPUI request-layout minus render, plus prepaint)
  - `paint`, `present`
  - Counts: `nodes_built: u32`, `styles_computed: u32`, `whole_tree_passes: u32`, `elements: u32`
- Produces:
  - `WindowView::last_frame_profile(&self) -> Option<FrameProfile>`
  - `WindowView::take_frame_profiles(&mut self) -> Vec<FrameProfile>` (a ring of the last 600 frames)
- Produces: `DriveResult.profile: Vec<FrameProfile>` (frames during the drive). `interactive_body` adds `"frameProfile"`: an array of objects with camelCase keys.

- [ ] **Step 1: Write the failing tests** (`frame_profile.rs`, on `TestAppContext` with a 50-element batch built like `view.rs::core_with`):
  - `profile_counts_elements_and_nodes_built`: after the first frame, `elements == 50`, `nodes_built >= 50`, `styles_computed >= nodes_built`. This records today's triple styling; Task 5 tightens it.
  - `profile_durations_are_finite_and_non_negative`: every duration is `>= 0.0` and finite.
  - `idle_window_adds_no_profiles`: after `run_until_parked`, then 10 more `run_until_parked` with no change, `take_frame_profiles()` is empty.
  - `scroll_frame_records_whole_tree_passes`: a wheel event on a scroller records a frame with `whole_tree_passes >= 1`. This records today; Task 6 makes it 0.
  - In `bench.rs`: `interactive_body_carries_frame_profile`. The body JSON has `frameProfile[0].nodesBuilt`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test frame_profile --test bench` fails to compile (no `frame_profile`).
- [ ] **Step 3: Implement.**
  - `last_frame_timing` is in `vendor/gpui/src/window.rs`: plain `Instant` stamps around the existing phase boundaries in `draw()` and `present()`, always compiled.
  - `FrameProfile` assembly is in `WindowView::render`. GPUI's numbers for frame N are read at the start of frame N+1 and attached to frame N's entry.
  - `walk` covers `element_ids`, `disclosure.sync`, `ScrollWants`, `frame_mask` and `node_states`, and `whole_tree_passes` counts them.
- [ ] **Step 4: Run the tests and confirm they pass.** Also run `cargo test --release -p karui-host --test view --test events --test animate`: nothing regressed.
- [ ] **Step 5: Add `frame_profile` to both "startup and idle" CI steps, then commit.** `git commit -m "host: per-frame profile (walk, style, build, layout, paint, present; nodes built)"`

### Task 2: Fair typing bench for Electron

**Files:**
- Modify:
  - `bench/probe.js` (`type()`)
  - `crates/karui-bench/src/prepare.rs`: `focus_hook`, `install_focus_hook`, and a new key token.
  - `crates/karui-bench/src/gate.rs`: the `INTERACTIVE_NOTE` typing bullets.
- Test: `crates/karui-bench/tests/prepare.rs`, `crates/karui-bench/tests/gate.rs`

**Interfaces:**
- Produces: `pub const KEY_TOKEN: &str = "__karui_bench_key__:"`. The probe logs `KEY_TOKEN + <char>`. The hook attaches `win.webContents.debugger` once (`"1.3"`) and sends `Input.dispatchKeyEvent` `keyDown` (with `key`, `code`, `text`, `windowsVirtualKeyCode`), then `keyUp`.
- Produces (probe): each sample runs from the target's capture-phase `keydown` `event.timeStamp` to the second `requestAnimationFrame` after `inp.value === v`. The wait is bounded by `drive.frameTimeoutMs`, like KarUI's `frame_timeout_ms`. The synthetic `set.call(inp, v)` + `dispatchEvent(new Event('input'))` path is removed.

- [ ] **Step 1: Write the failing tests.**
  - `prepare.rs`:
    - `focus_hook_dispatches_cdp_key_events`. The hook source contains `debugger.attach`, `Input.dispatchKeyEvent`, `"keyDown"` and `"keyUp"`, and contains neither `remote-debugging-port` nor `9333`.
    - `probe_types_with_real_keys`. `probe.js` contains `KEY_TOKEN`'s text and `timeStamp`, and doesn't contain `new Event('input'`.
  - `gate.rs`: `interactive_note_says_both_engines_type_real_keys`. The note says both start at a real keystroke, and has no "favours Electron" typing bullet.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-bench --test prepare --test gate`
- [ ] **Step 3: Implement.** Use the same console-message route as `FOCUS_TOKEN`. Rewrite the `INTERACTIVE_NOTE` typing bullets to describe both paths.
- [ ] **Step 4: Run the tests and confirm they pass.** A real two-run check follows in Task 4.
- [ ] **Step 5: Commit.** `git commit -m "bench: Electron typing samples start at a real keystroke (CDP Input.dispatchKeyEvent)"`

### Task 3: The M3 speed gate, the idle-CPU mode and the profile table

**Files:**
- Modify:
  - `crates/karui-bench/src/gate.rs`
  - `crates/karui-bench/src/lib.rs`: `ProbeReport.frame_profile`
  - `crates/karui-bench/src/main.rs`: `--gate speed`, `--baseline`, `summary.json`, `--idle-cpu`
  - `scripts/stage-hml.mjs`: `--pulse-dot`, `--out`
  - `scripts/titan-bench.ps1`: `-Gate`, `-Baseline`
- Test: `crates/karui-bench/tests/gate.rs`, `crates/karui-bench/tests/warm.rs` (argument parsing tests live there or in `main.rs`'s test module)

**Interfaces:**
- Produces (types):
  - `GateKind::Speed`.
  - `Outcome::HalfGap` (printed `HALF-GAP`).
  - `Verdict::HalfGap`: every non-passing row is `HalfGap`, and memory and launch pass.
- Produces (functions):
  - `pub enum SpeedRow { FrameMedian, LongFrames, TypeMedian, TypeP95, IdleCpu }`
  - `pub fn speed_bar(row: SpeedRow, electron: &Summary) -> f64`:
    - FrameMedian and TypeMedian: Electron's value.
    - LongFrames: `max(2 × e.long_frames, 5)`.
    - TypeP95: `e.type_p95_ms × 1.25`.
    - IdleCpu: `5.0`.
  - `pub fn speed_outcome(karui_now: f64, bar_now: f64, karui_a0: Option<f64>, bar_a0: Option<f64>) -> Outcome`. This is R1. Without a baseline, a missed row is `Fail`.
  - `pub fn evaluate_speed(k: &Summary, e: &Summary, a0: Option<&(Summary, Summary)>, tol: f64) -> Vec<Row>`. Memory (≤ 0.5×) and launch (≤ 1.05×) rows use `memory_ok` and `launch_ok`, and are never `HalfGap`.
- Produces (bench output):
  - Each `--out` dir gets `summary.json`: `{"karui": Summary, "electron": Summary}`, warm condition, `serde`. `--baseline <summary.json>` reads one.
  - The report gets a "Frame profile (KarUI, medians per frame)" table, with scroll frames and typing frames in separate columns, from `ProbeReport.frame_profile`.
- Produces (idle mode): `karui-bench --idle-cpu --karui <bin> --karui-app <dir> --profile <dir> [--runs 3] [--settle-s 15] [--window-s 20] [--baseline-pct <f64>]`.
  - It runs headless (cage, private bus, virtual keyboard).
  - CPU is utime + stime of the karui process tree over the window, as % of one core.
  - It prints each run, the median, and `speed_outcome(median, 5.0, baseline, Some(5.0))`.
- Produces (scripts):
  - `node scripts/stage-hml.mjs … --pulse-dot --out target/stage-pulse` builds a temporary copy of HML with `<span className="size-1.5 shrink-0 animate-pulse rounded-full bg-ember" />` added to the grid header, as m2.md describes.
  - `titan-bench.ps1` gets `-Gate` (default `speed`) and `-Baseline`, both passed through.

- [ ] **Step 1: Write the failing tests** (`gate.rs`):
  - `speed_bar_long_frames_is_twice_electron_or_five`. Electron 1 → 5; Electron 4 → 8.
  - `speed_bar_typing_p95_is_electron_times_1_25`. Electron 34.1 → 42.625.
  - `half_gap_is_measured_from_the_a0_baseline`. KarUI A0 63.8, bar A0 17.8, so the half-gap line is 40.8. KarUI now 40.0 with bar 18.0 is `HalfGap`; KarUI now 41.0 is `Fail`; KarUI now 17.0 is `Pass`.
  - `memory_and_launch_never_half_gap`. Memory 0.6× with a baseline is `Fail`.
  - `speed_verdict_half_gap_only_when_every_missed_row_half_closed`.
  - `summary_json_round_trips`.
  - Argument parsing: `idle_cpu_args_parse_and_default_to_three_runs`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-bench`
- [ ] **Step 3: Implement.**
  - The idle mode reuses `measure-only`'s process-tree reader (`proc_tree.rs`) and `headless.rs`.
  - `--pulse-dot` patches the copy with a literal string replace of the grid header's JSX. The script fails loudly if the anchor string is missing.
- [ ] **Step 4: Run the tests and confirm they pass.** Then `node scripts/stage-hml.mjs … --pulse-dot --out target/stage-pulse` stages without error.
- [ ] **Step 5: Commit.** `git commit -m "bench: M3 speed gate with the stopping rule, summary.json and --baseline, idle-CPU mode, frame-profile table"`

### Task 4: Baselines on Linux and Titan (A0)

**Files:**
- Create:
  - `docs/results/m3-bench-log.md`
  - `bench/baselines/m3-a0-linux.json`, `bench/baselines/m3-a0-titan.json` (copies of each run's `summary.json`)
- Test: none (a measurement task). Its check is that both runs complete with typing samples on both engines.

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces: the A0 numbers that R1 measures from, and the profile that Task 8 reads.

- [ ] **Step 1: Build and stage.** `cargo build --release -p karui-host -p karui-bench`, then the stage, then the pulse stage.
- [ ] **Step 2: Run `BENCH_LINUX a0` without `--baseline`, and `karui-bench --idle-cpu` on `target/stage-pulse`.** Expected: 6 of 6 runs complete on both engines, no `interactiveFail`, and typing samples present for Electron. If Electron's typing samples are missing, fix Task 2 before going on.
- [ ] **Step 3: Run `BENCH_TITAN a0` without `-Baseline`.** Expected: as in Step 2.
- [ ] **Step 4: Write `m3-bench-log.md`'s first section.**
  - Both platforms' warm rows next to M2's.
  - The idle-CPU runs.
  - The frame-profile medians per phase for scroll frames and typing frames.
  - One paragraph per platform saying where the time is: CPU build (walk + style + build + layout + paint) or present.
- [ ] **Step 5: Copy the two `summary.json` files to `bench/baselines/`, then commit.** `git commit -m "bench: M3 A0 baselines on Linux and Titan (fair typing)"`

## Phase A — Trim the rebuild

Each task below:
- adds its test;
- runs `BENCH_LINUX <task-label>` and `BENCH_TITAN <task-label>` after the change;
- appends a before/after section to `m3-bench-log.md`, where "before" is the previous section;
- commits the numbers with the code.

The default order is cheapest first, as listed. Reorder by Task 4's profile if it points elsewhere, and say so in the log.

### Task 5: Style each element once per frame

**Files:**
- Modify:
  - `crates/karui-host/src/text_flow.rs` (`styled_decl`, `divider_for`)
  - `crates/karui-host/src/view.rs` (`flow`, `children`, `node`: the block-flow pre-scan calls `flow` per child)
- Test: `crates/karui-host/tests/frame_profile.rs`, `crates/karui-host/tests/view.rs`

**Interfaces:**
- Produces:
  - `Builder::styled_decl(&mut self, id: u64, props: &Props) -> Rc<Styled>`, memoised per frame in `Builder.styled: HashMap<u64, Rc<Styled>>`.
  - `Builder::divide_of(&mut self, parent: u64) -> Option<(f32, Option<Color>, Option<u64>)>`: the parent's divider and its first shown element child, memoised per frame.

- [ ] **Step 1: Write the failing tests.**
  - `each_element_styles_once_per_frame`: 50 elements, so `styles_computed == 50` on the first frame.
  - `divide_y_parent_resolved_once`: a `divide-y` parent with 20 children, so `styles_computed == 21`, and each child after the first still gets `border_top_width`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test frame_profile`
- [ ] **Step 3: Implement** the memo. `flow()` and `node()` share the `Rc<Styled>`. `animate_node` still runs once in `node()`.
- [ ] **Step 4: Run** `cargo test --release -p karui-host --test frame_profile --test view --test events --test controls --test animate` and confirm all pass. Then run both benches and log them.
- [ ] **Step 5: Commit.** `git commit -m "view: style each element once per frame; memoise divide-y parents"`

### Task 6: Whole-tree passes only when their inputs change; incremental layout publish

**Files:**
- Modify:
  - `crates/karui-tree/src/tree.rs`: `generation()`, and an incremental element count and event-mask union.
  - `crates/karui-host/src/view.rs`: a frame-inputs cache.
  - `crates/karui-host/src/disclosure.rs`, `crates/karui-host/src/window_events.rs` (`frame_mask`), `crates/karui-host/src/variants.rs` (`node_states`).
  - `crates/karui-host/src/layout_store.rs`.
- Create: `crates/karui-host/src/publish.rs`. `Publish` and its helpers move out of `view.rs`, as m2.md asks.
- Test: `crates/karui-host/tests/frame_profile.rs`, `crates/karui-host/tests/layout.rs`, `crates/karui-tree/tests/tree.rs`

**Interfaces:**
- Produces (tree):
  - `Tree::generation(&self) -> u64`, bumped by every `apply` that changed anything.
  - `Tree::mask_union(&self) -> EventMask`: the page listeners plus every element's events, kept as per-bit counts.
- Produces (host): `struct FrameInputs { tree_generation: u64, focused: Option<u64>, keyboard: bool, shown_checked_gen: u64, shown_open_gen: u64, viewport: (f32, f32) }`. While it is unchanged, the view reuses last frame's elements, `node_states`, `ScrollWants`, mask and shown-open map. A scroll-only frame therefore makes no whole-tree pass.
- Produces: `LayoutStore::publish_delta(&self, generation: u64, changed: impl Iterator<Item = (u64, NodeLayout)>, gone: impl Iterator<Item = u64>)`. The view keeps the last published map and sends only the differences. `publish` stays for the first frame.

- [ ] **Step 1: Write the failing tests.**
  - `scroll_frame_makes_no_whole_tree_pass`: `whole_tree_passes == 0` on a wheel-only frame. This replaces Task 1's `scroll_frame_records_whole_tree_passes`; delete that test.
  - `focus_change_recomputes_node_states`: a `group-focus-within` style still applies after focus moves, with no tree change.
  - `tree_generation_bumps_only_on_change`: tree test; an empty batch leaves it unchanged.
  - In `layout.rs`: `publish_delta_keeps_unchanged_nodes_readable` and `publish_delta_forgets_gone_nodes`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-tree -p karui-host --test frame_profile --test layout`
- [ ] **Step 3: Implement.** `shown_checked_gen` and `shown_open_gen` are counters that `Controls` and `Disclosures` bump when their shown state changes.
- [ ] **Step 4: Run** the host suites from Task 5 Step 4, plus `--test layout --test selection`, and confirm all pass. Then run both benches and log them.
- [ ] **Step 5: Commit.** `git commit -m "view: whole-tree passes only when their inputs change; layout store publishes deltas; Publish moves to publish.rs"`

### Task 7: Drag listeners only where needed; covers decoded at drawn size

**Files:**
- Modify: `crates/karui-host/src/drag.rs`, `crates/karui-host/src/view.rs` (`drag_relevant`), `crates/karui-host/src/images.rs` (decode target size)
- Test: `crates/karui-host/tests/events.rs`, `crates/karui-host/tests/images.rs`

**Interfaces:**
- Produces: element drag listeners only on nodes whose own props have a DRAG bit.
  - Page-level (`document`/`window`) drag listeners are served by one listener on the root container.
  - Its target is the topmost drawn element under the pointer, from `last_bounds` and stacking priority.
  - `pub(crate) fn topmost_at(&self, at: Point<Pixels>) -> Option<u64>` on `WindowView`.
- Produces: a cover is decoded to `ceil64(drawn size × scale factor)` on the worker, never larger than the source. A redraw at a larger size asks again. Upload size and decoded bytes shrink accordingly.

- [ ] **Step 1: Write the failing tests.**
  - `page_drag_listener_targets_topmost_node_without_per_node_listeners`: a page-level `l dragover`, a stacked pair, and a dragover sent to the top node. Also assert that the count of elements carrying drag listeners (a new test-support counter `WindowView::drag_listener_count()`) is 1.
  - `cover_decoded_at_drawn_size_not_source_size`: a 1024×1536 source drawn at 180×270 at scale 1 → the decoded picture is ≤ 192×320.
  - `cover_redecoded_when_drawn_larger`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test events --test images`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `--test events --test images --test svg` and `hml_interact` (`drop_zip_on_mod_list_starts_install` must still pass), and confirm all pass. Then run both benches and log them, including warm memory.
- [ ] **Step 5: Commit.** `git commit -m "view: drag listeners only on nodes that handle drags; covers decoded at drawn size"`

### Task 8: Decision checkpoint — where Phase B's pieces go

**Files:**
- Modify: `docs/results/m3-bench-log.md` (a "Checkpoint" section), and this plan (mark Tasks 11–12's chosen options)

**Interfaces:**
- Consumes: the logged numbers from Tasks 4–7.
- Produces: one decision per question below, each with the number that decides it:
  1. **Which speed rows still miss, per platform,** and by how much against R1's half-gap line.
  2. **Where the time is now.** Per platform, for scroll frames and for typing frames: CPU build or present. If present (Titan) is more than half of a long frame, add a renderer task (D3D11 present or frame pacing, spec §6) before Task 11, with its own profile test.
  3. **Piece boundaries for Task 11.** Options:
     - scroll containers' content;
     - each item of a list with ≥ 24 element children;
     - text fields;
     - animated subtrees (always: Task 13).
     Record which ones the profile justifies.
  4. **Task 12's option.** None (scroll already passes), (a) origin-invariant reuse of cached views under scroll (a vendored-GPUI patch), or (b) virtualising long lists (off-screen items as sized placeholders).
  5. **Typing.** Whether the trace in Task 15 must target the renderer round trip. This needs typing-frame build time compared against the typing median.

- [ ] **Step 1: Tabulate** the four logged runs per platform and compute each row's half-gap line (R1).
- [ ] **Step 2: Write the five decisions** in the log.
- [ ] **Step 3: Edit Tasks 11–12** in this plan to the chosen options. Delete the options not taken; don't leave alternatives in the steps.
- [ ] **Step 4: Have the controller review the decisions** against the spec's §5 approach C and §8 risks.
- [ ] **Step 5: Commit.** `git commit -m "docs: M3 checkpoint — where cached pieces go"`

## Phase B — Rebuild only what changed

### Task 9: Cached pieces with invalidation from touched nodes

**Files:**
- Modify:
  - `crates/karui-tree/src/tree.rs` (`Applied.touched`, `Applied.cascade`)
  - `crates/karui-host/src/commands.rs`: `WindowBackend::batch_applied` carries what was touched.
  - `crates/karui-host/src/launch.rs`
  - `crates/karui-host/src/view.rs`: `Inherited` becomes `PartialEq`; `node()` hands piece roots to `Pieces`.
  - `crates/karui-host/src/publish.rs`: reused pieces' nodes are published from the piece's stored bounds.
  - `crates/karui-host/src/images.rs`: a finished image notifies its node's piece.
  - `crates/karui-host/src/interact.rs`: `Interact` and `ImageState` become shared (`Rc<RefCell<…>>`) if GPUI refuses a nested update of the view from a piece's render.
- Create: `crates/karui-host/src/piece.rs`, `crates/karui-host/tests/pieces.rs`
- Test: `crates/karui-host/tests/pieces.rs`, `crates/karui-tree/tests/tree.rs`

**Interfaces:**
- Produces (tree):
  - `Applied.touched: Vec<u64>`: ids whose props, text or child list changed, including the parents of inserted and removed nodes.
  - `Applied.cascade: Cascade`, a bitflags set `{ VARS, ROOT_ATTRS, LISTENERS }`.
- Produces (host):
  - `WindowBackend::batch_applied(&mut self, wc: u32, touched: &[u64], cascade: Cascade)`, which replaces `batch_applied(wc)`.
  - `pub(crate) enum PiecePolicy { None, Roots(HashSet<u64>), Auto }`. The default is `None` until Task 11. Tests use `WindowView::with_piece_roots(ids: impl IntoIterator<Item = u64>) -> WindowView`.
  - `pub(crate) struct Piece { root: u64, input: PieceInput, nodes: HashSet<u64>, bounds: HashMap<u64, Bounds<Pixels>>, size: Option<Size<Pixels>> }` with `impl Render for Piece`.
  - `pub(crate) struct PieceInput { inherited: Inherited, vars_gen: u64, page_state_gen: u64 }`, `PartialEq`.
  - `pub(crate) struct Pieces { by_root: HashMap<u64, Entity<Piece>>, owner: HashMap<u64, u64> }`, with:
    - `fn element(&mut self, root: u64, input: PieceInput, window: &mut Window, cx: &mut Context<WindowView>) -> AnyElement`: uncached when dirty or unsized, else `Entity::cached` at `size` (R11).
    - `fn invalidate(&mut self, touched: &[u64], cascade: Cascade, cx: &mut App)`
    - `fn prune(&mut self, tree: &Tree)`
- Produces: `Piece::render` builds its subtree with a `Builder` that borrows `HostCore` itself (the root view's borrow ends when its `render` returns). It records the subtree's nodes and their bounds relative to the piece's origin.

- [ ] **Step 1: Write the failing tests** (`pieces.rs`). Each test makes node 10 a piece root with `with_piece_roots`.
  - `text_change_inside_piece_repaints`: change a text node under 10 → the next frame's `bounds_of` and drawn text show the new text. A stale-screen test.
  - `untouched_piece_is_not_rebuilt`: two pieces; a batch touching only the first → `nodes_built` on that frame excludes every node of the second.
  - `node_moved_between_pieces_draws_once_in_new_place`.
  - `piece_root_removed_drops_piece_entity`: `Pieces` has no entry, and there is no panic.
  - `content_sized_piece_grows_when_its_text_grows`: the height increases after a longer text is set.
  - Review Focus 2: `layout_read_of_node_in_reused_piece_is_current`. After a frame where the piece is reused and its origin moved (a sibling above grew), `LayoutStore::read` for a child gives the new `y`, `visible == true`.
  - Review Focus 4: `raised_menu_inside_cached_piece_draws_above_and_takes_click`. A `z-20` absolute menu inside the piece over a sibling outside; a click at the overlap sends `click` with the menu's id, after a frame where the piece was reused.
  - Review Focus 1: `image_ready_inside_cached_piece_repaints`. `with_polled_images`, an `img` in the piece, then `feed_image_done` → `image_status(id)` is ready and the piece re-renders (its `nodes_built` > 0 that frame).
  - Tree: `applied_touched_lists_changed_nodes_and_parents_of_inserted`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-tree -p karui-host --test pieces`
- [ ] **Step 3: Implement.**
  - The parent passes each piece root its `PieceInput`. When the input differs from the stored one, the piece is notified.
  - `invalidate` maps each touched id to its owner piece (through `owner`, falling back to the nearest piece ancestor) and notifies it.
  - `Cascade` flags notify every piece (vars and root attrs change rarely: the accent colour, theme).
- [ ] **Step 4: Run** `--test pieces --test view --test events --test layout --test controls --test selection --test images` and confirm all pass with the policy at `None`. The default path is unchanged.
- [ ] **Step 5: Add `pieces` to the "view" CI steps, then commit.** `git commit -m "host: cached pieces keyed by page subtrees, invalidated from touched nodes"`

### Task 10: Cascading styles invalidate every piece that reads them

**Files:**
- Modify: `crates/karui-host/src/piece.rs`, `crates/karui-host/src/view.rs` (diff of `node_states` per frame → touched), `crates/karui-host/src/variants.rs`
- Test: `crates/karui-host/tests/pieces.rs`

**Interfaces:**
- Consumes: Task 9's `Pieces`, `PieceInput`, `Cascade`.
- Produces:
  - `fn state_changes(old: &HashMap<u64, NodeState>, new: &HashMap<u64, NodeState>) -> Vec<u64>` in `variants.rs`, fed to `Pieces::invalidate`.
  - `PieceInput.page_state_gen` bumps when the viewport width crosses a breakpoint any class uses, or root attrs change.
  - Group-hover: a piece whose subtree has a `group-hover:` refinement records its group names. A hover change on a group node outside the piece notifies the pieces that use that group.

- [ ] **Step 1: Write the failing stale-screen tests** (`pieces.rs`). Each one changes something on an ancestor outside a cached piece and asserts the cached descendant repaints. A repaint means the built colour (`background_of` / `hover_background`) or text colour changes on the next frame.
  - `theme_var_change_repaints_cached_descendant` (`["v","--color-ember","#00ff00"]`).
  - `accent_colour_change_repaints_every_cached_piece`. Three pieces with `bg-ember`, set the var → all three are green.
  - `root_attr_change_repaints_cached_piece`.
  - `group_hover_on_ancestor_restyles_cached_descendant`.
  - `inherited_text_colour_change_reaches_cached_descendant`.
  - `focus_within_state_change_repaints_cached_piece`.
  - `has_checked_change_repaints_ancestor_piece`.
  - Review Focus 3: `hover_inside_cached_piece_repaints`.
  - Review Focus 5: `width_variant_restyles_cached_piece_on_resize`. Resizing 1200 → 900 makes a `max-[1000px]:sr-only` node inside the piece apply.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test pieces`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Task 9 suites plus `hml_interact` with `KARUI_PIECES=auto`. That is a test-only env override read in `WindowView::new` under `cfg(feature = "test-support")`, so it is a no-op until Task 11. Confirm all pass.
- [ ] **Step 5: Commit.** `git commit -m "host: theme vars, root attributes, states, group-hover and breakpoints invalidate the pieces that read them"`

### Task 11: Pieces at the checkpoint's boundaries

**Files:**
- Modify: `crates/karui-host/src/piece.rs` (`PiecePolicy::Auto`), `crates/karui-host/src/view.rs`
- Test: `crates/karui-host/tests/pieces.rs`, `crates/karui-host/tests/hml_interact.rs`

**Interfaces:**
- Consumes: Task 8's decision 3 (bench log, "Checkpoint"). The boundary is **each element child of an element that has ≥ 24 element children** (the cards of HML's game grid are about 97% of the 3051 nodes built per frame). Animated subtrees are pieces too, but Task 13 adds them. Scroll containers' content and text fields are not pieces.
- Produces: `PiecePolicy::Auto` becomes the default in `WindowView::new`. `fn is_piece_root(tree: &Tree, id: u64, decl: &Decl) -> bool` encodes the boundary. The count is of the parent's element children in the tree; text children don't count. Lists nested in a piece make their own items pieces (nested cached views).
- Produces: the `KARUI_PIECES` test-only override (ruling F19): read in `WindowView::new` under `cfg(feature = "test-support")`, `none` or `auto`.
- Known limit (ruling F4): stock GPUI re-renders a cached view whose absolute bounds moved (`vendor/gpui/src/view.rs:545`), so list items inside a scroller are re-rendered on every wheel step until Task 12. This task's scroll test checks pieces that don't move.

- [ ] **Step 1: Write the failing tests.**
  - `auto_policy_makes_chosen_boundaries_pieces`: a scroller with a 30-item list and a 23-item list → the pieces are exactly the 30 items; the 23-item list and the scroller's content are not pieces.
  - `scroll_frame_rebuilds_less`: a scroller holding a 30-item list, beside a second 30-item list outside it. Wheel on the scroller → on those frames `nodes_built` contains no node of the outside list's items (their pieces don't move). It first asserts that at least one frame was profiled (ruling F2).
  - `typing_frame_reuses_every_list_item`: a 30-item list and a controlled text field outside it. A keystroke whose answer touches only the field → on the answer frame `nodes_built` is at most the number of nodes outside the list's items.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test pieces`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run every host suite and `hml_interact`, and confirm all pass with `Auto` on.** Then run both benches and log them, including warm memory. The memory anti-goal is ≤ 0.5× Electron, and Titan had 15.6 MB of headroom at Task 7 (159.8 of 175.4 MB, the Checkpoint's watch item).
- [ ] **Step 5: Commit.** `git commit -m "host: cached pieces on by default at the measured boundaries"`

### Task 12: Scrolling without rebuilding piece contents (Task 8 chose option (a): origin-invariant reuse in vendored GPUI)

**Files:**
- Modify:
  - `vendor/gpui/src/view.rs`: `ViewElementCacheKey` gets a moved-origin rule (below), and replayed prepaint and paint are translated by the origin delta.
  - `vendor/gpui/src/window.rs`: `reuse_prepaint` and `reuse_paint` take an offset and translate what they copy.
  - `vendor/gpui/src/scene.rs`: `replay` with an offset; the painted bounds of a range.
  - `crates/karui-host/src/piece.rs`, `crates/karui-host/src/publish.rs`: a reused piece's nodes are recorded and published at the piece's stored relative bounds plus the root's new origin. The new origin is the piece root's bounds from its parent's recorder, which runs in the root view every frame (`view.rs` `recorder`).
  - `docs/notes/vendor-gpui.md`: the patch and its limits.
  - `.github/workflows/ci.yml`: a Linux step `cargo test --release -p gpui --lib view` (ruling F29).
- Test: `crates/karui-host/tests/pieces.rs`, and a unit test in `vendor/gpui/src/view.rs`'s test module, run with `cargo test --release -p gpui --lib view`.

**Interfaces:**
- Produces: `ViewElement` reuse under a translated origin. A cached view is replayed at a new origin when all of these hold:
  - size, text style and opacity are equal, and the view isn't dirty or refreshing (as today);
  - the visible part of what it painted is the same relative to its origin: `(content_mask ∩ painted_bounds) − origin`, where `painted_bounds` is the union of the clipped bounds of the primitives in its scene range, as `Scene` keeps them (`scene.rs:343-346`). A view cut by the viewport's edge, or coming into view, is re-rendered. Its clipped-away primitives were never recorded (`scene.rs:339-341`);
  - the delta is a whole number of device pixels (the scene and masks are snapped, `window.rs:4089-4093`);
  - its paint range has no input handler (`ElementInputHandler` captures absolute bounds).
- Translated on replay: hitbox bounds and content masks, scene primitive bounds and content masks, and deferred draws' `absolute_offset`. Listener closures keep the `Hitbox` they captured, so `DragMoveEvent.bounds` and keyboard `ClickEvent.bounds` from a moved view are stale. `docs/notes/vendor-gpui.md` records this, and no host listener inside a piece reads them.
- Produces (host): `LayoutStore::read` for a node in a piece that was replayed at a moved origin gives the drawn position (the moved-origin case ruling F4 took out of Task 9).

- [ ] **Step 1: Write the failing tests.**
  - `scroll_frame_rebuilds_no_list_item`: 60 wheel steps on a 369-item grid. The total `nodes_built` over those frames is at most `60 × (rows newly in view or cut by the scroller's edge × items per row + nodes outside the grid's items)`.
  - `layout_read_after_scroll_matches_drawn_position`.
  - `layout_read_of_node_in_reused_piece_is_current_after_origin_moves`: a sibling above grows, the piece is replayed (its `nodes_built` is 0 that frame), and `LayoutStore::read` for a child gives the new `y`, with `visible == true`.
  - `click_in_replayed_piece_after_scroll_hits_moved_item`: after a scroll frame that replayed a list item, a click at its new position sends `click` with its id.
  - `cached_view_reused_after_origin_moves` (gpui unit test): a cached view drawn at origin A, then at origin B with the same size and fully inside the mask → its render isn't called the second time, and the scene's primitives and the hitbox are at B.
  - `cached_view_rerendered_when_clipping_changes` (gpui unit test): moved so the mask cuts it → render is called.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test pieces` and `cargo test --release -p gpui --lib view`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run every host suite, `hml_interact` and `cargo test --release -p gpui --lib view`, and confirm all pass.** `log_viewer_follows_tail_until_scrolled_up` and the scroll scenarios must pass. Then run both benches and log them, including Titan's warm memory.
- [ ] **Step 5: Commit.** `git commit -m "host: scrolling reuses cached list items instead of rebuilding them"`

## Animation

### Task 13: Animations repaint only their own nodes

**Files:**
- Modify: `crates/karui-host/src/animate.rs`, `crates/karui-host/src/view.rs` (`node()`: a running animation or transition makes its node a piece root; nodes under a `display: none` decl skip `animate_node`), `crates/karui-host/src/piece.rs`
- Test: `crates/karui-host/tests/animate.rs`, `crates/karui-host/tests/frame_profile.rs`

**Interfaces:**
- Consumes: Tasks 9–10.
- Produces: `Animator::finish` reports which nodes run: `fn finish(&mut self) -> HashSet<u64>` replaces `-> bool`. The view requests the next frame through each running node's piece, so the root view isn't dirtied by a tick. A node hidden by class (`display: none`) on itself or an ancestor is never sampled, and asks for no frames.

- [ ] **Step 1: Write the failing tests.**
  - `pulse_frame_rebuilds_only_the_animated_node`: a 300-element page with one `animate-pulse` dot → after the first frame, every animation frame has `nodes_built <= 2` and `whole_tree_passes == 0`.
  - `display_none_subtree_does_not_animate`: an `animate-spin` svg inside a `hidden` (class) parent → `run_until_parked` settles with no frames requested.
  - `spin_svg_rotates_in_its_own_piece`: `rotation_of(id)` advances across frames while `nodes_built <= 2`.
  - `transition_on_hover_repaints_only_the_hovered_node`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test animate --test frame_profile`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `--test animate --test pieces --test view` and `hml_interact`, and confirm all pass. Then run `karui-bench --idle-cpu` on `target/stage-pulse` (Linux, 3 runs, `--baseline-pct <A0 median>`). Expected: median ≤ 5% (`PASS`). Log it.
- [ ] **Step 5: Commit.** `git commit -m "animate: ticks repaint only the animated node's piece; hidden nodes don't animate"`

## Typing

### Task 14 (independent): The second synchronous commit keeps its answer

**Files:**
- Modify: `crates/karui-host/src/in_flight.rs` (remember the last answer), `crates/karui-host/src/interact.rs` (`InputState::answer`)
- Test: `crates/karui-host/src/in_flight.rs` (unit), `crates/karui-host/tests/controls.rs`, `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Produces: `InFlight` keeps `last: Option<(u64, SharedString)>`, the newest answered edit and the value it was answered with. `InFlight::answer(seq, value)` for `seq == last.0` re-answers: the later edits are rebased from the previous answer onto `value`. It now returns `Some` where today it returns `None`.

- [ ] **Step 1: Write the failing tests.**
  - Unit: `second_answer_for_the_same_edit_replaces_the_first_keeping_later_typing`. Push "a", "ab", "abc"; answer seq 1 with "A"; answer seq 1 again with "a!" → `Some("a!bc")`.
  - `controls.rs`: `textarea_second_sync_commit_answer_shows_while_typing_ahead`. A controlled textarea whose page sends two `__answer` ops for the same seq (the first "X", the second "Xy") while two more keys are in flight → the field shows `Xy` plus the two keys, with the caret at the end.
  - TS: `two commits in one input event both carry __answer`. A handler `setState` plus a layout-effect `setState` → both ops have `__answer === seq`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --lib in_flight --test controls`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** Also run `textarea_controlled_rewrite_keeps_caret` and `number_input_rejects_letters_keeps_caret`.
- [ ] **Step 5: Commit.** `git commit -m "inputs: a second synchronous commit for the same input event keeps its answer"`

### Task 15: The typing round trip

**Files:**
- Modify:
  - `crates/karui-host/src/bench_drive.rs`: per-keystroke trace.
  - `crates/karui-host/src/interact.rs`: stamp the input event send.
  - `crates/karui-host/src/commands.rs`: stamp batch receipt and apply.
  - `crates/karui-renderer/src/lib.rs` if the trace shows host events waiting behind timers or other work on the renderer thread.
  - `crates/karui-bench/src/gate.rs`: a "Typing trace (KarUI, medians)" table.
- Test: `crates/karui-host/tests/bench.rs`, `crates/karui-renderer/tests/runtime.rs` (only if the renderer is changed)

**Interfaces:**
- Consumes: Tasks 11 and 14.
- Produces: `pub struct TypingTrace { pub key_at: f64, pub event_sent: f64, pub batch_received: f64, pub batch_applied: f64, pub drawn: f64 }`. Times are ms after the keystroke. They go in `DriveResult.typing_trace: Vec<TypingTrace>` and in the report.
- Produces: the trims the trace points at, from this list only (Task 8 decision 5 says which):
  1. The answer batch rebuilds only its touched pieces. This comes from Task 11; confirm it with a test.
  2. The renderer handles a host event before queued timers and idle work.
  3. A batch that arrives during a frame is drawn in the next frame, not one later (the frame is requested at once).

- [ ] **Step 1: Write the failing tests.**
  - `typing_trace_stages_are_ordered_and_complete`: 7 traces, each with `event_sent <= batch_received <= batch_applied <= drawn`.
  - `answer_batch_rebuilds_only_touched_pieces`: `nodes_built` on the answer frame ≤ the touched subtree.
  - If trim 2 is taken: `host_event_runs_before_pending_timer` in `runtime.rs`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test bench`
- [ ] **Step 3: Implement** the trace, then the chosen trims.
- [ ] **Step 4: Run** the tests, `--test controls --test events` and `hml_interact`, and confirm all pass. Then run both benches and log them with the trace table.
- [ ] **Step 5: Commit.** `git commit -m "typing: per-keystroke trace through the round trip; <the trims taken>"`

### Task 16 (conditional: typing still misses after Task 15, and the owner approves R2's alternative): The echo counts

**Files:**
- Modify: `crates/karui-host/src/bench_drive.rs` (`bench_shows`: the field's drawn text), `bench/probe.js` (unchanged endpoint for Electron, where echo and commit share a frame), `crates/karui-bench/src/gate.rs` (`INTERACTIVE_NOTE`; a reported-only row "typing to page answer")
- Test: `crates/karui-host/tests/bench.rs`, `crates/karui-host/tests/controls.rs`

**Interfaces:**
- Produces: the gating typing row ends at the first frame that draws the typed text in the field, for both engines. A reported row keeps M2's "page answer drawn" endpoint, so the React round trip stays visible.

- [ ] **Step 1: Write the failing tests.**
  - `bench_drive_typing_ends_at_the_fields_echo`. It replaces `bench_drive_typing_waits_for_the_page_not_the_fields_echo`, which moves to the reported row.
  - `echo_survives_the_page_rejecting_the_value`: a number field and a letter → the echo is removed when the answer comes; the caret holds.
  - `echo_survives_the_page_rewriting_the_value`: uppercase.
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests and both benches, and log them.
- [ ] **Step 5: Commit.** `git commit -m "bench: typing row ends at the field's echo (owner decision); page-answer row reported"`

## Track E — Electron-layer gaps (independent)

### Task 17: `nxm://` deep links at the API level

**Files:**
- Modify:
  - `crates/karui-electron/src/ops/deep_link.rs`: a Linux `imp`.
  - `crates/karui-electron/js/electron/app.js`: `_protocolCommand`. The default arguments become `['--app-dir', info.appDir]`.
  - `tests/electron/instance/protocol-client.js` and `.out`.
- Create:
  - `tests/electron/instance/protocol-client-linux.js` and `.out` (`// karui-only:`, `// env:` headers pointing `XDG_DATA_HOME`/`XDG_CONFIG_HOME` at temp dirs).
  - `crates/karui-host/tests/deep_link.rs` and its fixture app `crates/karui-host/tests/fixtures/deep-link/`.
- Test: `crates/karui-electron/tests/electron_suite.rs` (`instance`), `crates/karui-host/tests/deep_link.rs`

**Interfaces:**
- Produces (Linux):
  - `set(scheme, exe, args)` writes `$XDG_DATA_HOME/applications/karui-<app name>-<scheme>.desktop` with:
    - `Type=Application`, `NoDisplay=true`
    - `Exec="<exe>" <args> %u`
    - `MimeType=x-scheme-handler/<scheme>;`
  - It sets `x-scheme-handler/<scheme>=<file name>` under `[Default Applications]` in `$XDG_CONFIG_HOME/mimeapps.list`, keeping other lines.
  - `is_set` reads `mimeapps.list` and the desktop file's `Exec`. `remove` deletes both.
  - The XDG variables fall back to `~/.local/share` and `~/.config` when unset or relative.
  - `deepLinkSet` gains a 4th argument, the app name (`app.getName()`).
- Produces (Windows): unchanged registry layout, but the command is now `"<exe>" --app-dir "<dir>" "%1"`.

- [ ] **Step 1: Write the failing tests.**
  - `protocol-client-linux.js`: `setAsDefaultProtocolClient('karui-test-scheme')` → `true`, `isDefaultProtocolClient` → `true`. It prints the desktop file's `Exec` (with temp paths replaced by `<tmp>`) and the `mimeapps.list` line. Then remove → `false`.
  - `protocol-client.js` (Windows branch): `isDefaultProtocolClient` after set, and the registry command contains `--app-dir`.
  - `deep_link.rs`: `registered_command_starts_karui_and_reaches_second_instance`.
    - Linux: temp XDG dirs. Windows: scheme `karui-test-<pid>` under `HKCU\Software\Classes`, removed by a drop guard.
    - First, `karui --headless --app-dir <fixture>` takes the lock.
    - The registered command line, with `%u`/`%1` replaced by `nxm://test/mods/1/files/2` and `--headless` added after the program (no display in CI), runs as a second instance.
    - Asserts: the second instance exits 0, and the first writes the URL it got in `second-instance`'s argv to `<tmp>/got.txt`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-electron --test electron_suite instance`; `cargo test --release -p karui-host --test deep_link`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and confirm they pass,** and that `~/.config/mimeapps.list` is unchanged (`git diff --no-index` against a copy taken before the run).
- [ ] **Step 5: Add `deep_link` to both "startup and idle" CI steps, then commit.** `git commit -m "electron: setAsDefaultProtocolClient on Linux (XDG desktop file + mimeapps.list) and with --app-dir on Windows"`

### Task 18: Real desktop notifications

**Files:**
- Modify:
  - `crates/karui-electron/Cargo.toml`: on Linux, `notify-rust = "=4.19.0"`; on Windows, `tauri-winrt-notification = "=0.8.1"`; zbus 6.8 as a Linux dev-dependency for the fake server.
  - `crates/karui-electron/src/ops/mod.rs`
  - `crates/karui-electron/js/electron/notification.js`
  - `tests/electron/stubs/notification.js` and `.out`: move it to a new `notification` area.
- Create:
  - `crates/karui-electron/src/ops/notification.rs`
  - `crates/karui-electron/tests/notification.rs` (Linux: private bus via `dbus-run-session`, plus a fake `org.freedesktop.Notifications` server)
  - `tests/electron/notification/show.js` and `.out`
- Test: `crates/karui-electron/tests/notification.rs`, the `electron_suite` `notification` area

**Interfaces:**
- Produces (ops):
  - `notificationSupported() -> bool`. Linux: the notification service answers `GetServerInformation` within 500 ms. Windows: `true`.
  - `notificationShow(id: u32, title: String, body: String, icon: String) -> bool`
  - `notificationClose(id: u32)`
  - async `notificationNext() -> {id: u32, kind: "show" | "click" | "close" | "failed"}`
- Produces (JS): `Notification.isSupported()` reflects the op. `new Notification({title, body, icon, silent})` emits `show`, `click`, `close` and `failed` like Electron's.
- Mapping:
  - Linux: notify-rust, with the `default` action meaning click; closed means `close`.
  - Windows: a toast with the app's `setAppUserModelId` id (or the exe path when unset); `on_activated` means click; `on_dismissed` means close.

- [ ] **Step 1: Write the failing tests.**
  - `notification.rs` (Linux):
    - `show_sends_notify_with_title_body_icon`: the fake server records `Notify(app_name, …, summary, body, app_icon)`.
    - `server_action_invoked_emits_click`
    - `server_closed_emits_close`
    - `no_service_means_unsupported`: the fake server isn't started → `notificationSupported()` is false within 600 ms.
  - `show.js` (karui-only, fake UI, `// env:` pointing at no bus): `isSupported` is false, and `show()` emits `failed` once, without throwing.
- [ ] **Step 2: Run them and confirm they fail.** `dbus-run-session -- cargo test --release -p karui-electron --test notification`; `cargo test --release -p karui-electron --test electron_suite notification`
- [ ] **Step 3: Implement.** The Linux waiting thread is named `karui-notify-<id>` and ends when the notification closes. Windows toasts are built on the main JS thread's op call.
- [ ] **Step 4: Run them and confirm they pass.** On Windows CI only the `electron_suite` case runs; a real toast appearing is in the manual list (Task 29).
- [ ] **Step 5: Add a `notification` CI step (Linux wraps it in `dbus-run-session`), then commit.** `git commit -m "electron: real Notification via freedesktop D-Bus (Linux) and toasts (Windows)"`

### Task 19: Windows stale single-instance lock without the wait

**Files:**
- Modify: `crates/karui-electron/src/ops/single_instance.rs` (Windows `imp`), `tests/electron/instance/stale.js` and `.out`
- Test: the unit tests in `single_instance.rs` (`#[cfg(windows)]`), the `electron_suite` `instance` area

**Interfaces:**
- Produces: the lock file holds `<port> <token> <pid> <creation time, 100 ns units>`.
  - `fn holder_alive(pid: u32, created: u64) -> bool` (`OpenProcess` plus `GetProcessTimes`).
  - A file whose holder is dead, or a reused pid, is removed at once.
  - A two-field file (old format) is connected to with a 250 ms timeout instead of `IO_TIMEOUT`.

- [ ] **Step 1: Write the failing tests.**
  - `dead_holder_lock_is_taken_without_connecting`: a file naming pid 4294967 and a free port → `acquire` returns a listener in under 100 ms.
  - `live_holder_still_gets_the_message`.
  - `stale.js` (Windows branch) writes the 4-field dead form and prints `fast: true` when `requestSingleInstanceLock()` returns within 500 ms.
- [ ] **Step 2: Run them and confirm they fail** on Windows (CI, or Titan through the peer chat): `cargo test --release -p karui-electron --lib single_instance`; `cargo test --release -p karui-electron --test electron_suite instance`.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and confirm they pass** on Windows. Linux is unchanged: run the `instance` area there too.
- [ ] **Step 5: Commit.** `git commit -m "electron: a Windows single-instance lock left by a killed process is taken at once"`

## Track F — Keyboard focus navigation (independent)

### Task 20: Tab and Shift+Tab in DOM order

**Files:**
- Modify:
  - `crates/karui-tree/src/props.rs` (`tab_index: Option<i32>`)
  - `packages/react-dom/src/elements.ts` (`tabIndex`)
  - `packages/react-dom/src/events.ts` (`defaultAction`: Tab)
  - `crates/karui-tree/src/tree.rs` (`Applied.focus_next`)
  - `crates/karui-host/src/commands.rs` (`NodeFocus::FocusNext`)
  - `crates/karui-host/src/view.rs`
- Create: `crates/karui-host/src/focus_nav.rs`
- Test: `crates/karui-host/tests/events.rs`, `packages/react-dom/test/events.test.tsx`, `crates/karui-tree/tests/tree.rs`

**Interfaces:**
- Produces (TS): an unprevented `keydown` with `key === 'Tab'` queues `['p', 0, { __focusNext: shiftKey ? -1 : 1 }, []]` (R6).
- Produces (host): `pub(crate) fn tab_order(tree: &Tree, states: &HashMap<u64, NodeState>, drawn: &HashSet<u64>) -> Vec<u64>`.
  - Focusable nodes: `input`, `textarea`, `select`, `button`, `a[href]`, `summary`, controls, and any node with `tab_index >= 0`.
  - Excluded: disabled nodes (including fieldset-disabled), anything inside `inert`, anything not drawn (`hidden`, closed details or dialog, `display: none`), and `tab_index < 0`.
  - Order: positive `tab_index` ascending, ties in DOM order, then the rest in DOM order.
- Produces: `NodeFocus::FocusNext(i8)` moves focus to the next or previous node in `tab_order`, wrapping, and marks it keyboard-focused (`focus-visible`). With nothing focused, Tab focuses the first node.

- [ ] **Step 1: Write the failing tests.**
  - `tab_moves_focus_in_dom_order_and_wraps`
  - `shift_tab_moves_back`
  - `tabindex_positive_comes_first_negative_is_skipped`
  - `tab_skips_disabled_inert_and_hidden`
  - `prevented_tab_keydown_does_not_move_focus` (TS: no `__focusNext` queued)
  - `tab_focus_is_focus_visible`: a `focus-visible:` style applies after Tab, not after a click.
  - Tree: `focus_next_pseudo_prop_is_reported`.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-tree -p karui-host --test events`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and confirm they pass,** with `--test controls --test selection` unchanged.
- [ ] **Step 5: Commit.** `git commit -m "focus: Tab and Shift+Tab move focus in DOM order (tabindex, disabled, inert, hidden)"`

### Task 21: Focus rings as outlines; `sr-only` focusable but invisible

**Files:**
- Modify:
  - `crates/karui-host/src/style_map.rs` (remove ring and outline from `shadows`; add `focus_ring`)
  - `crates/karui-host/src/view.rs` (the ring overlay child)
  - `packages/vite-plugin/src/compileClasses.ts` (`sr-only` → `{ srOnly: true }`)
  - `crates/karui-tree/src/decl.rs` (`sr_only: Option<bool>`)
  - `crates/karui-host/src/controls.rs` (arrow keys across a radio `name` group reach `sr-only` radios)
- Test: `crates/karui-host/tests/style_map.rs`, `crates/karui-host/tests/view.rs`, `crates/karui-host/tests/controls.rs`, `packages/vite-plugin/test/compileClasses.test.ts`

**Interfaces:**
- Produces: `pub(crate) struct RingOverlay { pub outset: f32, pub width: f32, pub color: Hsla, pub radius: Option<f32> }` and `pub(crate) fn focus_ring(decl: &Decl, ctx: &StyleCtx) -> Option<RingOverlay>`.
  - `outset` is `offset + width` for `outline`, and `width` for `ring` (Tailwind's ring has no offset unless `ring-offset`).
  - Drawn as an absolutely positioned, border-only, `pointer-events: none` child at `-outset` on every side. Never filled.
  - The focus and focus-visible refinements switch the overlay's border colour, not a shadow.
- Produces: `srOnly` draws the node as an absolute 1×1 px box with `overflow: hidden` and opacity 0. It stays in the tree, is focusable, takes arrow keys, and counts for `has-[:focus-visible]` and `peer-*`.

- [ ] **Step 1: Write the failing tests.**
  - `ring_draws_outside_transparent_button_without_fill`. A transparent `focus-visible:ring-2` button focused by Tab → the overlay's bounds are the button's inflated by 2 px; the button's built background is still `None`; the shadow list is empty.
  - `outline_offset_places_ring_outside`: `outline-2 outline-offset-2` → inflated by 4 px.
  - TS: `sr-only compiles to srOnly`.
  - `sr_only_radio_takes_focus_and_arrow_keys`: two `sr-only` radios in one `name` group → Tab focuses the first; ArrowDown sends `change` for the second.
  - `has_focus_visible_shows_ring_on_label_of_focused_sr_only_radio`.
  - Review Focus 3: `focus_ring_inside_cached_piece_shows`. The button is inside a piece (`with_piece_roots`); Tab → the overlay is drawn on the next frame.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test style_map --test view --test controls`; `npx vitest run --maxWorkers=2 packages/vite-plugin`
- [ ] **Step 3: Implement.** If Task 9 hasn't landed yet, mark `focus_ring_inside_cached_piece_shows` `#[ignore = "needs Task 9"]` and un-ignore it in Task 9's Step 4.
- [ ] **Step 4: Run them and confirm they pass.** Then do the HML strict build (stage) with no new unsupported rules.
- [ ] **Step 5: Commit.** `git commit -m "focus: rings and outlines drawn outside the box; sr-only stays focusable"`

## Track G — Automated checks instead of hand checks (independent)

Every row of M2's hand-check sheet maps to a test:

| M2 row | Test (file) | Task |
|---|---|---|
| Game grid and search | `ctrl_f_focuses_game_search_and_filters_grid` (hml_interact), `hml_covers_and_scroll` (hml_images) | existing |
| Title bar | `title_bar_buttons_and_drag` (hml_handcheck) | 22 |
| Profiles | `profiles_create_rename_delete` (hml_handcheck) | 22 |
| Launch bar | `launch_bar_launch_reaches_main` (hml_handcheck) | 22 |
| Mod list toggles and menus | `toggle_mod_checkbox_round_trips_ipc` (existing), `mod_row_menu_opens_over_list_and_escape_closes` (hml_handcheck) | 22 |
| Drag-drop install | `drop_zip_on_mod_list_starts_install` (existing; runs on Windows CI too) | existing |
| Thunderstore browse and detail | `open_package_readme_renders_markdown_table`, `thunderstore_toolbar_fits_one_row` (existing), `thunderstore_browse_lists_and_opens_detail` (hml_handcheck) | 23 |
| Nexus browse and detail | `nexus_browse_and_detail` (hml_handcheck) | 23 |
| GitHub browse and detail | `github_browse_and_detail_readme` (hml_handcheck) | 23 |
| README images | `github_readme_relative_image_and_link` (hml_handcheck) | 23 |
| Blur ×3 | `modal_backdrop_blurs`, `grid_badges_have_backdrop_blur`, `sidebar_cover_has_layer_blur` (hml_handcheck) | 23 |
| Config editor | `config_editor_ctrl_s_saves` (existing), `config_editor_raw_mode_round_trips` (hml_handcheck) | 22 |
| Log viewer | `log_viewer_follows_tail_until_scrolled_up` (existing), `select_and_copy_in_readme` (hml_handcheck) | 22 |
| Share and import | `share_and_import_round_trip` (hml_handcheck) | 23 |
| Settings and accent | `accent_colour_change_restyles_live` (existing) | existing |
| Context menus | `context_menu_cut_copy_paste_in_search_box` (hml_handcheck) | 23 |
| Keyboard-only dialogs | `keyboard_only_dialog_tab_between_fields` (hml_handcheck) | 23 |
| Toasts | `toast_appears_and_dismisses` (hml_handcheck) | 22 |
| Electron parity | `electron_runs_karui_branch_adaptations` (parity) | 26 |

### Task 22: A shared HML rig; hand-check rows for shell, launching, tools and feedback

**Files:**
- Create:
  - `crates/karui-host/tests/hml_rig/mod.rs`: `Rig`, the tree query helpers and `scenario()` move here from `hml_interact.rs`, unchanged.
  - `crates/karui-host/tests/hml_handcheck.rs`
- Modify:
  - `crates/karui-host/tests/hml_interact.rs` (`mod hml_rig;`)
  - `crates/karui-host/src/view.rs`: test-support `last_press_region() -> Option<AppRegion>`, `window_gestures() -> Vec<WindowGesture>` (`enum WindowGesture { Move, Zoom }`).
  - `crates/karui-host/src/launch.rs`: test-support `Host::window_ops() -> Vec<(u32, WindowOp)>`.
  - `crates/karui-host/tests/fixtures/hml-interact/`: fixtures as the new scenarios need them.
  - `.github/workflows/ci.yml`
- Test: `crates/karui-host/tests/hml_handcheck.rs`

**Interfaces:**
- Produces: `hml_rig::Rig` with today's methods, plus:
  - `fn ipc_channels(&self) -> Vec<String>` (from `HostCore::ipc_channels`)
  - `fn clipboard_text(&mut self) -> Option<String>`
  - `fn window_ops(&self) -> Vec<(u32, WindowOp)>`
- Produces scenarios. Each asserts one visible or recorded outcome:
  - `title_bar_buttons_and_drag`:
    - The minimise button → `hml:window:minimize` is in `ipc_channels()`, and `WindowOp::Minimize` is in `window_ops()`.
    - Maximise → `WindowOp::Maximize`.
    - A press on the title bar → `last_press_region() == Some(AppRegion::Drag)`.
    - A double press → `WindowGesture::Zoom` (Linux).
    - Close → the app exits 0.
  - `profiles_create_rename_delete`: the profile dir exists after create; `hml-profile.json` has the new name after rename; the dir is gone after delete.
  - `launch_bar_launch_reaches_main`: `hml:launch` is in `ipc_channels()`, and the launch bar shows HML's missing-Steam message (its exact text is read from HML's source when writing the test).
  - `mod_row_menu_opens_over_list_and_escape_closes`: the menu's first item is the topmost node at its centre (`topmost_at`), and Escape removes it.
  - `config_editor_raw_mode_round_trips`: switch to raw, edit a value, Ctrl+S → the file on disk has it.
  - `select_and_copy_in_readme`: drag across a README paragraph, Ctrl+C → `clipboard_text()` is that text.
  - `toast_appears_and_dismisses`: a config save's toast text appears, then is gone within its timeout plus 1 s.
- Also: `zero_js_errors_across_all_scenarios` covers `hml_handcheck` too, with its own copy over its own scenario list.

- [ ] **Step 1: Move the rig** with no behaviour change. Run `cargo test --release -p karui-host --test hml_interact`: all 12 still pass.
- [ ] **Step 2: Write the scenarios and confirm they fail.** `cargo test --release -p karui-host --test hml_handcheck -- --nocapture` shows the real gaps as failures.
- [ ] **Step 3: Fix the gaps** in the owning host file, each with a unit test there first.
- [ ] **Step 4: Run** `hml_handcheck` and `hml_interact`, and confirm all pass.
- [ ] **Step 5: Add `hml_handcheck` to the Linux stage section of CI, then commit.** `git commit -m "tests: shared HML rig; automated hand checks for shell, launching, tools and toasts"`

### Task 23: Hand-check rows for browsing, blur and dialogs

**Files:**
- Modify: `crates/karui-host/tests/hml_handcheck.rs`, `crates/karui-host/tests/fixtures/hml-interact/` (Nexus and GitHub catalog, README and image fixtures)
- Test: `crates/karui-host/tests/hml_handcheck.rs`

**Interfaces:**
- Consumes: Task 22's rig. For the keyboard row, Tasks 20–21.
- Produces scenarios:
  - `thunderstore_browse_lists_and_opens_detail`
  - `nexus_browse_and_detail`
  - `github_browse_and_detail_readme`
  - `github_readme_relative_image_and_link`: the image request URL is the `raw.githubusercontent.com/…/docs/a.png` form, and a relative link click asks `OpenExternal` for the `github.com/…/blob/…` URL.
  - `modal_backdrop_blurs`: `blur_of(backdrop).0 == Some(2.0)`.
  - `grid_badges_have_backdrop_blur`: `blur_of(badge).0 == Some(4.0)`, from `backdrop-blur-sm`.
  - `sidebar_cover_has_layer_blur`: `blur_of(cover).1 == Some(40.0)`, from `blur-2xl`.
  - `share_and_import_round_trip`: the share code text is non-empty; pasting it into Import shows the profile name.
  - `context_menu_cut_copy_paste_in_search_box`: type, select all, menu Cut → empty field and clipboard set; menu Paste → the text is back.
  - `keyboard_only_dialog_tab_between_fields`: open the GitHub dialog, Tab → the first field focused; Tab → the next; arrow keys move between the `sr-only` radios; Escape closes.

- [ ] **Step 1: Write the scenarios and confirm they fail.** `cargo test --release -p karui-host --test hml_handcheck -- --nocapture`
- [ ] **Step 2: Add fixtures** until the only failures left are KarUI gaps.
- [ ] **Step 3: Fix the gaps** in the owning file, each with a unit test there first.
- [ ] **Step 4: Run** `hml_handcheck`, and confirm all pass.
- [ ] **Step 5: Commit.** `git commit -m "tests: automated hand checks for browsing, blur, share, context menus and keyboard-only dialogs"`

### Task 24: Native dialogs with a fake backend

**Files:**
- Modify: `crates/karui-host/src/dialog.rs`, `crates/karui-host/src/launch.rs` (`Ui::show_dialog` goes through the backend; `AppOptions.dialogs`)
- Create: `crates/karui-host/tests/dialog.rs`
- Test: `crates/karui-host/tests/dialog.rs`, `crates/karui-host/tests/hml_handcheck.rs`

**Interfaces:**
- Produces:
  - `pub trait DialogBackend: Send + Sync + 'static`, with:
    - `fn open(&self, options: PathPromptOptions) -> futures::channel::oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>>`
    - `fn save(&self, directory: PathBuf, suggested_name: Option<String>) -> oneshot::Receiver<anyhow::Result<Option<PathBuf>>>`
  - `pub struct GpuiPicker` (today's behaviour).
  - `#[cfg(feature = "test-support")] pub struct FakePicker { answers: Mutex<VecDeque<FakeAnswer>>, seen: Mutex<Vec<DialogRequest>> }` with `pub fn answer(&self, a: FakeAnswer)` and `pub fn seen(&self) -> Vec<DialogRequest>`, where `pub enum FakeAnswer { Paths(Vec<PathBuf>), Path(PathBuf), Cancel, Fail(String) }`.
  - `AppOptions.dialogs: Option<Arc<dyn DialogBackend>>`. `None` means `GpuiPicker`.

- [ ] **Step 1: Write the failing tests.**
  - `open_dialog_answer_reaches_main_as_file_paths`: a fixture main calls `showOpenDialog` and prints `filePaths`.
  - `canceled_dialog_resolves_canceled_true`
  - `failed_dialog_resolves_canceled_and_logs`
  - `save_dialog_passes_folder_and_name`: `seen()[0]` has the default path split.
  - `hml_handcheck`: `install_from_file_uses_open_dialog`. The fake answers `DropMod.zip` → the install starts, as in the drop scenario.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test dialog`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and confirm they pass,** with `tests/electron/dialog` unchanged.
- [ ] **Step 5: Add `dialog` to the "startup and idle" CI steps, then commit.** `git commit -m "dialogs: request/answer path through a DialogBackend, tested with a fake picker"`

### Task 25: Paint order and hit tests

**Files:**
- Create: `crates/karui-host/tests/hit_test.rs`
- Modify: `crates/karui-host/src/stacking.rs` only if a test finds a gap. Each fix goes in with its test.
- Test: `crates/karui-host/tests/hit_test.rs`, `crates/karui-host/tests/hml_handcheck.rs`

**Interfaces:**
- Consumes: `WindowView::topmost_at` (Task 7) and the event sink.
- Produces tests. Each asserts which node receives the event: the sink has a `click` or `mouseenter` with the expected target, and none with the covered node's id.
  - `menu_over_page_receives_click_not_page`
  - `hover_over_overlapping_badge_hovers_badge_only`
  - `modal_backdrop_blocks_clicks_and_hover_to_page`
  - `select_popup_over_modal_receives_click`
  - `toast_over_modal_takes_its_own_click`
  - `absolute_icon_over_input_takes_click_input_keeps_focus_on_text_area`
  - `raised_box_in_lower_context_stays_under_higher_sibling_context`: the gap noted in `stacking.rs`. Fix it, or pin today's behaviour with the note's wording if the fix needs GPUI changes. Say which in the commit.
  - HML: `context_menu_over_mod_list_takes_click` and `title_bar_menu_item_hover_over_grid` (hml_handcheck).

- [ ] **Step 1: Write the tests.**
- [ ] **Step 2: Run them and confirm which fail.** `cargo test --release -p karui-host --test hit_test`
- [ ] **Step 3: Fix the failures** in `stacking.rs` / `view.rs`.
- [ ] **Step 4: Run them and confirm they pass,** with `--test events --test view` unchanged.
- [ ] **Step 5: Add `hit_test` to the "events" CI steps, then commit.** `git commit -m "tests: paint order and hit testing for menus, popovers, modals, badges and toasts"`

### Task 26: Layout parity with Chromium

**Files:**
- Create:
  - `scripts/parity/electron-bounds.mjs`
  - `crates/karui-host/tests/fixtures/parity/screens.json`
  - `crates/karui-host/tests/parity.rs`
- Modify:
  - `crates/karui-host/Cargo.toml`: `karui-bench` as a dev-dependency, for `headless::Headless`.
  - `.github/workflows/ci.yml`: a Linux stage step.
- Test: `crates/karui-host/tests/parity.rs`

**Interfaces:**
- Produces `screens.json`: `[{ "name": string, "steps": [Step], "elements": [{ "name": string, "find": Find, "tol"?: number }] }]`.
  - `Step` is `{click: Find} | {key: string} | {type: string} | {wait: Find}`.
  - `Find` is `{text} | {exact} | {placeholder} | {title} | {bench} | {tag, classHas}`, with the same meaning as `hml_rig`'s finders.
  - Screens: `library`, `game_mods`, `browse_thunderstore`, `settings_modal`, `config_editor`, `log_viewer`, each with 6–10 key elements (window chrome, sidebars, toolbars, first card or row, modal box, primary buttons).
  - The default `tol` is 4 px per edge (R10).
- Produces `node scripts/parity/electron-bounds.mjs --electron <bin> --app <stage/electron> --profile <dir> --screens <json> --out <json>`:
  - launches Electron with `--ozone-platform=x11 --remote-debugging-port=0 --user-data-dir=<tmp>` and a 1200×780 window;
  - reads `DevToolsActivePort` and drives CDP over Node's `WebSocket`;
  - runs each screen's steps and writes `{screen: {element: {x, y, w, h}}}`.
  - It never uses a fixed port. It kills only the Electron it started.
- Produces `parity.rs`:
  - starts `Headless` (cage, private bus), runs the script inside it with the same throwaway profile (the hml-interact `prepare.mjs`);
  - runs KarUI through `hml_rig` with the same steps, reading bounds from the layout store;
  - compares edge by edge.
- Produces, in the same Electron session: `electron_runs_karui_branch_adaptations`. A modal opens, Ctrl+F focuses the search box, and the GitHub dialog's radios change with arrow keys (the old Electron parity row).

- [ ] **Step 1: Write the tests.**
  - One `#[test]` per screen, `parity_<screen>`. A failure lists each element's edges from both engines and the differences.
  - `find_query_matches_same_node_in_rust_and_js`: one fixture tree, both finders, same node. The Rust side runs the JS finder through `node`.
  - `electron_runs_karui_branch_adaptations`.
- [ ] **Step 2: Run them and confirm which fail.** `cargo test --release -p karui-host --test parity -- --nocapture`. Each failure is a real layout difference or a too-strict tolerance; R10 says how far a tolerance may go.
- [ ] **Step 3: Fix the real differences** in the owning host file, each with a `view.rs` unit test.
- [ ] **Step 4: Run them and confirm they pass.** Then confirm with `ps` that no Electron or cage process the test started is left.
- [ ] **Step 5: Add `parity` to the Linux stage section of CI, then commit.** `git commit -m "tests: layout parity with Chromium on six HML screens; Electron runs the karui branch's adaptations"`

## Track H — Carried correctness must-dos (independent)

### Task 27: Page generations; loads read off the UI thread; `loadFile` always settles

**Files:**
- Modify:
  - `crates/karui-host/src/commands.rs`: `Deliver`, `on_renderer_output`, `load_url`, `Page.key`.
  - `crates/karui-host/src/prestart.rs`: reloads are prestarted too; the `TODO(M2)` comments go.
  - `crates/karui-host/src/launch.rs`: a `Msg::PagePrepared` path.
  - `crates/karui-electron/src/lib.rs`: `UiEvent::DidFailLoad`.
  - `crates/karui-electron/js/electron/web_contents.js`: `did-fail-load`; `loadFile`/`loadURL` reject.
  - Every `HostCore::new(…, Arc::new(|_, _| {}))` in tests.
- Test: `crates/karui-host/tests/prestart.rs`, `crates/karui-host/tests/headless_hml.rs`, `tests/electron/window/` (a new `load-missing.js`, `// host-only:` if it needs the real host)

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub struct PageKey { pub wc: u32, pub page: u64 }`
  - `pub type Deliver = Arc<dyn Fn(PageKey, RendererOutput) + Send + Sync>`
  - `HostCore` hands out `page` numbers per load, increasing per `wc`. `on_renderer_output(key, out, ui)` drops output whose `key.page` is neither the installed page nor the prestarted page waiting for adoption.
- Produces: `load_url` never reads files on the UI thread. A page not prestarted is prepared on a thread named `karui-load-<wc>`. Its result comes back as `HostCore::page_prepared(key, Result<PreparedPage, PageError>, ui) -> Vec<UiEvent>`. A result for a superseded key is dropped (its renderer retired).
- Produces: `PageError::Read` and `PageError::Scripts` send `UiEvent::DidFailLoad { web_contents_id, error_code: -6, error_description: String, url: String }`. `webContents.loadFile`/`loadURL` reject with `Error('ERR_FILE_NOT_FOUND (-6) loading …')`, as Electron does.

- [ ] **Step 1: Write the failing tests.**
  - `reload_output_of_new_page_never_reaches_old_tree`: output delivered with the old key after a reload is dropped; the new key's batch applies.
  - `two_quick_loads_show_only_the_second_page`: load A, then B, before A's renderer reports → the tree holds only B's nodes, and A's renderer is retired.
  - `reload_is_prestarted`
  - `load_reads_html_off_the_ui_thread`: a test-support hook records the thread name of each `prepare_page` call → it starts with `karui-load-` or `karui-cmd`, never the UI thread.
  - `load_file_of_unreadable_html_rejects`: `did-fail-load` with -6, and the promise rejects.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test prestart --test headless_hml`; `cargo test --release -p karui-electron --test electron_suite window`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** every host suite (the `Deliver` change touches many tests) and `hml_interact`, and confirm all pass.
- [ ] **Step 5: Commit.** `git commit -m "host: page generations on renderer output; loads prepared off the UI thread; loadFile rejects unreadable pages"`

### Task 28: The `gpu-adapter.failed` marker is cleared

**Files:**
- Modify: `crates/karui-host/src/gpu_pin.rs`, `crates/karui-host/src/launch.rs` (clear after the first frame of a pinned launch)
- Test: `crates/karui-host/tests/gpu_pin.rs`

**Interfaces:**
- Produces:
  - `pub fn clear_stale_failed(hint_path: &Path, hint: Option<&str>)` removes the marker when the hint no longer equals it.
  - `pub fn pinned_launch_drew(hint_path: &Path)` removes it after a pinned launch's first frame. That launch used `KARUI_GPU_PINNED=1`, so the pin works.
  - `apply_at_startup` calls `clear_stale_failed`.

- [ ] **Step 1: Write the failing tests.**
  - `failed_marker_is_removed_when_the_hint_changes`
  - `failed_marker_kept_while_the_hint_matches`
  - `failed_marker_is_removed_after_a_pinned_launch_draws`
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test gpu_pin`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "gpu pin: clear the failed-adapter marker once it no longer applies"`

## Close-out

### Task 29: Final bench, stopping rule, results, review

**Files:**
- Create: `docs/results/m3.md`
- Modify:
  - `docs/results/m3-bench-log.md` (final sections)
  - `docs/results/m2-handcheck.md`: a header line saying M3 automated it, with a link to m3.md's mapping.
  - `docs/superpowers/specs/2026-12-26-karui-m3-speed-design.md`: Status line.

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Run the final measurements on the branch head.**
  - `BENCH_LINUX final` and `BENCH_TITAN final`, 6 warm runs each, `--gate speed` with the A0 baselines.
  - `karui-bench --idle-cpu` on the pulse stage, with `--baseline-pct` set to A0's median.
  - Expected: memory ≤ 0.5× and launch ≤ 1.05× on both platforms. Every speed row is `PASS`, or `HALF-GAP` with its cause found in the frame profile or typing trace.
- [ ] **Step 2: Apply the stopping rule.** Verdict `GO` closes M3. `HALF-GAP` closes it only with each missed row's cause written up in Step 3. Any `FAIL` keeps M3 open: add a task to this plan for that row and go back to Step 1 after it.
- [ ] **Step 3: Write `m3.md`**, in m2.md's shape.
  - Summary and what M3 delivered.
  - The bench: A0 against final on both platforms, idle CPU, frame-profile and typing-trace tables, and the stopping-rule verdict per row with the write-up of any `HALF-GAP` cause.
  - The hand-check mapping table, copied from Track G.
  - The manual checks left. Keep this list to three: clicking through a real native picker; a real notification appearing on Linux and Windows; a real `nxm://` link from a browser reaching a running KarUI HML (M4 makes it HML's own button).
  - Carried to M4.
- [ ] **Step 4: Run every CI step locally on Linux, then push and dispatch CI** (the owner approved pushing at execution start). Confirm green on both jobs. Then run the final whole-branch review (superpowers:requesting-code-review), fix what it finds, and re-run the affected suites.
- [ ] **Step 5: Commit and finish.** `git commit -m "docs: M3 results"`. Then follow superpowers:finishing-a-development-branch. After the merge, remove `~/Documents/GitHub/karui-m3` and delete its `target/`. Run `nice -n 19 python3 -I ~/.claude/scripts/cargo-trim.py ~/Documents/GitHub/karui` on the main checkout.
