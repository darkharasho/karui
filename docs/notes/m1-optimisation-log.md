# M1 optimisation log

Running record of the Linux optimisation pass (Tasks 17-24) after the spike gate came back NO-GO. Task 17 fixed the bench (warm and cold runs, isolated measure-only, first-screen race) and recorded the baseline below. Each lever task appends one row to the lever table.

The gate is evaluated on warm runs. Warm means the installed app's second launch, the same for both engines: each engine's whole cache dir (`XDG_CACHE_HOME`: GPU and shader caches, fontconfig, Mesa and NVIDIA caches) and whole userData (HTTP cache, GPU persistent cache, local storage, the preload code cache) persist across runs after one discarded warm-up, and only HML's data files (`settings.json`, `cache/ecosystem.json` with a fresh `fetchedAt`) are re-seeded. Electron's page loads over `file://`, so its V8 code cache for the page scripts does not persist; only the preload's does. Covers still come from the network for both. Cold runs (everything fresh) are reported beside the gate.

Every run, of both engines, happens inside one headless `cage` session (Wayland for KarUI, cage's Xwayland for Electron), so no window reaches the desktop. Only the app's own process tree is measured, never cage or Xwayland (checked and logged for every run). `--visible` opts out. The numbers below are not comparable with Task 14's, which ran on the real desktop.

## Rules

- Noise threshold: 15 ms launch, 2 MB memory. A delta inside it is "no change".
- "Before" is the state of the code now in the tree, from the previous logged row: its "after" numbers if that lever was kept, its "before" numbers if it was reverted. Never an older row.
- If a lever gives less than 1/3 of its estimate, record that and move on. No second attempt or tuning loop past the variants the task lists.
- Keep the change if it helps either gated measure beyond noise and regresses neither beyond noise. Otherwise revert the code and commit only the log row, with the reason.
- Lever bench: `karui-bench ... --runs 6 --condition both --only karui --out results/2026-12-m1-linux-opt/<NN-name>`.

## Baseline (Task 17 fix round 1, commit 14e1d1e plus the fix, headless, 6 runs per engine per condition, all completed)

Machine: Ryzen 9 7900X3D, NVIDIA 620.85.02 (plus the AMD iGPU), Bazzite 45. Memory is PSS over the process tree. The machine was not idle: the owner's game and another session's soak test ran throughout (load average about 3), and it never fell under 1.5 in 20 minutes of waiting. Memory is stable run to run; launch times were tight in the logged run (KarUI warm 706-730 ms, Electron warm 496-528 ms), but an earlier run at load 5 had KarUI cold at 1216 ms, so treat launch with care and re-bench the baseline if a later lever's "before" looks off.

| Condition | KarUI launch (ms) | KarUI PSS (MB) | Electron launch (ms) | Electron PSS (MB) | Launch ratio | Memory ratio |
|---|---|---|---|---|---|---|
| Warm (gating) | 719.0 | 211.3 | 508.5 | 337.9 | 1.414 | 0.625 |
| Cold (reported) | 909.5 | 234.9 | 576.5 | 385.3 | 1.578 | 0.610 |

Warm verdict: NO-GO. Cold verdict: NO-GO.

IPC (1000 invokes of a 966 B object, 3 runs each, isolated dirs, headless): KarUI median 0.383 ms (p95 0.568 ms); Electron median 0.100 ms (p95 0.200 ms).

### Bars (from this baseline's Electron warm medians)

- Memory bar: 0.5 x 337.9 = **169.0 MB** (KarUI is at 211.3, so it must lose 42.3 MB).
- Launch bar: 1.05 x 508.5 = **533.9 ms** (KarUI is at 719.0, so it must lose 185.1 ms).

### Empty-renderer and no-renderer baselines (KarUI, `bench/empty`, PSS MB, headless)

| App | Cold | Warm |
|---|---|---|
| Empty page (renderer runtime on) | 129.5 | 106.3 |
| `--no-renderer` | 124.7 | 100.0 |

## Levers

| Task | Lever | Estimate | Warm launch (ms) | Δ | Warm PSS (MB) | Δ | Cold launch (ms) | Δ | Cold PSS (MB) | Δ | ≥ ⅓ estimate | Kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 18 | Native structured-clone IPC wire (v2), JS codec as fallback | -100 ms (1/3 = 33 ms) | 608.5 | -110.5 | 216.6 | +5.3 | 783.0 | -126.5 | 241.6 | +6.7 | yes (launch) | kept (controller ruling: launch is the binding gap) |
| 19 | Start the page's renderer while the window and GPU are created (`karui-cmd` forwarder prestarts, UI adopts) | -50 ms (1/3 = 17 ms) | 534.5 | -74.0 | 211.9 | -4.7 | 772.0 | -11.0 | 235.3 | -6.3 | yes (warm launch) | kept |
| 20 | Vulkan only, and load only the Vulkan driver GPUI chose (vendored `gpui_renderer_wgpu`, hint file + `VK_LOADER_DRIVERS_SELECT`) | -25 MB (1/3 = 8 MB) | 496.5 | -79.5 | 199.3 | -23.4 | 723.0 | -96.5 | 235.8 | -12.2 | yes (warm memory and launch) | kept |
| 21 | SpiderMonkey GC tuning on both runtimes: 1 MiB max nursery, no cached empty chunks, shrinking GC once a page has been quiet (1 s, backing off to 8 s) | -10 MB (1/3 = 3.3 MB) | 492.5 | -4.0 | 177.0 | -22.3 | 729.5 | +6.5 | 213.4 | -22.4 | yes (warm and cold memory) | kept (21a, 1 MiB; controller ruling) |
| 22 | glibc allocator: `mallopt(M_ARENA_MAX, 2)` first thing in `main`; one `malloc_trim(0)` on a `karui-trim` thread 500 ms after each quiet-timer firing | -6 MB (1/3 = 2 MB) | 512.5 | +20.0 (session drift; vs same-session control 504.0/515.5: +8.5/-3.0) | 149.5 | -27.5 (vs control -29.2) | 731.0 | +1.5 | 182.2 | -31.2 (vs control -30.9) | yes (warm and cold memory) | kept |
| 23 | Persisted wgpu pipeline cache in `<xdg cache>/karui/wgpu` (vendored hunk 3), measured with the driver shader caches off | -100 ms no-driver-cache warm (1/3 = 33 ms) | 513.0 (same-session control 509.0: +4.0) | +0.5 vs row 22 | 156.1 (control 154.7: +1.4) | +6.6 vs row 22 (session drift; vs control +1.4) | 761.0 (control 731.0: +30.0; two repeats: +11.5, -6.5) | +30.0 (three-pair mean +11.7) | 187.6 (control 184.2: +3.4; repeats +0.1, +0.4) | +5.4 vs row 22 (vs control +3.4) | yes: no-driver-cache warm -162 ms | kept |

Task 18 notes (numbers in the row are after review fix round 1; load average 3-6 throughout, the owner's other apps, so treat single numbers with care).

- Launch: warm -110.5 ms and cold -126.5 ms against the baseline, above the estimate (the 113 ms of JS encoding of HML's 369-game reply is gone).
- Memory, two references. Fix round 1 (the base64 string is created Latin1 instead of two-byte, one fewer full copy on serialize, decode appended in 48 KB chunks, the diagnostic tap thread no longer parses `sc`) took the lever from +4.5 MB to below the control. Against the baseline row: warm +5.3 MB, cold +6.7 MB (about 9 MB of that is drift since the baseline was taken). Against a same-session control (same tree, wire forced to the JS codec; warm 731.5 ms / 221.0 MB, cold 916.0 ms / 245.2 MB; load 4-5): warm -123 ms and -4.4 MB, cold -133 ms and -3.6 MB. Before the fix the first round measured warm 616.0 ms / 225.1 MB and cold 795.5 ms / 253.6 MB (+4.5 MB vs its control). The controller ruled KEEP in any case: launch is the binding gap.
- IPC (1000 invokes of a 966 B object, 3 runs, isolated, headless; before the fix round): median 0.383 ms before, 0.073-0.081 ms after (p95 0.132-0.134 ms), under Electron's 0.100 ms.
- Behaviour notes. DIVERGENCE FROM ELECTRON: an Error read from the native clone gets no own `stack` property; its `stack` comes from SpiderMonkey's inherited accessor with the same string, whereas V8 gives a deserialized Error an own `stack` (`hasOwnProperty('stack')` and `getOwnPropertyNames` differ; name, message and cause are identical). The JS codec defined an own `stack`, so v2 differs from v1 here. A Proxy is now refused like Electron (the JS codec cloned it as a plain object); check-wire covers it.
- Tests all passed: codec_suite (51-value corpus identical to the JS codec, plus the Proxy), electron_suite, karui-js, karui-renderer, headless_hml.

Task 19 notes (load average 3-5 throughout, the owner's other apps; the bench was never below the 1.5 threshold, as for earlier rows).

- Same-session control (same tree, prestarter forced off, `karui-cmd` forwarder still in place): warm 590.5 ms / 212.6 MB, cold 778.0 ms / 237.2 MB. Against it the lever gives warm -56.0 ms / -0.7 MB, cold -6.0 ms / -1.9 MB. Memory is inside the 2 MB noise either way. The warm launch gain is about the -50 estimate; cold launch is inside the 15 ms noise (cold start is dominated by cache misses, not by the GPU wait the prestart hides).
- Against the row 18 numbers (608.5 / 216.6 warm, 783.0 / 241.6 cold) the deltas in the row are larger in memory (-4.7, -6.3 MB) because that row drifted; the control above is the fair reference.
- Hand check (headless cage, isolated dirs, `KARUI_TRACE=1`): `cmd: CreateWindow`, then `prestart: wc=1 file://.../index.html`, then `cmd: LoadUrl`, so the renderer started while the window and GPU were being created. Tests: 5 new prestart tests plus the whole karui-host suite pass.

Task 19 review fix 1: a prestarted renderer's IPC is held by a per-page gate until the page is adopted (released after `did-start-loading`; dropped with a discarded prestart). Re-measured with the gate, same session as a fresh control (prestarter off; load 3-5): control warm 602.0 ms / 212.8 MB, cold 785.5 / 239.3; lever warm 560.5 and 571.5 ms / 212.7 MB, cold 756.0 and 763.5 / 236.1 and 237.9. Warm -30 to -41 ms vs control (the first measurement, without the gate, was -56 ms at lower load); still above 1/3 of the estimate; memory unchanged.

Task 20 notes (load average 4-9 throughout; same-session runs back to back, 6 runs each, headless cage, isolated dirs). The row's "before" is the lever fully off (`WGPU_BACKEND=vulkan,gl`: the original Vulkan+GL instance, same session): warm 576.0 ms / 222.7 MB, cold 819.5 ms / 248.0 MB.

| Variant | Warm launch (ms) | Warm PSS (MB) | Cold launch (ms) | Cold PSS (MB) |
|---|---|---|---|---|
| control: Vulkan+GL (`WGPU_BACKEND=vulkan,gl`) | 576.0 | 222.7 | 819.5 | 248.0 |
| 20a: Vulkan only | 543.0 | 210.6 | 728.5 | 235.7 |
| 20b: Vulkan only + `VK_LOADER_DRIVERS_SELECT='*nvidia*'` exported (hand pin) | 491.5 | 198.7 | 674.5 | 225.0 |
| 20: the shipped code (pin from the hint) | 496.5 | 199.3 | 723.0 | 235.8 |
| control 2: shipped code with `KARUI_GPU_UNPINNED=1` | 535.0 | 211.0 | 713.0 | 235.6 |

- Which adapter GPUI picks here: inside headless cage there is no compositor GPU, so it takes the NVIDIA one (`0x10de 0x2782 DiscreteGpu NVIDIA`). 20b pinned `*nvidia*`, the adapter GPUI actually uses, so it measures the saving and not a GPU switch. On the owner's desktop the compositor may be on the AMD iGPU; the hint records whatever was chosen, so the pin follows it. This was not measured on a real desktop.
- 20a - control: -33 ms / -12.1 MB warm, -91 ms / -12.3 MB cold (Mesa GL, EGL, NVIDIA EGL and gallium are no longer loaded). 20b - 20a: -51.5 ms / -11.9 MB warm, -54 ms / -10.7 MB cold, far above the 3 MB / 10 ms floor for keeping the pin. Maps (`results/.../20*/maps.txt`): the control loads libEGL, libgallium, libEGL_mesa and 8 NVIDIA EGL libraries; 20a still loads libLLVM, libvulkan_lvp and libvulkan_radeon; 20b loads only the NVIDIA GL/Vulkan libraries.
- Cold runs never have a hint, so the shipped cold row is 20a's: the cold gain over control is Vulkan-only, and over control 2 it is nothing (713 vs 723 ms, 235.6 vs 235.8 MB, inside noise). Warm: shipped vs control 2 is -38.5 ms / -11.7 MB, and vs the original control -79.5 ms / -23.4 MB (estimate -25 MB). The gap to the 169.0 MB bar is now 30.3 MB (warm 199.3); warm launch 496.5 is under the 533.9 ms bar.
- Hand checks (headless cage, isolated dirs): `--smoke` twice (second one pinned, maps show only libvulkan, no LLVM/radeon/lvp) both `js=2 frame=ok`; `VK_DRIVER_FILES=/nonexistent.json karui --smoke` prints the GPU message and exits 3; a stale hint naming Intel retries once and succeeds (hint rewritten to NVIDIA); the staged HML with the stale hint opens its window and keeps running after the `exec` retry. Tests: gpu_pin 8/8, whole karui-host suite (incl. smoke, no_gpu), karui-js 104 (incl. the new child-env test).

Task 21 notes (load average 4.7-5.3 throughout, the owner's other apps; the three runs were back to back in one session, 6 runs each, headless cage, isolated dirs). The row's "before" is the same-session control (tuning and quiet-timer hints both off): warm 502.5 ms / 192.6 MB, cold 748.0 ms / 228.0 MB.

| Variant | Warm launch (ms) | Warm PSS (MB) | Cold launch (ms) | Cold PSS (MB) |
|---|---|---|---|---|
| control (lever off) | 502.5 | 192.6 | 748.0 | 228.0 |
| 21a: 1 MiB nursery | 503.5 | 178.5 | 708.0 | 214.3 |
| 21b: 4 MiB nursery | 514.0 | 178.4 | 721.0 | 210.5 |

- Both variants give about -14 MB warm and -14 to -17 MB cold against the control, above the -10 MB estimate. Warm launch: 21a +1.0 ms, 21b +11.5 ms (inside the 15 ms noise); cold launch is faster (-40 and -27 ms, likely noise on a loaded machine, not claimed).
- Kept 21a (controller ruling, review round 1): its memory is tied with 21b (178.5 vs 178.4 MB, 0.1 MB, inside the 2 MB noise) and it costs 10.5 ms less warm launch, so the rule's "lower PSS" tiebreak is read as a tie and launch decides. The first pick (21b by the literal rule) is superseded.
- Warm launch 514.0 ms is under the 533.9 ms bar. Warm memory is 178.4 MB, 9.4 MB above the 169.0 MB bar.
- The quiet timer (`idle.rs`, armed from `Ui::drain`) and the `gcHint` hook (main runtime via `pump.js`, renderer via `renderer_setup.js`) are infrastructure Task 22 consumes after the shrinking GC; they stay even if the GC parameters are later reverted.

Task 21 review fix round 1 re-bench of 21a (same session, back to back, load 4.6-6.3, 6 runs each, headless cage, isolated dirs; the row above is these numbers against the Task 20 row, 496.5 ms / 199.3 MB warm, 723.0 ms / 235.8 MB cold):

| Variant | Warm launch (ms) | Warm PSS (MB) | Cold launch (ms) | Cold PSS (MB) |
|---|---|---|---|---|
| control (lever off) | 510.0 | 193.0 | 739.0 | 226.4 |
| 21a: 1 MiB nursery (shipped) | 492.5 | 177.0 | 729.5 | 213.4 |

Against the same-session control: warm -17.5 ms / -16.0 MB, cold -9.5 ms / -13.0 MB. The quiet timer now backs off (1 s, 2, 4, 8 s cap) for a page that draws again within three of its quiet periods after a hint, so a page updating about once a second gets no shrinking GC after every update; closed pages are forgotten.

Task 22 notes (load average 4.3-6.7 throughout, the owner's game and other apps; all runs back to back in one session, 6 runs each, headless cage, isolated dirs). The control is the Task 21 binary (lever off), copied before the change; the first two variants are env-only on that binary.

| Variant | Warm launch (ms) | Warm PSS (MB) | Cold launch (ms) | Cold PSS (MB) |
|---|---|---|---|---|
| control (lever off) | 504.0 | 178.7 | 736.0 | 212.8 |
| 22a: `MALLOC_ARENA_MAX=2` (env only) | 508.0 | 170.4 | 717.0 | 204.6 |
| 22b: `MALLOC_ARENA_MAX=4` (env only) | 503.5 | 174.6 | 725.5 | 208.0 |
| 22: shipped (`mallopt` arena cap 2 + trim after quiet) | 512.5 | 149.5 | 731.0 | 182.2 |
| control, second run (after the shipped run) | 515.5 | 178.7 | 736.0 | 213.1 |

- `ARENA_MAX` = 2: lower warm PSS than 4 (-4.2 MB) and its warm launch is 4.5 ms slower, far under the 15 ms limit. Env-only arena cap alone gave -8.3 MB warm / -8.2 MB cold (estimate was 6-10 MB).
- The trim adds a further ~21 MB warm and ~22 MB cold on top of the arena cap (170.4 to 149.5 warm). It runs once per quiet-timer tick, 500 ms after the GC hints, on its own thread.
- Against the same-session control: warm launch +8.5 ms (first control) / -3.0 ms (second), inside the 15 ms noise; warm memory -29.2 MB; cold launch -5.0 ms; cold memory -30.6 MB (-30.9 against the second control). Estimate was -6 MB; this is about 5x.
- Warm launch 512.5 ms is under the 533.9 ms bar. Warm memory 149.5 MB is 19.5 MB below the 169.0 MB bar.
- The cap is `mallopt`, not `MALLOC_ARENA_MAX`, so nothing is added to the environment of the processes HML launches. Both functions are `cfg(all(target_os = "linux", target_env = "gnu"))` and do nothing elsewhere; `libc` was already a unix dependency.
- Hand check: `--smoke` in headless cage with isolated dirs prints `smoke: js=2 frame=ok`, exit 0.


Task 23 notes (load average 4.4-6.9 throughout, the owner's game and other apps; control = the Task 22 code built without the host line that sets `GPUI_PIPELINE_CACHE_DIR`, so the renderer behaves as upstream; both binaries copied before benching; headless cage, isolated dirs, 6 runs each, back to back).

The lever's own condition (warm, `__GL_SHADER_DISK_CACHE=0 MESA_SHADER_CACHE_DISABLE=true`; the driver's cache is off, KarUI's survives between the warm-up and the runs):

| Variant | Warm launch (ms) | Warm PSS (MB) |
|---|---|---|
| 23a control, run 1 | 675.0 | 165.7 |
| 23b pipeline cache, run 1 | 513.0 | 165.0 |
| 23a control, run 2 | 687.0 | 166.4 |
| 23b pipeline cache, run 2 | 526.0 | 166.7 |

- No-driver-cache warm launch: -162 ms and -161 ms against the same-session control (estimate -100 ms), memory unchanged. With the driver cache off and no KarUI cache, launch is about 160 ms slower than normal; the pipeline cache gives all of it back.
- Normal rows (driver caches on), same session:

| Variant | Warm launch (ms) | Warm PSS (MB) | Cold launch (ms) | Cold PSS (MB) |
|---|---|---|---|---|
| control | 509.0 | 154.7 | 731.0 | 184.2 |
| 23 pipeline cache | 513.0 | 156.1 | 761.0 | 187.6 |
| control, cold repeat 2 | | | 736.0 | 188.3 |
| 23 pipeline cache, cold repeat 2 | | | 747.5 | 188.4 |
| control, cold repeat 3 | | | 739.5 | 187.5 |
| 23 pipeline cache, cold repeat 3 | | | 733.0 | 187.9 |

- Warm launch +4.0 ms and memory +1.4 MB: inside the 15 ms / 2 MB noise. Cold launch was +30 ms in the first pair, then +11.5 and -6.5 ms in two repeats (mean +11.7 ms, inside the noise); cold memory +3.4, +0.1, +0.4 MB. Every cold run builds the cache and writes it on a background thread after the first presented frame; the cold condition never reads it back (fresh cache dir each run).
- Warm memory is 154-156 MB here against 149.5 MB in the row 22 session; the same-session control shows that is session drift, not this lever.

## Task 24: the Linux gate after the optimisation pass (commit c19b6e6, headless cage with a private D-Bus, owner-approved run under load)

Full results: `docs/results/2026-12-m1-linux-opt.md`. Load average (1 min) 10.9 at the start, 5.7-12.6 during the bench (mean 9.8), 5.0-7.5 at the end; the owner's game running. Both engines were measured in the same session, interleaved, 6 runs per engine per condition, all completed, 0 JS errors. Bars are recomputed from this run's Electron warm medians.

| Condition | KarUI launch (ms) | KarUI PSS (MB) | Electron launch (ms) | Electron PSS (MB) | Launch ratio | Memory ratio |
|---|---|---|---|---|---|---|
| Warm (gating) | 554.5 | 146.5 | 694.5 | 343.5 | 0.798 | 0.427 |
| Cold (reported) | 787.0 | 180.1 | 704.5 | 390.9 | 1.117 | 0.461 |

Warm verdict: **GO** (memory bar 171.75 MB, launch bar 729.2 ms). Cold: NO-GO on launch only (47.3 ms over its bar). Against the baseline (719.0 ms / 211.3 MB warm, 909.5 / 234.9 cold): warm -164.5 ms / -64.8 MB, cold -122.5 ms / -54.8 MB. IPC median 0.122-0.134 ms (Electron 0.100). Task 15 (Windows) is next; Task 25 does not apply.

Caveats: Electron's warm launch was slow and noisy this session (641-871 ms; 508.5 ms in the baseline session), so the launch margin depends on load; KarUI's absolute warm launch (554.5 ms) is over the baseline-session bar of 533.9 ms. A first attempt of this gate with a relative `--out` gave warm 515.0 / 146.2 vs 552.0 / 345.7 (ratios 0.933 / 0.423, GO) but KarUI then wrote to the real `~/.cache/karui` (a relative `XDG_CACHE_HOME` is ignored by KarUI), so it is superseded; the same flaw affects the cold rows of Tasks 20-23 for KarUI (their warm rows are unaffected in kind). The bench should absolutise the paths it exports.
