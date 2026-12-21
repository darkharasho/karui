# M1 spike results: Windows

> **Measured on WARP/SwiftShader (no GPU).** GitHub's `windows-latest` runner has no GPU. GPUI ran on Windows' software renderer (WARP, the Basic Render Driver), and Electron on its own software path (SwiftShader/WARP). Spec §3 says KarUI v1 requires a GPU, so this is a setup v1 doesn't support. Treat these numbers as a proxy, not as what users will see.

> **Three Linux levers are missing here.** Vulkan-only with one driver loaded, the glibc allocator cap and trim, and the wgpu pipeline cache are Linux-only (on Windows GPUI draws with its own Direct3D 11 renderer, not wgpu, and there is no glibc). On Linux the first two saved about 23 MB and 29 MB of warm memory against same-session controls; the pipeline cache saved no memory. The other levers (native IPC wire, renderer prestart, SpiderMonkey GC tuning) are in this build.

CI run: <https://github.com/darkharasho/karui/actions/runs/50784160731> (job `bench-windows`, KarUI commit `8ce99e8`).

## Setup

- OS: Windows build 10.0.26100 (the GitHub `windows-latest` image). The bench prints this as "Windows 11 (26100)".
- CPU: Intel Xeon Platinum 8573C (4 threads). RAM: 16.0 GB. GitHub runners vary: an earlier run of the same job got an AMD EPYC 9V45. Ratios compare engines within one run; absolute times are not comparable between runs.
- GPU: none (WARP, see above).
- Memory kind: private bytes of the app's own process tree. This is not the same measure as Linux's PSS, so don't compare MB across the two platforms; compare the ratios.
- HML commit `634a969` for both engines. Electron 44.8.0 (HML's lockfile at that commit).
- Install sizes: KarUI binary 52.4 MB, Electron 368.4 MB.
- The runs use the CI VM's own desktop (`--visible`), with isolated `APPDATA`, `LOCALAPPDATA` and XDG dirs.
- Warm means the installed app's second launch, the same definition as Linux. The gate is judged on warm runs; cold runs are reported beside it.

## Verdict

**Warm (gating): NO-GO on memory.**

- Memory 105.1 vs 174.0 MB: ratio **0.604** (bar 0.50). The bar is 87.0 MB, so KarUI is 18.1 MB over.
- Launch 686.0 vs 762.0 ms: raw ratio **0.900** (bar 1.05; the 5% tolerance was applied, but the raw ratio passes without it).
- 6 of 6 runs completed per engine, 0 JS errors.

**Cold (reported only):** memory ratio 0.594 fails, launch raw ratio 0.881 passes.

## Bench report (`report.md`)

- OS: Windows 11 (26100)
- CPU: INTEL(R) XEON(R) PLATINUM 8573C (4 threads)
- RAM: 16.0 GB
- Runs per engine: 6
- Conditions: cold and warm
- Warm definition: the installed app's second launch (whole cache dir and whole userData persist after one discarded warm-up; HML's data files re-seeded)
- Display: visible desktop
- Tolerance: 0.05
- Memory kind: private bytes
- KarUI binary size: 52.4 MB
- Electron install size: 368.4 MB

### Warm caches (gating)

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| completed runs | 6.0 | 6.0 | PASS |
| launch to first screen (ms) | 686.0 | 762.0 | PASS (raw ratio 0.900) |
| memory (MB) | 105.1 | 174.0 | FAIL (raw ratio 0.604) |
| JS errors | 0.0 | 0.0 | — |
| scroll frame median (ms) | n/a | n/a | — |
| long frames | n/a | n/a | — |
| typing median (ms) | n/a | n/a | — |
| typing p95 (ms) | n/a | n/a | — |
| JSON round trip (ms) | n/a | n/a | — |
| sort with localeCompare (ms) | n/a | n/a | — |
| plain loop (ms) | n/a | n/a | — |

**Verdict (warm, gating): NO-GO**

### Cold caches (reported, not gating)

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| completed runs | 6.0 | 6.0 | PASS |
| launch to first screen (ms) | 700.5 | 795.5 | PASS (raw ratio 0.881) |
| memory (MB) | 104.3 | 175.7 | FAIL (raw ratio 0.594) |
| JS errors | 0.0 | 0.0 | — |
| scroll frame median (ms) | n/a | n/a | — |
| long frames | n/a | n/a | — |
| typing median (ms) | n/a | n/a | — |
| typing p95 (ms) | n/a | n/a | — |
| JSON round trip (ms) | n/a | n/a | — |
| sort with localeCompare (ms) | n/a | n/a | — |
| plain loop (ms) | n/a | n/a | — |

