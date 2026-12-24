# M1 spike results: Windows on a real GPU

> **Measured on a real GPU.** Titan, a self-hosted Acemagic X3 mini PC (AMD Ryzen 7 255, Radeon 780M iGPU, driver 32.0.22029.9039), Windows 11 Pro build 26200. This replaces the WARP run ([Windows results](2026-12-m1-windows.md)) as the Windows gate number (ruling C32).

> **Three Linux levers are still missing here** (Vulkan pin, glibc allocator cap and trim, wgpu pipeline cache). These are KarUI numbers without them.

CI run: <https://github.com/darkharasho/karui/actions/runs/51528641212> (workflow `bench-gpu.yml`, job `bench (Titan, Radeon 780M)`, KarUI commit `30e3353`). Binaries built on `windows-latest`; HML staged and benched on Titan.

## Setup

- HML commit `634a969` for both engines, Electron 44.8.0. Same bench, fixture and flags as the WARP run: 6 runs per engine, cold and warm, `--visible` on Titan's signed-in desktop, isolated `APPDATA`/`LOCALAPPDATA`.
- Memory kind: private bytes of the app's process tree. Compare ratios, not MB, with Linux (PSS).
- Titan has no physical monitor attached; the desktop is on a virtual display driver, rendering on the 780M.

## Verdict

**Warm (gating): GO.**

| Measure | KarUI | Electron | Ratio (bar) | Result |
|---|---|---|---|---|
| launch to first screen (ms) | 674.0 | 687.5 | 0.980 (≤ 1.05) | PASS |
| memory (MB) | 155.6 | 407.3 | 0.382 (≤ 0.50) | PASS |

6 of 6 runs completed per engine, 0 JS errors. **Cold (reported only):** launch 659.0 vs 673.0 ms (0.979), memory 156.1 vs 418.9 MB (0.373), GO.

## Notes

- **The WARP run was misleading in both directions.** On a real GPU Electron's private bytes more than double (174.0 → 407.3 MB; its GPU process holds driver-side memory), and KarUI's also rise (105.1 → 155.6 MB). Net effect: the ratio moves from 0.604 (fail) to 0.382 (pass).
- **The launch margin is thin.** KarUI is 2% faster raw, within run-to-run spread (KarUI warm 640–692 ms, Electron 673–699 ms). Launch passes, but it is roughly level with Electron, as on a quiet Linux machine.
- **First cold run of each engine was an outlier** (KarUI 1857 ms, Electron 8005 ms): first launch of freshly downloaded binaries, likely Defender scanning. Medians absorb it; memory unaffected.
- Runner prerequisites found on the way: Git's `bin` dir on PATH (bash), and Developer Mode so the non-elevated runner can create the stage's `node_modules` symlink (os error 1314 otherwise). The bench job reports success even when the gate is INCOMPLETE; read `report.md`.

## Bench report (`report.md`)

- OS: Windows 11 (26200)
- CPU: AMD Ryzen 7 255 w/ Radeon 780M Graphics (16 threads)
- RAM: 15.3 GB
- Runs per engine: 6
- Conditions: cold and warm
- Warm definition: the installed app's second launch (whole cache dir and whole userData persist after one discarded warm-up; HML's data files re-seeded)
- Display: visible desktop
- Tolerance: 0.05
- Memory kind: private bytes
- KarUI binary size: 52.2 MB
- Electron install size: 368.4 MB

## Warm caches (gating)

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| completed runs | 6.0 | 6.0 | PASS |
| launch to first screen (ms) | 674.0 | 687.5 | PASS (raw ratio 0.980) |
| memory (MB) | 155.6 | 407.3 | PASS (raw ratio 0.382) |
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
| launch to first screen (ms) | 659.0 | 673.0 | PASS (raw ratio 0.979) |
| memory (MB) | 156.1 | 418.9 | PASS (raw ratio 0.373) |
| JS errors | 0.0 | 0.0 | — |
| scroll frame median (ms) | n/a | n/a | — |
| long frames | n/a | n/a | — |
| typing median (ms) | n/a | n/a | — |
| typing p95 (ms) | n/a | n/a | — |
| JSON round trip (ms) | n/a | n/a | — |
| sort with localeCompare (ms) | n/a | n/a | — |
| plain loop (ms) | n/a | n/a | — |

Cold verdict (reported, not gating): GO

## Runs

| Engine | Condition | Completed | Launch (ms) | Memory (MB) | JS errors |
|---|---|---|---|---|---|
| Karui | cold | yes | 1857 | 175.8 | 0 |
| Electron | cold | yes | 8005 | 432.4 | 0 |
| Electron | cold | yes | 676 | 412.2 | 0 |
| Karui | cold | yes | 657 | 155.4 | 0 |
| Karui | cold | yes | 663 | 154.7 | 0 |
| Electron | cold | yes | 677 | 420.9 | 0 |
| Electron | cold | yes | 664 | 417.8 | 0 |
| Karui | cold | yes | 657 | 156.3 | 0 |
| Karui | cold | yes | 650 | 155.8 | 0 |
| Electron | cold | yes | 670 | 420.0 | 0 |
| Electron | cold | yes | 660 | 415.1 | 0 |
| Karui | cold | yes | 661 | 156.7 | 0 |
| Karui | warm | yes | 673 | 155.2 | 0 |
| Electron | warm | yes | 691 | 409.4 | 0 |
| Electron | warm | yes | 673 | 401.3 | 0 |
| Karui | warm | yes | 675 | 156.6 | 0 |
| Karui | warm | yes | 661 | 155.6 | 0 |
| Electron | warm | yes | 686 | 405.3 | 0 |
| Electron | warm | yes | 683 | 403.5 | 0 |
| Karui | warm | yes | 676 | 156.4 | 0 |
| Karui | warm | yes | 640 | 155.6 | 0 |
| Electron | warm | yes | 699 | 413.4 | 0 |
| Electron | warm | yes | 689 | 414.5 | 0 |
| Karui | warm | yes | 692 | 155.5 | 0 |
