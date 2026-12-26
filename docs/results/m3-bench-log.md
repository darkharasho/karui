# M3 bench log

Every M3 bench result, one dated section per run. Plan:
[2026-12-26-karui-m3-speed.md](../superpowers/plans/2026-12-26-karui-m3-speed.md). M2's numbers:
[m2.md](m2.md).

## 2026-12-26: A0 baseline (before any speed work)

KarUI `60e0a2f` (M2's renderer plus M3's frame profile, fair Electron typing and speed gate), HML
`c6b247d`, Electron 44.8.0.

### Linux

**Conditions.** Bazzite 45, Ryzen 9 7900X3D (24 threads), 30.5 GB. Headless cage session with a
private D-Bus and a virtual keyboard. `BENCH_LINUX a0` without `--baseline`: 6 warm runs per engine,
interleaved, `nice -n 19 taskset -c 0-3` (both engines inherit the pinning; CPUs 0-3 are on the
96 MB L3 die). Load average during the run 0.79-1.41 (mean 1.14).

6 of 6 runs completed on both engines, no `interactiveFail`, no re-takes, 0 partial runs, 60 scroll
and 7 typing samples in every run, every window active. Baseline file:
[bench/baselines/m3-a0-linux.json](../../bench/baselines/m3-a0-linux.json).

| Measure | A0 KarUI | A0 Electron | Speed gate | M2 KarUI | M2 Electron |
|---|---|---|---|---|---|
| launch to first screen (ms) | 484.5 | 473.0 | PASS 1.024 | 490.5 | 497.0 |
| memory (MB, PSS) | 166.8 | 351.5 | PASS 0.474 | 155.6 | 345.1 |
| JS errors | 0 | 0 | - | 0 | 0 |
| scroll frame median (ms) | 16.0 | 16.7 | PASS (bar 16.7) | 16.0 | 16.7 |
| long frames (> 25 ms, of 360) | 1 | 0 | PASS (bar 5) | 4 | 1 |
| typing median (ms) | 31.2 | 11.0 | **FAIL** (bar 11.0) | 37.4 | 10.8 |
| typing p95 (ms) | 41.5 | 32.7 | **FAIL** (bar 40.9) | 54.5 | 32.8 |

Verdict: **NO-GO**, on the two typing rows only. M2's table is from `68194a3`, before blur (which
added about 5 MB of KarUI memory), at load 3.2-5.6, and with the old Electron typing sample (a
synthetic `input` event).

**Half-gap lines** (`A0 - (A0 - bar) / 2`, rows that miss at A0). The A0 line is the one the gate
uses. The M2 line takes M2's KarUI number against the same A0 bar.

| Row | From A0 | From M2 |
|---|---|---|
| typing median (ms) | 21.1 | 24.2 |
| typing p95 (ms) | 41.2 | 47.7 |

#### Idle CPU with one `animate-pulse` dot

`karui-bench --idle-cpu` on `target/stage-pulse`: 3 runs, 20 s window, 15 s after launch.

| Run condition | CPU (% of one core), 3 runs | Median | Load average |
|---|---|---|---|
| Unpinned (**A0, matches M2**) | 88.5, 89.7, 88.7 | **88.7** (FAIL, bar 5) | 1.3-1.6 |
| `nice -n 19 taskset -c 0-3` | 66.6, 66.5, 66.2 | 66.5 (FAIL, bar 5) | 0.95-1.84 |
| M2 (`f157543`, unpinned as far as recorded) | 97.1, 97.1, 97.4 | 97.1 | 2.9-4.1 |

The pinning changes the number by 22 points, so **later idle runs must be unpinned to compare with
A0** (`--baseline-pct 88.7`; half-gap line 46.9, or 51.0 from M2's 97.1). The likely reason is the
larger L3 of the die that CPUs 0-3 are on; that was not tested.

Other differences from M2's method: the CPU is now summed over the process tree (one process here,
so the same thing); each run gets fresh caches; the app is launched with `--bench-report`; there are
no interleaved plain-stage runs (the mode refuses a stage without the dot, so M2's 0.0% fully idle
figure was not re-measured); load was lower.

#### Frame profile (KarUI, medians per frame)

| Part | Scroll frames | Typing frames |
|---|---|---|
| frames (6 runs) | 361 | 177 |
| walk (ms) | 0.52 | 0.47 |
| style (ms) | 1.32 | 1.30 |
| build (ms) | 3.34 | 3.31 |
| layout (ms) | 2.71 | 2.68 |
| paint (ms) | 1.50 | 1.45 |
| present (ms) | 1.08 | 1.11 |
| nodes built | 3051 | 3011 |
| styles computed | 5356 | 5276 |
| whole-tree passes | 5 | 5 |
| elements | 2304 | 2269 |

`present` is non-zero on every frame that was presented. 14 of the 538 frames have 0, all typing
frames: GPUI draws a dirty window inside `dispatch_keystroke` without presenting it.

