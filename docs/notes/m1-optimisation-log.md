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
