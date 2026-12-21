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
| 18 | Native structured-clone IPC wire (v2), JS codec as fallback | -100 ms (1/3 = 33 ms) | 616.0 | -103.0 | 225.1 | +13.8 | 795.5 | -114.0 | 253.6 | +18.7 | yes (launch) | kept (controller ruling: launch is the binding gap) |

Task 18 notes. Load average 3-5 throughout (the owner's other apps), so treat single numbers with care.

- Launch: warm -103 ms and cold -114 ms against the baseline, about the estimate (the 113 ms of JS encoding of HML's 369-game reply is gone). The second bench run of the same build agreed: warm 632.0 / 224.8 MB, cold 804.0 / 249.6 MB (all 6 runs completed each time).
- Memory, two references. Against the baseline row: warm +13.8 MB, cold +18.7 MB (load 3-5). Against a same-session control (same tree, wire forced to the JS codec, load 2.8-4.8; warm 733.5 ms / 220.3 MB, cold 937.5 ms / 245.1 MB): warm about -109 ms and +4.5 MB, cold about -134 ms and +4.5 MB. About 9 MB of the baseline gap is drift since the baseline was taken. Both are beyond the 2 MB noise threshold, so the rule alone would revert, but the controller ruled KEEP: launch is the binding gap (-185 ms needed) and this closes about 105 ms for about 4.5 MB; the GC and allocator levers next attack memory. The +4.5 MB is probably the clone buffer and base64 copies held by the allocator (a guess, not investigated).
- IPC (1000 invokes of a 966 B object, 3 runs, isolated, headless): median 0.383 ms before, 0.078 / 0.081 / 0.073 ms after (p95 0.132-0.134 ms), now under Electron's 0.100 ms.
- Behaviour notes: an Error read from the native clone has no own `stack` property (SpiderMonkey's inherited accessor returns the same string; name, message and cause are identical), where the JS codec defined an own non-enumerable one. A Proxy is now refused like Electron (the JS codec cloned it as a plain object).
- Tests all passed: codec_suite (51-value corpus identical to the JS codec), electron_suite, karui-js, karui-renderer, headless_hml.