Cold verdict (reported, not gating): NO-GO

### Runs

| Engine | Condition | Completed | Launch (ms) | Memory (MB) | JS errors |
|---|---|---|---|---|---|
| Karui | cold | yes | 795 | 103.3 | 0 |
| Electron | cold | yes | 912 | 178.9 | 0 |
| Electron | cold | yes | 776 | 174.8 | 0 |
| Karui | cold | yes | 717 | 103.9 | 0 |
| Karui | cold | yes | 686 | 104.7 | 0 |
| Electron | cold | yes | 803 | 173.5 | 0 |
| Electron | cold | yes | 814 | 174.8 | 0 |
| Karui | cold | yes | 686 | 105.2 | 0 |
| Karui | cold | yes | 701 | 103.4 | 0 |
| Electron | cold | yes | 784 | 176.7 | 0 |
| Electron | cold | yes | 788 | 177.1 | 0 |
| Karui | cold | yes | 700 | 105.2 | 0 |
| Karui | warm | yes | 687 | 105.2 | 0 |
| Electron | warm | yes | 758 | 175.2 | 0 |
| Electron | warm | yes | 762 | 172.6 | 0 |
| Karui | warm | yes | 675 | 104.9 | 0 |
| Karui | warm | yes | 698 | 103.9 | 0 |
| Electron | warm | yes | 762 | 172.8 | 0 |
| Electron | warm | yes | 762 | 177.2 | 0 |
| Karui | warm | yes | 682 | 105.4 | 0 |
| Karui | warm | yes | 691 | 105.0 | 0 |
| Electron | warm | yes | 759 | 172.9 | 0 |
| Electron | warm | yes | 763 | 175.9 | 0 |
| Karui | warm | yes | 685 | 105.5 | 0 |

The numbers are steady: KarUI's warm memory sits at 103.9-105.5 MB and Electron's at 172.6-177.2 MB across runs, so the memory fail is not noise.

## IPC round trip

1000 invokes of a 966 B object, 3 runs per engine. IPC does not gate. Electron's timer rounds to 0.1 ms.

| Run | KarUI median / p95 (ms) | Electron median / p95 (ms) |
|---|---|---|
| 1 | 0.261 / 0.360 | 0.200 / 0.300 |
| 2 | 0.275 / 0.445 | 0.200 / 0.300 |
| 3 | 0.262 / 0.417 | 0.200 / 0.300 |

KarUI's median is about 1.3x Electron's on this VM.

## Renderer runtime cost

KarUI's empty app (`bench/empty`) with and without the page's renderer runtime, private bytes MB, medians of 3 runs:

| App | Cold | Warm |
|---|---|---|
| Empty page (renderer runtime on) | 35.3 | 35.4 |
| `--no-renderer` | 22.8 | 22.7 |
| **Difference: renderer runtime** | **12.5** | **12.7** |

Raw rows: empty page cold 35.3, 36.1, 35.2 and warm 35.4, 35.5, 35.3; no renderer cold 22.7, 22.8, 23.0 and warm 22.5, 22.7, 23.0. The renderer runtime costs about 12-13 MB here against 6-7 MB on Linux (different memory measure, and software rendering). The `karui-ipc cold: memory_mb=0.0` row in `baselines.txt` is meaningless: that app exits before the reading is taken.

## Style approximations

The style table is built from HML's source at build time, so it is the same on both platforms. The list is in the [Linux results](2026-12-m1-linux.md#style-approximations).

## Screenshots

None from Windows: the CI VM has no GPU and its desktop isn't captured. The Linux screenshots show the same screen.

## Found on the way

- **Stale single-instance lock after a crash (product bug).** After a hard kill, KarUI leaves `RustronSingleton` in userData (on Windows, a file holding a loopback port). The next launch tries to connect to the dead port, and that takes about 2 s on Windows before it fails. A clean exit removes the file. The bench now drops the file from the warm carry-over; the product fix is for M2.
- The headless HML tests now isolate `APPDATA`/`LOCALAPPDATA` (on Windows they had shared the runner's real `%APPDATA%\hml`).
