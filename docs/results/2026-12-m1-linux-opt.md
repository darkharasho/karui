# M1 Linux spike gate after the optimisation pass

> **Load: owner-approved run under load; both engines measured in the same session, interleaved.** The 1-minute load average was 10.9 at the start, 5.7-12.6 during the bench (mean 9.8, 39 samples every 30 s), and 5.0-7.5 at the end (baselines). The owner's game and other apps were running throughout. The bench's usual rule (wait for load < 1.5) was waived by the owner for this run, and the machine never fell under 1.5 in the whole pass. Treat single numbers with care; the Electron launch spread in particular is wide (641-871 ms warm).

## Verdict

**Warm (gating): GO.** Memory 146.5 MB vs Electron 343.5 MB: raw ratio **0.427** (bar 0.5; bar value 171.75 MB; 25.3 MB under). Launch to first screen 554.5 ms vs 694.5 ms: raw ratio **0.798** (bar 1.05; bar value 729.2 ms; 174.7 ms under). 6 of 6 runs completed per engine per condition, 0 JS errors. Task 15 (Windows) is next.

**Cold (reported, not gating): NO-GO on launch only.** Memory 180.1 vs 390.9 MB (ratio 0.461, passes). Launch 787.0 vs 704.5 ms (raw ratio **1.117**, bar 1.05, 47.3 ms over).

How firm the warm launch pass is: the bars are recomputed from this run's own Electron medians, as ruled. But Electron's warm launch was unusually slow and noisy in this loaded session (694.5 ms; 508.5 ms in the baseline session; 552 ms in a first attempt of this same gate, below). KarUI's own warm launch (548-571 ms) was steady. An earlier attempt of this gate (below) gave a warm launch ratio of 0.933 at load 8-13, so the pass held in both, with the margin depending on how much the load slows Electron. KarUI's absolute warm launch, 554.5 ms, would fail the baseline-session bar of 533.9 ms; the launch row passes because both engines are measured in the same session. Task 25 does not apply (it applies only when memory fails; memory passes with a 25 MB margin).

| | KarUI warm | Electron warm | Ratio | Bar | KarUI cold | Electron cold | Ratio | Bar |
|---|---|---|---|---|---|---|---|---|
| Launch (ms) | 554.5 | 694.5 | 0.798 | 1.05 | 787.0 | 704.5 | 1.117 | 1.05 |
| Memory (PSS MB) | 146.5 | 343.5 | 0.427 | 0.50 | 180.1 | 390.9 | 0.461 | 0.50 |

## Conditions

```
owner-approved run under load; both engines measured in the same session, interleaved
start: 2026-12-21T07:41:25Z
 23:41:25 up 15:08,  1 user,  load average: 10.90, 12.16, 10.72
gpu driver: 620.85.02
commit: c19b6e6
os: Bazzite kernel 7.3.9-ogc1.1.fc45.x86_64
cpu: AMD Ryzen 9 7900X3D 12-Core Processor
ram: 30 GB
electron: v44.8.0
hml: 634a969 (gate pins 634a969)
note: --out and --warm-root are absolute; the first attempt used relative paths, which KarUI ignores as XDG_CACHE_HOME and so wrote to the real ~/.cache/karui (superseded, kept as 24-gate-relpath-superseded)
```

