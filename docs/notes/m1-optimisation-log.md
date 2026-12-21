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
