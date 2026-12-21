# M1 optimisation log

Running record of the Linux optimisation pass (Tasks 17-24) after the spike gate came back NO-GO. Task 17 fixed the bench (warm and cold runs, isolated measure-only, first-screen race) and recorded the baseline below. Each lever task appends one row to the lever table.

The gate is evaluated on warm runs (how users launch: each engine's own GPU and shader caches, and Electron's V8 code cache, persisted across runs after one discarded warm-up; covers still come from the network for both). Cold runs are reported beside it.

## Rules

- Noise threshold: 15 ms launch, 2 MB memory. A delta inside it is "no change".
- "Before" is the state of the code now in the tree, from the previous logged row: its "after" numbers if that lever was kept, its "before" numbers if it was reverted. Never an older row.
- If a lever gives less than 1/3 of its estimate, record that and move on. No second attempt or tuning loop past the variants the task lists.
- Keep the change if it helps either gated measure beyond noise and regresses neither beyond noise. Otherwise revert the code and commit only the log row, with the reason.
- Lever bench: `karui-bench ... --runs 6 --condition both --only karui --out results/2026-12-m1-linux-opt/<NN-name>`.

## Baseline (Task 17, commit 4086349 plus the bench changes, 6 runs per engine per condition, all completed)

Machine: Ryzen 9 7900X3D, NVIDIA 620.85.02 (plus the AMD iGPU), Bazzite 45, load average 1.15 at start. Memory is PSS over the process tree.

| Condition | KarUI launch (ms) | KarUI PSS (MB) | Electron launch (ms) | Electron PSS (MB) | Launch ratio | Memory ratio |
|---|---|---|---|---|---|---|
| Warm (gating) | 700.5 | 238.9 | 619.5 | 407.7 | 1.131 | 0.586 |
| Cold (reported) | 915.5 | 255.9 | 633.5 | 394.6 | 1.445 | 0.648 |

Warm verdict: NO-GO. Cold verdict: NO-GO. The cold KarUI medians are within 2% of Task 14 (902 ms / 260.8 MB).

IPC (1000 invokes of a 966 B object, 3 runs each, isolated dirs): KarUI median 0.358 ms (p95 0.544 ms); Electron median 0.100 ms (p95 0.200 ms).

### Bars (from this baseline's Electron warm medians)

These replace the 189 MB / 539 ms estimates.

- Memory bar: 0.5 x 407.7 = **203.9 MB** (KarUI is at 238.9, so it must lose 35.0 MB).
- Launch bar: 1.05 x 619.5 = **650.5 ms** (KarUI is at 700.5, so it must lose 50.0 ms).

### Empty-renderer and no-renderer baselines (KarUI, `bench/empty`, memory_mb PSS)

| App | Cold | Warm |
|---|---|---|
| Empty page (renderer runtime on) | 143.1 | 112.8 |
| `--no-renderer` | 138.5 | 106.9 |

Warm cache dirs: after the baseline, the engines wrote only `nvidia`, `mesa_shader_cache` and `radv_builtin_shaders` under `XDG_CACHE_HOME` that belong to the keep list, plus Electron's `fontconfig`, which is pruned. KarUI has not written a `karui` cache dir yet. The keep list is unchanged.

## Levers

| Task | Lever | Estimate | Warm launch (ms) | Δ | Warm PSS (MB) | Δ | Cold launch (ms) | Δ | Cold PSS (MB) | Δ | ≥ ⅓ estimate | Kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