- HML commit under test: `634a969`. Electron 44.8.0. GPU driver NVIDIA 620.85.02. Bazzite 45, Ryzen 9 7900X3D, 30 GB RAM.
- Every run of both engines happens in one headless `cage` session on a private D-Bus; only the app's own process tree is measured (checked per run; never cage, Xwayland or the bus daemon). Nothing was shown on the owner's desktop.
- Kept XDG caches (warm = whole cache dir and whole userData persist after one discarded warm-up; only HML's data files are re-seeded). KarUI: `karui/gpu-adapter`, `karui/wgpu` (pipeline cache), `nvidia/GLCache`, `mesa_shader_cache`, `radv_builtin_shaders`. Electron: `fontconfig`, `mesa_shader_cache`, `nvidia`, `radv_builtin_shaders` (its Chromium GPU and code caches live in userData: `GPUCache`, `GPUPersistentCache`, `DawnGraphiteCache`, `Code Cache`, and the rest).
- Run order: the bench alternates the engines run by run (see the per-run table).

### An earlier attempt of this gate (superseded, kept locally)

The first full run used a relative `--out`. KarUI treats a relative `XDG_CACHE_HOME` as unset (the XDG spec says to ignore it), so that run's KarUI wrote its adapter hint and pipeline cache into the real home cache, not the isolated dir. Its warm numbers are therefore close to a correct warm run but its cold numbers are not cold. It is superseded by the run reported here (absolute paths; the real `~/.cache/karui` was not touched by this run, checked by file mtime). For the record, that attempt (load 6-13): warm KarUI 515.0 ms / 146.2 MB vs Electron 552.0 ms / 345.7 MB (ratios 0.933 and 0.423, GO); cold KarUI 777.0 / 175.7 vs Electron 621.0 / 385.3 (1.251, 0.456; not a valid cold for KarUI). See the open items.

## Bench report (`report.md`)

- OS: Bazzite 45
- CPU: AMD Ryzen 9 7900X3D 12-Core Processor (24 threads)
- RAM: 30.5 GB
- Runs per engine: 6
- Conditions: cold and warm
- Warm definition: the installed app's second launch (whole cache dir and whole userData persist after one discarded warm-up; HML's data files re-seeded)
- Display: headless cage session
- Tolerance: 0.05
- Memory kind: PSS
- KarUI binary size: 89.5 MB
- Electron install size: 283.5 MB

## Warm caches (gating)

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| completed runs | 6.0 | 6.0 | PASS |
| launch to first screen (ms) | 554.5 | 694.5 | PASS (raw ratio 0.798) |
| memory (MB) | 146.5 | 343.5 | PASS (raw ratio 0.427) |
| JS errors | 0.0 | 0.0 | — |
| scroll frame median (ms) | n/a | n/a | — |
| long frames | n/a | n/a | — |
| typing median (ms) | n/a | n/a | — |
| typing p95 (ms) | n/a | n/a | — |
| JSON round trip (ms) | n/a | n/a | — |
| sort with localeCompare (ms) | n/a | n/a | — |
| plain loop (ms) | n/a | n/a | — |

**Verdict (warm, gating): GO**

## Cold caches (reported, not gating)

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| completed runs | 6.0 | 6.0 | PASS |
| launch to first screen (ms) | 787.0 | 704.5 | FAIL (raw ratio 1.117) |
| memory (MB) | 180.1 | 390.9 | PASS (raw ratio 0.461) |
| JS errors | 0.0 | 0.0 | — |
| scroll frame median (ms) | n/a | n/a | — |
| long frames | n/a | n/a | — |
| typing median (ms) | n/a | n/a | — |
| typing p95 (ms) | n/a | n/a | — |
| JSON round trip (ms) | n/a | n/a | — |
| sort with localeCompare (ms) | n/a | n/a | — |
| plain loop (ms) | n/a | n/a | — |

Cold verdict (reported, not gating): NO-GO

## Runs