#### Where the time goes

CPU build, not present. Per frame, walk + style + build + layout + paint has a median of 9.4 ms on
scroll frames (p95 9.8) and 9.2 ms on typing frames; present adds about 1.1 ms. Build (3.3 ms) and
layout (2.7 ms) are the largest parts, then paint (1.5 ms) and style (1.3 ms). Every frame rebuilds
all of the roughly 3,000 nodes, so a scroll frame and a typing frame cost the same. Scrolling still
fits the 16 ms frame here. Typing draws about 4 frames per keystroke, and its latency (19.8-58.0 ms
over 42 keys) spans at least one whole frame interval plus the wait for the next one, so cheaper
frames alone may not bring it to the bar (next paragraph).

#### Open question: the two typing samples may not end at the same point

34 of Electron's 42 samples are under one 16.7 ms frame, the lowest 3.6 ms, and within a run they step down by about 3.3 ms a key
(for example 14.4, 9.9, 7.5, 4.5, 3.7), which is the 120 ms key interval against a 16.7 ms frame.
That looks like the time to the *next* frame boundary. The intended endpoint is one frame after the
frame that draws the value, which cannot be under 16.7 ms. KarUI's samples never go under 19.8 ms,
as that endpoint predicts. A likely cause (not verified) is that Chromium runs the first
`requestAnimationFrame` callback straight after the input, without waiting for a frame boundary. If
so, the typing median bar (11.0 ms) favours Electron by up to a frame and is below what KarUI's
sample can reach at 62.5 Hz. This should be settled before the typing tasks are judged against it.

### Titan (pending)

To be added from the `BENCH_TITAN a0` run.

## 2026-12-26 Linux typingfix (Electron typing endpoint check, 2 runs, warm, no baseline)

Commit: the "Electron's typing sample spans the drawing frame and the next" commit (on 26b02bf).
Load average at start: 1.61, 1.09, 1.20. Out: `results/m3-linux-typingfix` (2 runs, so the verdict
is INCOMPLETE by the stopping rule; this run only checks the endpoint).

Settles the open question above: an idle Chromium answers a key with an immediate catch-up frame
stamped with the vsync before the key, so the old sample ended at the next vsync. The probe now
keeps a `requestAnimationFrame` loop running while it types, and Electron's samples end where
Chromium's Event Timing presentation time does (within its 8 ms rounding).

| Measure | KarUI | Electron |
|---|---|---|
| scroll frame median (ms) | 16.0 | 16.7 |
| long frames | 1 | 0 |
| typing median (ms) | 31.6 | 27.4 (A0: 11.0) |
| typing p95 (ms) | 39.7 | 32.9 (A0: 32.7) |
| Electron typing min / under 16.7 ms | | 18.4 / 0 of 14 (A0: 3.6 / 34 of 42) |

Frame-profile medians (KarUI, scroll / typing): walk 0.52 / 0.50, style 1.31 / 1.29, build 3.34 /
3.32, layout 2.69 / 2.66, paint 1.51 / 1.46, present 1.04 / 1.04 ms.

The A0 baselines (Linux, and Titan's once taken) hold the old Electron typing numbers and need
re-recording with this probe.

## 2026-12-26 Linux typingfix2 (both engines keep frames running while typing, 2 runs, warm, no baseline)

Commit: the "KarUI's drive keeps its frames running through typing too" commit (on 39a5e8c).
Load average at start: 1.65, 1.62, 1.36. Out: `results/m3-linux-typingfix2` (2 runs: INCOMPLETE by
the stopping rule; this run checks the typing endpoints).

KarUI's drive now keeps GPUI's frames running through the typing phase (a self-renewing
next-frame callback), as the probe's `requestAnimationFrame` loop does for Chromium, so neither
engine gets an idle catch-up frame. Both start their loop two frames before the first key.

| Measure | KarUI | Electron |
|---|---|---|
| scroll frame median (ms) | 16.0 | 16.7 |
| long frames | 1 | 0 |
| typing median (ms) | 33.1 | 27.2 |
| typing p95 (ms) | 56.5 | 33.0 |
| typing min / under 16.7 ms | 20.8 / 0 of 14 | 17.3 / 0 of 14 |

KarUI typing over 28 samples (this run plus a 2-run KarUI-only run): without the loop min 20.3,
median 30.4, p95 39.7; with it min 19.7, median 30.9, p95 54.8 (two samples at 54.8 and 56.5 in
this run; A0 without the loop had a 58.0). Typing frames drawn: 61 (62 before), so the loop's
idle ticks draw nothing.

Frame-profile medians (KarUI, scroll / typing): walk 0.49 / 0.47, style 1.31 / 1.29, build 3.35 /
3.31, layout 2.74 / 2.72, paint 1.49 / 1.45, present 1.15 / 1.12 ms.