| Engine | Condition | Completed | Launch (ms) | Memory (MB) | JS errors |
|---|---|---|---|---|---|
| Karui | cold | yes | 1088 | 178.3 | 0 |
| Electron | cold | yes | 893 | 391.9 | 0 |
| Electron | cold | yes | 674 | 393.4 | 0 |
| Karui | cold | yes | 756 | 180.1 | 0 |
| Karui | cold | yes | 940 | 180.1 | 0 |
| Electron | cold | yes | 796 | 390.4 | 0 |
| Electron | cold | yes | 735 | 387.2 | 0 |
| Karui | cold | yes | 784 | 182.2 | 0 |
| Karui | cold | yes | 780 | 179.5 | 0 |
| Electron | cold | yes | 666 | 388.3 | 0 |
| Electron | cold | yes | 614 | 391.4 | 0 |
| Karui | cold | yes | 790 | 181.1 | 0 |
| Karui | warm | yes | 571 | 144.3 | 0 |
| Electron | warm | yes | 781 | 345.6 | 0 |
| Electron | warm | yes | 721 | 342.5 | 0 |
| Karui | warm | yes | 555 | 147.4 | 0 |
| Karui | warm | yes | 554 | 145.7 | 0 |
| Electron | warm | yes | 651 | 341.5 | 0 |
| Electron | warm | yes | 871 | 344.8 | 0 |
| Karui | warm | yes | 555 | 145.4 | 0 |
| Karui | warm | yes | 553 | 147.6 | 0 |
| Electron | warm | yes | 668 | 342.4 | 0 |
| Electron | warm | yes | 641 | 344.6 | 0 |
| Karui | warm | yes | 548 | 147.7 | 0 |

## Optimisation levers (Tasks 18-23)

Numbers are KarUI medians (6 runs, headless cage, isolated dirs) from `docs/notes/m1-optimisation-log.md`; "before" is the logged previous state of the tree. The logged deltas for 19, 20, 22 and 23 are against the same-session control where the log says so (controller ruling), and are given first. Noise threshold 15 ms / 2 MB. Each row was measured at its own load (1-minute load average, the owner's game and other apps running); nothing was benched under the 1.5 threshold.

| Task | Lever | Load (1 min) | Estimate (1/3) | Warm launch ms before -> after (Δ) | Warm PSS MB before -> after (Δ) | Cold launch ms before -> after (Δ) | Cold PSS MB before -> after (Δ) | ≥ 1/3 estimate | Kept |
|---|---|---|---|---|---|---|---|---|---|
| 18 | Native structured-clone IPC wire, JS codec fallback | 3-6 | -100 ms (33) | 719.0 -> 608.5 (-110.5) | 211.3 -> 216.6 (+5.3; vs same-session control -4.4) | 909.5 -> 783.0 (-126.5) | 234.9 -> 241.6 (+6.7; vs control -3.6) | yes (launch) | kept (controller: launch is the binding gap, despite the memory rule) |
| 19 | Renderer prestart during window/GPU creation | 3-5 | -50 ms (17) | 608.5 -> 534.5 (-74.0; vs control -30 to -56) | 216.6 -> 211.9 (-4.7; vs control -0.7) | 783.0 -> 772.0 (-11.0; vs control -6.0, noise) | 241.6 -> 235.3 (-6.3; vs control -1.9) | yes (warm launch) | kept |
| 20 | Vulkan only + load only the chosen Vulkan driver | 4-9 | -25 MB (8) | 576.0 (control) -> 496.5 (-79.5) | 222.7 (control) -> 199.3 (-23.4) | 819.5 (control) -> 723.0 (-96.5) | 248.0 (control) -> 235.8 (-12.2) | yes (warm memory and launch) | kept |
| 21 | SpiderMonkey GC: 1 MiB nursery, no cached empty chunks, shrinking GC when quiet | 4.6-6.3 | -10 MB (3.3) | 496.5 -> 492.5 (-4.0; vs control -17.5) | 199.3 -> 177.0 (-22.3; vs control -16.0) | 723.0 -> 729.5 (+6.5; vs control -9.5) | 235.8 -> 213.4 (-22.4; vs control -13.0) | yes (memory) | kept 21a (1 MiB) over 21b (4 MiB), controller ruling |
| 22 | glibc arena cap 2 + one `malloc_trim` after each quiet period | 4.3-6.7 | -6 MB (2) | 492.5 -> 512.5 (+20.0 session drift; vs control +8.5 / -3.0) | 177.0 -> 149.5 (-27.5; vs control -29.2) | 729.5 -> 731.0 (+1.5) | 213.4 -> 182.2 (-31.2; vs control -30.9) | yes (memory) | kept |
| 23 | Persisted wgpu pipeline cache | 4.4-6.9 | -100 ms with driver cache off (33) | 512.5 -> 513.0 (+0.5; vs control +4.0) | 149.5 -> 156.1 (+6.6 drift; vs control +1.4) | 731.0 -> 761.0 (+30.0; repeats +11.5 / -6.5; mean +11.7) | 182.2 -> 187.6 (+5.4; vs control +3.4) | yes: no-driver-cache warm -162 ms | kept |

Variants (Tasks 20, 21, 22, 23), warm launch ms / warm PSS MB / cold launch ms / cold PSS MB:

| Task | Variant | Numbers |
|---|---|---|
| 20 | control Vulkan+GL | 576.0 / 222.7 / 819.5 / 248.0 |
| 20 | 20a Vulkan only | 543.0 / 210.6 / 728.5 / 235.7 |
| 20 | 20b Vulkan only + hand-pinned `*nvidia*` | 491.5 / 198.7 / 674.5 / 225.0 |
| 20 | shipped (pin from hint) | 496.5 / 199.3 / 723.0 / 235.8 |
| 20 | control 2 (`KARUI_GPU_UNPINNED=1`) | 535.0 / 211.0 / 713.0 / 235.6 |
| 21 | control | 502.5 / 192.6 / 748.0 / 228.0 (re-bench of 21a: control 510.0 / 193.0 / 739.0 / 226.4) |
| 21 | 21a 1 MiB nursery (shipped) | 503.5 / 178.5 / 708.0 / 214.3 (re-bench 492.5 / 177.0 / 729.5 / 213.4) |
| 21 | 21b 4 MiB nursery | 514.0 / 178.4 / 721.0 / 210.5 |
| 22 | control | 504.0 / 178.7 / 736.0 / 212.8 (second run 515.5 / 178.7 / 736.0 / 213.1) |
| 22 | 22a `MALLOC_ARENA_MAX=2` (env) | 508.0 / 170.4 / 717.0 / 204.6 |
| 22 | 22b `MALLOC_ARENA_MAX=4` (env) | 503.5 / 174.6 / 725.5 / 208.0 |
| 22 | shipped (mallopt 2 + trim) | 512.5 / 149.5 / 731.0 / 182.2 |
| 23 | no-driver-cache warm, control (runs 1, 2) | 675.0 / 165.7, 687.0 / 166.4 |
| 23 | no-driver-cache warm, pipeline cache (runs 1, 2) | 513.0 / 165.0, 526.0 / 166.7 |
| 23 | normal, control | 509.0 / 154.7 / 731.0 / 184.2 |
| 23 | normal, pipeline cache | 513.0 / 156.1 / 761.0 / 187.6 |

Total, baseline (Task 17 fix round 1, commit 14e1d1e, load about 3) vs this gate (commit c19b6e6, load 5.7-12.6, mean 9.8):

| | Warm launch ms | Warm PSS MB | Cold launch ms | Cold PSS MB |
|---|---|---|---|---|
| Baseline | 719.0 | 211.3 | 909.5 | 234.9 |
| This gate | 554.5 | 146.5 | 787.0 | 180.1 |
| Δ | -164.5 | -64.8 | -122.5 | -54.8 |

The lever deltas do not add up to the total: the rows were measured at different loads and sessions (the log's controls exist for that). The total is the only like-for-like before/after, and even it was taken at a different load.

Bars (recomputed from this run's Electron warm medians, as ruled) and distance:

| Gated row | KarUI | Electron | Bar | Distance | Raw ratio |
|---|---|---|---|---|---|
| Warm memory (≤ 0.5 x Electron) | 146.5 MB | 343.5 MB | 171.75 MB | 25.3 MB under | 0.427 |
| Warm launch (≤ 1.05 x Electron) | 554.5 ms | 694.5 ms | 729.2 ms | 174.7 ms under | 0.798 |
| Cold memory (reported) | 180.1 MB | 390.9 MB | 195.5 MB | 15.4 MB under | 0.461 |
| Cold launch (reported) | 787.0 ms | 704.5 ms | 739.7 ms | 47.3 ms OVER | 1.117 |

For reference, the baseline-session bars (169.0 MB, 533.9 ms) are not the bars here: Electron's warm launch in this loaded session (694.5 ms) is far above that session's 508.5 ms. KarUI's 554.5 ms would sit 20.6 ms over 533.9.

## IPC (1000 invokes of a 966 B object, isolated dirs, headless cage + private bus, 3 runs per engine; load 9-13)

| Run | KarUI median / p95 (ms) | Electron median / p95 (ms) |
|---|---|---|
| 1 | 0.134 / 0.266 | 0.100 / 0.400 |
| 2 | 0.122 / 0.279 | 0.100 / 0.300 |
| 3 | 0.124 / 0.244 | 0.100 / 0.500 |

Baseline (Task 17): KarUI 0.383 ms median, Electron 0.100 ms. Task 18 measured 0.073-0.081 ms at lower load; under today's load KarUI's median is about 1.2-1.3x Electron's, its p95 is lower than Electron's. Electron's figures are quantised to 0.1 ms by its timer. IPC does not gate.

## Empty-renderer and no-renderer baselines (KarUI `bench/empty`, PSS MB, headless; load 5-8)

| App | Cold | Warm |
|---|---|---|
| Empty page (renderer runtime on) | 123.2 | 88.1 |
| `--no-renderer` | 116.7 | 80.9 |

(Task 17 baseline: 129.5 / 106.3 and 124.7 / 100.0. `bench/empty` has no `karui-styles.json`, so the page draws unstyled; the run prints that notice.)

## Known open items (not fixed here)

- **Interactive memory not measured on KarUI.** The scroll and typing rows are n/a for both engines; there is no scriptable native scroll yet, so memory under scrolling and typing is unmeasured. The gate rows measure launch to the first grid screen and memory at that point.
- **Task 22's trim runs only after render-quiet.** The 27-31 MB it gives back arrives after the page has been quiet for the timer (1 s, backing off to 8 s). A page that never goes quiet keeps the pre-trim footprint (about 177 MB warm after Task 21), which would be over this run's 171.75 MB memory bar. The gate page does go quiet, so the measurement includes the trim.
- **Task 18 behaviour notes.** An `Error` read from the native clone has no own `stack` property (SpiderMonkey's inherited accessor gives the same string; V8 gives an own property), so `hasOwnProperty('stack')` and `getOwnPropertyNames` differ from Electron. A Proxy is now refused like Electron (the earlier JS codec cloned it as a plain object).
- **K1 spec deviation.** The IPC wire is SpiderMonkey's structured clone, not the M3 codec. Behaviour is the same (51-value corpus identical to the JS codec).
- **Relative cache paths (found during this run).** The bench passes `--out`-derived paths as `XDG_CACHE_HOME`; with a relative `--out` KarUI ignores them and uses `~/.cache`. The lever bench command in the plan uses a relative `--out`, so KarUI's runs from Task 20 on (the adapter hint, and from Task 23 the pipeline cache) read and wrote the owner's real `~/.cache/karui`: the "cold" rows of Tasks 20-23 were not fully cold for KarUI, and Task 23's remark that the cold condition never reads the cache back does not hold for those runs. Warm rows are unaffected in kind (a warm cache existed either way). The fix is to make the bench absolutise the paths it exports; not done here. This gate's reported run used absolute paths. The files from earlier runs are still in the real `~/.cache/karui` (`gpu-adapter`, `wgpu/`), untouched by me.
- Cold launch is the one reported row that fails (1.117). Cold is not gating by ruling.
- Hardware caveat: inside headless cage there is no compositor GPU, so GPUI picked the NVIDIA adapter; on the owner's desktop the compositor may use the AMD iGPU and the pin follows it. Not measured on a real desktop.
