# M3 bench log

Every M3 bench result, one dated section per run. Plan:
[2026-12-26-karui-m3-speed.md](../superpowers/plans/2026-12-26-karui-m3-speed.md). M2's numbers:
[m2.md](m2.md).

## 2026-12-26 Linux typingfix (Electron typing endpoint check, 2 runs, warm, no baseline)

Commit: the "Electron's typing sample spans the drawing frame and the next" commit (on 26b02bf).
Load average at start: 1.61, 1.09, 1.20. Out: `results/m3-linux-typingfix` (2 runs, so the verdict
is INCOMPLETE by the stopping rule; this run only checks the endpoint).

The first A0 run (at `60e0a2f`) had Electron typing samples as low as 3.6 ms, under one frame. An
idle Chromium answers a key with an immediate catch-up frame
stamped with the vsync before the key, so the old sample ended at the next vsync. The probe now
keeps a `requestAnimationFrame` loop running while it types, and Electron's samples end where
Chromium's Event Timing presentation time does (within its 8 ms rounding).

| Measure | KarUI | Electron |
|---|---|---|
| scroll frame median (ms) | 16.0 | 16.7 |
| long frames | 1 | 0 |
| typing median (ms) | 31.6 | 27.4 (first A0: 11.0) |
| typing p95 (ms) | 39.7 | 32.9 (first A0: 32.7) |
| Electron typing min / under 16.7 ms | | 18.4 / 0 of 14 (first A0: 3.6 / 34 of 42) |

Frame-profile medians (KarUI, scroll / typing): walk 0.52 / 0.50, style 1.31 / 1.29, build 3.34 /
3.32, layout 2.69 / 2.66, paint 1.51 / 1.46, present 1.04 / 1.04 ms.

The A0 baselines are therefore recorded after this fix and the next (the A0 section below).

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
this run; the first A0, without the loop, had a 58.0). Typing frames drawn: 61 (62 before), so the loop's
idle ticks draw nothing.

Frame-profile medians (KarUI, scroll / typing): walk 0.49 / 0.47, style 1.31 / 1.29, build 3.35 /
3.31, layout 2.74 / 2.72, paint 1.49 / 1.45, present 1.15 / 1.12 ms.

## 2026-12-26: A0 baseline (before any speed work)

KarUI `a572841` (M2's renderer plus M3's frame profile, speed gate and the two typing fixes above),
HML `c6b247d`, Electron 44.8.0.

The first A0 run (`60e0a2f`) is replaced by this one: its Electron typing numbers (median 11.0 ms)
were invalid, because an idle catch-up frame ended most samples before the frame after the drawing
one.

### Linux

**Conditions.** Bazzite 45, Ryzen 9 7900X3D (24 threads), 30.5 GB. Headless cage session with a
private D-Bus and a virtual keyboard. `BENCH_LINUX a0` without `--baseline`: 6 warm runs per engine,
interleaved, `nice -n 19 taskset -c 0-3` (both engines inherit the pinning; CPUs 0-3 are on the
96 MB L3 die). Load average during the run 0.71-1.21 (mean 1.03).

6 of 6 runs completed on both engines, no `interactiveFail`, no re-takes, 0 partial runs, 60 scroll
and 7 typing samples in every run, every window active, no typing sample under 16.7 ms (Electron
minimum 18.2, KarUI 20.0). Baseline file:
[bench/baselines/m3-a0-linux.json](../../bench/baselines/m3-a0-linux.json).

| Measure | A0 KarUI | A0 Electron | Speed gate | M2 KarUI | M2 Electron |
|---|---|---|---|---|---|
| launch to first screen (ms) | 484.5 | 468.5 | PASS 1.034 | 490.5 | 497.0 |
| memory (MB, PSS) | 165.9 | 351.4 | PASS 0.472 | 155.6 | 345.1 |
| JS errors | 0 | 0 | - | 0 | 0 |
| scroll frame median (ms) | 16.0 | 16.7 | PASS (bar 16.7) | 16.0 | 16.7 |
| long frames (> 25 ms, of 360) | 2 | 1 | PASS (bar 5) | 4 | 1 |
| typing median (ms) | 32.4 | 28.1 | **FAIL** (bar 28.1) | 37.4 | 10.8 |
| typing p95 (ms) | 41.9 | 33.2 | **FAIL** (bar 41.5) | 54.5 | 32.8 |

Verdict: **NO-GO**, on the two typing rows only (by 4.4 ms and 0.4 ms). M2's table is from
`68194a3`, before blur (which added about 5 MB of KarUI memory), at load 3.2-5.6. Its typing rows are
not comparable: M2 had no frame loop, and its Electron sample was a synthetic `input` event.

**A disturbed run, not used.** The run before this one (same binaries) started while something else
loaded the machine (load up to 2.95): both engines' first launch took 725 ms against about 478 ms
for the rest, and that first KarUI run had 33 long frames and typing samples up to 105.5 ms. Its
medians over 6 runs were launch 487.0 / 478.0, memory 167.3 / 352.8, long frames 34 / 0, typing
median 35.3 / 27.9 and p95 85.5 / 33.1 ms (KarUI / Electron). It was repeated once because the
disturbance showed on both engines; the other five KarUI runs had 1 long frame between them. It is
kept locally in `results/m3-linux-a0-disturbed`.

**Half-gap lines** (`A0 - (A0 - bar) / 2`, rows that miss at A0). The A0 line is the one the gate
uses. The M2 line takes M2's KarUI number against the same A0 bar.

| Row | From A0 | From M2 |
|---|---|---|
| typing median (ms) | 30.2 | 32.7 |
| typing p95 (ms) | 41.7 | 48.0 |

The p95 row is 0.4 ms over its bar with 42 samples, mostly decided by each run's first key, so run
noise alone can move it across.

#### Idle CPU with one `animate-pulse` dot

`karui-bench --idle-cpu` on `target/stage-pulse`, measured at `60e0a2f` (the typing fixes don't
touch the idle path, so it was not repeated): 3 runs, 20 s window, 15 s after launch.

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
| frames (6 runs) | 362 | 176 |
| walk (ms) | 0.51 | 0.50 |
| style (ms) | 1.32 | 1.30 |
| build (ms) | 3.34 | 3.32 |
| layout (ms) | 2.70 | 2.67 |
| paint (ms) | 1.50 | 1.46 |
| present (ms) | 1.09 | 1.10 |
| nodes built | 3051 | 3011 |
| styles computed | 5356 | 5276 |
| whole-tree passes | 5 | 5 |
| elements | 2304 | 2269 |

`present` is non-zero on every frame that was presented. 12 of the 538 frames have 0, all typing
frames: GPUI draws a dirty window inside `dispatch_keystroke` without presenting it.

#### Where the time goes

CPU build, not present. Per frame, walk + style + build + layout + paint has a median of 9.4 ms on
scroll frames (p95 9.8) and 9.3 ms on typing frames (p95 9.7); present adds about 1.1 ms. Build
(3.3 ms) and layout (2.7 ms) are the largest parts, then paint (1.5 ms) and style (1.3 ms). Every
frame rebuilds all of the roughly 3,000 nodes, so a scroll frame and a typing frame cost the same.
Scrolling still fits the 16 ms frame here. Typing draws about 4 frames per keystroke; its latency
(20.0-55.2 ms over 42 keys) is the wait for a frame boundary, at least one further 16 ms frame and
the round trip through the page.

### Titan

`BENCH_TITAN a0` at a572841 (both typing fixes in), 6 warm runs per engine, run through an interactive
scheduled task in Titan's signed-in desktop session. Titan is an Acemagic X3 with a Ryzen 7 H 255 and
a Radeon 780M on Windows 11 Pro 26200. The bench ran at 2026-12-26T10:28Z with the HML commit c6b247d.
All 6 runs completed on both engines, with 0 interactive re-takes and 0 partial runs. Every frame
profile has present > 0.

| Measure | KarUI | Electron | Result | M2 (KarUI / Electron) |
|---|---|---|---|---|
| launch to first screen (ms) | 689.0 | 697.0 | PASS (0.989) | 674.0 / 666.0 |
| memory (MB) | 147.9 | 352.2 | PASS (0.420) | 143.3 / 351.9 |
| scroll frame median (ms) | 39.0 | 16.7 | FAIL | 38.7 / 16.7 |
| long frames (of 360) | 354 | 0 | FAIL (bar 5) | 354 / 0 |
| typing median (ms) | 61.6 | 25.9 | FAIL | 63.8 / 17.8 (old, unfair endpoint) |
| typing p95 (ms) | 114.5 | 32.4 | FAIL (bar 40.5) | 117.0 / 34.1 |

Verdict (warm, gating): NO-GO. The cold runs, reported beside the warm ones: scroll 39.1 / 16.7 ms
and typing median 66.7 / 29.1 ms.

Half-gap lines (ruling F18): a row that still misses at the close only counts as half-closed at or
below these. Each is shown from A0 and from M2's published numbers.

| Row | From A0 | From M2 |
|---|---|---|
| scroll frame median (ms) | 27.9 | 27.7 |
| long frames (of 360) | 179.5 | 179.5 |
| typing median (ms) | 43.7 | 44.9 (M2's Electron typing used the old, unfair endpoint) |
| typing p95 (ms) | 77.5 | 78.8 |

Two earlier Titan A0 runs aren't used:
- the run at 60e0a2f had Electron's one-frame-early typing endpoint (Electron median 12.1 ms);
- the run at 39a5e8c came before KarUI's drive kept its frames running.

#### Frame profile (KarUI, medians per frame)

| Part | Scroll frames | Typing frames |
|---|---|---|
| frames | 360 | 103 |
| walk (ms) | 1.45 | 1.27 |
| style (ms) | 1.91 | 1.76 |
| build (ms) | 9.69 | 8.19 |
| layout (ms) | 9.49 | 7.90 |
| paint (ms) | 6.27 | 5.26 |
| present (ms) | 0.64 | 0.54 |
| nodes built | 3051 | 3011 |
| styles computed | 5356 | 5276 |
| whole-tree passes | 5 | 5 |

#### Where the time goes

It's all CPU rebuild. Walk, style, build, layout and paint add up to about 28.8 ms per scroll frame;
present is 0.64 ms. Each frame rebuilds about 3,050 nodes and computes about 5,360 styles, which
puts every frame past the 16.7 ms budget (354 of 360 scroll frames are long). Element build (9.7 ms)
and GPUI layout (9.5 ms) are the biggest parts, then paint (6.3 ms). Style is only 1.9 ms, so the
triple style computation matters less on Titan than how many elements are built and laid out every
frame. That points at Phase B (rebuilding and laying out only what changed) more than at Phase A's
trims. Typing frames cost about the same, so typing pays the same rebuild cost, plus the page's
round trip.

## 2026-12-26: Task 5, style each element once per frame (Linux)

KarUI `468a8a6` (`e1754dc`, the per-frame style and `divide-y` memos, plus `468a8a6`, which boxes a
node's own decl). HML `c6b247d`, Electron 44.8.0, same staged apps as A0.

**Conditions.** As A0: headless cage session, `BENCH_LINUX t5` (6 warm runs per engine, `--baseline
bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end: 1.54 / 0.61.
Out: `results/m3-linux-t5`. 6 of 6 runs completed on both engines.

| Measure | Before (A0) | Task 5 | Electron (Task 5 run) | Speed gate |
|---|---|---|---|---|
| launch to first screen (ms) | 484.5 | 475.5 | 470.0 | PASS 1.012 |
| memory (MB, PSS) | 165.9 | 166.6 | 353.3 | PASS 0.472 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 2 | 6 | 2 | **FAIL** (bar 5) |
| typing median (ms) | 32.4 | 30.9 | 27.6 | FAIL (bar 27.6) |
| typing p95 (ms) | 41.9 | 70.6 | 33.1 | FAIL (bar 41.4) |

**Verdict (warm, against the A0 baseline): NO-GO.**

The long frames and the p95 come from one KarUI run of the six: it has all 6 long frames (27-47 ms)
and typing samples of 71, 90 and 100 ms; the other five have no long frame and no sample over 47 ms.
Electron was not disturbed, so outside load is not shown. Two more 6-run benches followed in the
same session to tell noise from a regression (load 0.40-0.46 at start), the first with the pre-task
binary (`1d5b9c5`), the second with `468a8a6` again:

| KarUI | pre-task control | Task 5 repeat |
|---|---|---|
| memory (MB) | 165.7 | 167.2 |
| scroll frame median (ms) | 16.0 | 16.0 |
| long frames (of 360) | 1 | 0 |
| typing median (ms) | 33.6 | 30.2 |
| typing p95 (ms) | 55.0 | 53.3 |
| style, scroll / typing (ms) | 1.30 / 1.29 | 0.54 / 0.54 |

Out: `results/m3-linux-t5-control`, `results/m3-linux-t5-repeat`. The control's p95 (55.0 ms) is as
far over A0's 41.9 ms as the repeat's, so it is not from this task. Typing median is 0.6-3 ms lower
in the two boxed Task 5 runs than in the control; that is within what typing moves between runs, so
no typing gain is claimed.

### Frame profile (KarUI, medians per frame, `m3-linux-t5`)

| Part | Scroll before (A0) | Scroll | Typing before (A0) | Typing |
|---|---|---|---|---|
| frames | 362 | 363 | 176 | 164 |
| walk (ms) | 0.51 | 0.52 | 0.50 | 0.50 |
| style (ms) | 1.32 | 0.54 | 1.30 | 0.53 |
| build (ms) | 3.34 | 3.21 | 3.32 | 3.17 |
| layout (ms) | 2.70 | 2.78 | 2.67 | 2.75 |
| paint (ms) | 1.50 | 1.51 | 1.46 | 1.48 |
| present (ms) | 1.09 | 1.20 | 1.10 | 1.15 |
| nodes built | 3051 | 3051 | 3011 | 3011 |
| styles computed | 5356 | 2304 | 5276 | 2269 |
| whole-tree passes | 5 | 5 | 5 | 5 |
| elements | 2304 | 2304 | 2269 | 2269 |

Style fell by about 0.8 ms a frame and build did not grow. Styles computed now equals the element
count (text nodes are built but not styled).

**Memory note.** The first version (`e1754dc` alone, `results/m3-linux-t5-unboxed`) measured 168.3
MB and 0.66 ms style: each element's kept style was 1128 bytes, almost all of it the rarely used
own decl. `468a8a6` boxes that decl.

Titan: pending (controller).

## 2026-12-26: Task 5 on Titan

`BENCH_TITAN t5` at ec1836d, 6 warm runs per engine, with the A0 Titan baseline. All 6 runs completed
on both engines, with 0 re-takes.

| Measure | KarUI | Electron | Result | A0 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 687.5 | 698.5 | PASS (0.984) | 689.0 |
| memory (MB) | 146.6 | 352.0 | PASS (0.416) | 147.9 |
| scroll frame median (ms) | 38.2 | 16.7 | FAIL (half-gap line 27.9) | 39.0 |
| long frames (of 360) | 354 | 0 | FAIL (half-gap line 179.5) | 354 |
| typing median (ms) | 60.1 | 29.3 | FAIL (half-gap line 43.7) | 61.6 |
| typing p95 (ms) | 109.3 | 33.1 | FAIL (half-gap line 77.5) | 114.5 |

Frame profile, median per scroll frame against A0:
- style: 1.16 ms, against 1.91;
- styles computed: 2304, against 5356;
- walk: 1.29 ms;
- build: 9.20 ms;
- layout: 9.67 ms;
- paint: 6.28 ms;
- present: 0.63 ms.

The memo removed about 0.75 ms of style time per frame. Frames still take about 28 ms of CPU. Build,
layout and paint are untouched by this task.

## 2026-12-26: Task 6, whole-tree passes only when their inputs change; layout deltas (Linux)

KarUI `ddfacb7` (on `ec1836d`): the view reuses last frame's element list, node states, scroll
wants, shown-open map and event mask while its `FrameInputs` (tree generation, focus, keyboard,
the controls' and disclosures' shown-state generations, viewport) are unchanged; the tree keeps
its event mask and element count incrementally; the layout store takes deltas after the first
frame. HML `c6b247d`, Electron 44.8.0, same staged apps as A0.

**Conditions.** As A0: headless cage session, `BENCH_LINUX t6` (6 warm runs per engine, `--baseline
bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end: 2.10 / 1.37.
Out: `results/m3-linux-t6`. 6 of 6 runs completed on both engines. A repeat followed at once (load
0.49 / 0.38, `results/m3-linux-t6-repeat`), to check the typing change below.

| Measure | Before (Task 5) | Task 6 | Task 6 repeat | Electron (Task 6 run) | Speed gate (Task 6 run) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 475.5 | 474.0 | 472.0 | 468.0 | PASS 1.013 |
| memory (MB, PSS) | 166.6 | 165.7 | 166.1 | 352.8 | PASS 0.470 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 6 | 1 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 30.9 | 22.4 | 23.0 | 27.4 | PASS (bar 27.4) |
| typing p95 (ms) | 70.6 | 52.6 | 53.0 | 33.0 | **FAIL** (bar 41.2, half-gap 41.7) |

(Task 5's repeat: long frames 0, typing 30.2 / 53.3.)

**Verdict (warm, against the A0 baseline): NO-GO** (typing p95 only). The typing median row now
passes, in both runs.

KarUI's typing samples fall in two groups: about 21-24 ms (the page's answer drawn in the next
frame) and 29 ms or more (a frame later). Task 6 moved keys into the first group: 25 and 22 of 42
in the two runs, against 17 in each of Task 5's runs and 8 in its pre-task control. The cause was not
traced; the frame's own CPU time fell by the walk (0.5 ms) and the publish no longer rebuilds the
store's map under its lock, so a page answer that arrives late in a frame more often makes the
next one. The p95 is set by three samples of about 53 ms in each run (Task 5 repeat: 53-54 too).

### Frame profile (KarUI, medians per frame, `m3-linux-t6`)

| Part | Scroll before (Task 5) | Scroll | Typing before (Task 5) | Typing |
|---|---|---|---|---|
| frames | 363 | 360 | 164 | 173 |
| walk (ms) | 0.52 | 0.00 | 0.50 | 0.00 |
| style (ms) | 0.54 | 0.56 | 0.53 | 0.55 |
| build (ms) | 3.21 | 3.22 | 3.17 | 3.20 |
| layout (ms) | 2.78 | 2.89 | 2.75 | 2.77 |
| paint (ms) | 1.51 | 1.51 | 1.48 | 1.47 |
| present (ms) | 1.20 | 1.18 | 1.15 | 1.14 |
| nodes built | 3051 | 3051 | 3011 | 3011 |
| styles computed | 2304 | 2304 | 2269 | 2269 |
| whole-tree passes | 5 | 0 | 5 | 0 |
| elements | 2304 | 2304 | 2269 | 2269 |

Every scroll frame made no whole-tree pass (360 of 360). Of 173 typing frames, 48 made passes:
the frames that drew a page answer (one per key, 42 keys) and a few more; the rest reuse. Layout
(which includes the publish, run after prepaint) is 0.1 ms higher on scroll frames (2.91 in the
repeat): a grid scroll moves almost every element, so the delta is nearly the whole map and saves
nothing there. The deltas pay off on frames where little moves.

Titan: pending (controller).

## 2026-12-26: Task 6 on Titan

`BENCH_TITAN t6` at dd26327, which includes Task 6's ddfacb7. It made 6 warm runs per engine with the
A0 Titan baseline. All runs completed, with 0 re-takes.

| Measure | KarUI | Electron | Result | Task 5 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 692.5 | 695.0 | PASS (0.996) | 687.5 |
| memory (MB) | 145.7 | 351.7 | PASS (0.414) | 146.6 |
| scroll frame median (ms) | 37.4 | 16.7 | FAIL (half-gap line 27.9) | 38.2 |
| long frames (of 360) | 354 | 0 | FAIL (half-gap line 179.5) | 354 |
| typing median (ms) | 58.8 | 29.0 | FAIL (half-gap line 43.7) | 60.1 |
| typing p95 (ms) | 102.1 | 33.1 | FAIL (half-gap line 77.5) | 109.3 |

Frame profile (median per scroll frame):

| | Task 6 | Task 5 |
|---|---|---|
| walk (ms) | 0.00 | 1.29 |
| whole-tree passes | 0 | 5 |
| style (ms) | 1.36 | |
| build (ms) | 9.66 | |
| layout (ms) | 10.33 | |
| paint (ms) | 6.41 | |
| present (ms) | 0.64 | |

On Titan, Task 6 removes the walk, about 1.3 ms a frame. The typing-median gain seen on Linux
(30.9 → 22.4 ms) doesn't show up here: 60.1 → 58.8 ms is within noise. Titan's typing is still
bounded by the ~27 ms per-frame rebuild (build + layout + paint), which Phase B targets.

## 2026-12-26: Task 7, one file-drag listener; covers decoded at drawn size (Linux)

KarUI `fc7fcfa` (on `58d8f3e`): no node carries file-drag listeners (one on the root container and
the window's mouse up serve them all, resolving the target with `WindowView::topmost_at`); a
`cover` picture is decoded in 64 px steps in the box's shape, never larger than its source. HML
`c6b247d`, Electron 44.8.0, same staged apps as A0.

**Conditions.** As A0: headless cage session, `BENCH_LINUX t7` (6 warm runs per engine, `--baseline
bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end: 1.30 / 0.57.
Out: `results/m3-linux-t7`. 6 of 6 runs completed on both engines. A repeat followed at once (load
0.53 / 0.18, `results/m3-linux-t7-repeat`), to check the typing change.

| Measure | Before (Task 6) | Task 7 | Task 7 repeat | Electron (Task 7 run) | Speed gate (Task 7 run) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 474.0 | 473.5 | 475.0 | 461.0 | PASS 1.027 |
| memory (MB, PSS) | 165.7 | 166.6 | 165.2 | 351.0 | PASS 0.475 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 1 | 0 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 22.4 | 27.2 | 29.4 | 27.6 | PASS (bar 27.6); repeat HALF-GAP (bar 27.5) |
| typing p95 (ms) | 52.6 | 38.3 | 46.9 | 32.8 | PASS (bar 41.0); repeat **FAIL** (bar 41.4) |

(Task 6's repeat: typing 23.0 / 53.0.)

**Verdict (warm, against the A0 baseline): GO, then NO-GO in the repeat** (typing p95). Typing does
not clear the bar reliably. Between the two Task 6 runs and the two Task 7 runs the typing median
rose (22-23 to 27-29) and the p95 fell (53 to 38-47); the cause was not traced, and this change
touches no typing path beyond a slightly cheaper frame. Memory did not move measurably.

### Frame profile (KarUI, medians per frame, `m3-linux-t7`)

| Part | Scroll before (Task 6) | Scroll | Typing before (Task 6) | Typing |
|---|---|---|---|---|
| frames | 360 | 360 | 173 | 176 |
| walk (ms) | 0.00 | 0.00 | 0.00 | 0.00 |
| style (ms) | 0.56 | 0.56 | 0.55 | 0.55 |
| build (ms) | 3.22 | 3.01 | 3.20 | 2.98 |
| layout (ms) | 2.89 | 2.90 | 2.77 | 2.78 |
| paint (ms) | 1.51 | 1.44 | 1.47 | 1.40 |
| present (ms) | 1.18 | 1.19 | 1.14 | 1.15 |
| nodes built | 3051 | 3051 | 3011 | 3011 |

Build is 0.2 ms lower and paint 0.07 ms lower (HML listens for drags, so every node used to get
three listeners). The repeat reads the same within 0.04 ms.

Titan: pending (controller).

## 2026-12-26: Task 7 on Titan

`BENCH_TITAN t7` at 60a0961, 6 warm runs per engine, with the A0 Titan baseline. All runs completed.

| Measure | KarUI | Electron | Result | Task 6 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 680.0 | 704.0 | PASS (0.966) | 692.5 |
| memory (MB) | 159.8 | 350.7 | PASS (0.456) | 145.7 |
| scroll frame median (ms) | 34.0 | 16.7 | FAIL (half-gap line 27.9) | 37.4 |
| long frames (of 360) | 348 | 0 | FAIL (half-gap line 179.5) | 354 |
| typing median (ms) | 54.2 | 26.6 | FAIL (half-gap line 43.7) | 58.8 |
| typing p95 (ms) | 98.6 | 33.1 | FAIL (half-gap line 77.5) | 102.1 |

Frame profile, median per scroll frame against Task 6:

| | Task 7 | Task 6 |
|---|---|---|
| style (ms) | 1.42 | 1.36 |
| build (ms) | 8.38 | 9.66 |
| layout (ms) | 9.93 | 10.33 |
| paint (ms) | 5.71 | 6.41 |
| present (ms) | 0.64 | 0.64 |

Dropping per-node drag listeners cut build by 1.3 ms and paint by 0.7 ms per frame. Scroll improved from
37.4 to 34.0 ms.

Warm memory rose by 14 MB (145.7 to 159.8 MB, still 0.456 of Electron, under the 0.5 bar). Linux
memory didn't move. The cover decode rounds up to 64 px steps, which may decode some covers larger
than before at Titan's display scale (unverified). Watch this in Task 8.

## 2026-12-26: Checkpoint (Task 8): where Phase B's pieces go

This section uses only the runs logged above (A0, Tasks 5, 6 and 7 on each platform); no bench was
run for it. The half-gap line is R1's: `A0 − (A0 − bar) / 2`, with the bar from A0's Electron
numbers. Ruling F18 uses A0 as the gap's starting point; spec §2's text says M2. The M2 lines are
in the A0 sections and change no decision here. "Closed" is the share of the A0 gap made up:
`(A0 − now) / (A0 − bar)`.

### Step 1: the four runs per platform

**Linux** (warm, medians; a repeat run, where one was made, is shown in brackets):

| Row | A0 | Task 5 | Task 6 | Task 7 | A0 bar | Half-gap line |
|---|---|---|---|---|---|---|
| scroll frame median (ms) | 16.0 | 16.0 (16.0) | 16.0 (16.0) | 16.0 (16.0) | 16.7 | passed at A0 |
| long frames (of 360) | 2 | 6 (0) | 1 (0) | 0 (0) | 5 | passed at A0 |
| typing median (ms) | 32.4 | 30.9 (30.2) | 22.4 (23.0) | 27.2 (29.4) | 28.1 | 30.2 |
| typing p95 (ms) | 41.9 | 70.6 (53.3) | 52.6 (53.0) | 38.3 (46.9) | 41.5 | 41.7 |
| memory (MB, PSS) | 165.9 | 166.6 | 165.7 | 166.6 | 0.5× Electron | hard row |
| launch (ms) | 484.5 | 475.5 | 474.0 | 473.5 | 1.05× Electron | hard row |

**Titan** (warm, medians):

| Row | A0 | Task 5 | Task 6 | Task 7 | A0 bar | Half-gap line |
|---|---|---|---|---|---|---|
| scroll frame median (ms) | 39.0 | 38.2 | 37.4 | 34.0 | 16.7 | 27.9 |
| long frames (of 360) | 354 | 354 | 354 | 348 | 5 | 179.5 |
| typing median (ms) | 61.6 | 60.1 | 58.8 | 54.2 | 25.9 | 43.7 |
| typing p95 (ms) | 114.5 | 109.3 | 102.1 | 98.6 | 40.5 | 77.5 |
| memory (MB) | 147.9 | 146.6 | 145.7 | 159.8 | 0.5× Electron | hard row |
| launch (ms) | 689.0 | 687.5 | 692.5 | 680.0 | 1.05× Electron | hard row |

### Decision 1: rows that still miss

| Platform | Row | Task 7 | Bar (Task 7 run) | Half-gap line | Over the half-gap line | Gap closed since A0 |
|---|---|---|---|---|---|---|
| Linux | typing median | 27.2 (repeat 29.4) | 27.6 (repeat 27.5) | 30.2 | passes (repeat under the line by 0.8) | 121% (repeat 70%) |
| Linux | typing p95 | 38.3 (repeat 46.9) | 41.0 (repeat 41.4) | 41.7 | passes (repeat **5.2 over**) | 900% of a 0.4 ms gap (repeat −1250%) |
| Titan | scroll frame median | 34.0 | 16.7 | 27.9 | **6.1 ms over** | 22% |
| Titan | long frames | 348 | 5 | 179.5 | **168.5 over** | 2% |
| Titan | typing median | 54.2 | 26.6 | 43.7 | **10.5 ms over** | 21% |
| Titan | typing p95 | 98.6 | 41.4 | 77.5 | **21.1 ms over** | 21% |

Linux passes scroll and long frames at every task (scroll 16.0 against 16.7). Typing is not settled:
the median passes or is half-closed, and the p95 passes in one Task 7 run and fails in the other.
Linux's A0 p95 gap was only 0.4 ms, so a single slow key per run decides it. On Titan every speed
row misses, and none is within reach of its half-gap line by trimming alone. Phase A closed about
a fifth of the scroll and typing gaps, and almost none of the long-frame gap. Memory and launch pass on both platforms.

### Decision 2: where the time is now

Task 7 frame profile, medians per frame. "CPU" is style + build + layout + paint; walk is 0 since
Task 6.

| Platform | Frames | CPU (ms) | of which build / layout / paint (ms) | Present (ms) | Present as a share of the frame |
|---|---|---|---|---|---|
| Linux | scroll | 7.91 | 3.01 / 2.90 / 1.44 | 1.19 | 7% of a 16.0 ms frame |
| Linux | typing | 7.71 | 2.98 / 2.78 / 1.40 | 1.15 | 7% |
| Titan | scroll | 25.44 | 8.38 / 9.93 / 5.71 | 0.64 | **1.9%** of a 34.0 ms frame |
| Titan | typing | 22.48 | 7.58 / 8.52 / 5.09 | 0.60 | about 2% |

**Decision: CPU build, layout and paint on both platforms. No renderer task is added before
Task 11.** Titan's present (0.64 ms) is about a fortieth of its 25.4 ms of CPU, nowhere near half a
long frame. On Titan the CPU alone is past one 16.7 ms vsync. Frames therefore land on every second
vsync (scroll median 34.0 ms, 348 of 360 long). The scroll median can't drop to the half-gap line
(27.9) until most frames fit one vsync. That needs about 10 ms less CPU per frame, and trims
(Tasks 5–7 took 3.4 ms off the whole CPU figure, from 28.8 ms at A0) won't find 10 ms.

### Decision 3: piece boundaries for Task 11

What the frame builds: nodes built per frame are 3051 on scroll frames and 3011 on typing frames,
on both platforms. The bench screen is HML's game picker with the 369-game grid (m2.md:199). Each
card (`GameCard`, hml-karui `GamePicker.tsx:344-410` at c6b247d) is about 8 nodes: `li`, `button`,
the cover `img`, the badge row, the name `span` and its text, and the "Set folder…" button and its
text. That makes **about 2,950 of the 3,051 nodes (about 97%) belong to grid cards**. They sit in
the `ul`s at `GamePicker.tsx:226-246`, and the catalog `ul` has far more than 24 children. Typing
frames build 3011 nodes, 40 fewer than scroll frames, so the grid barely changes while keys are
typed: the search debounces (`GamePicker.tsx:57-59`). GPUI re-renders the root view on every draw,
and any notified view marks all its ancestors dirty (`vendor/gpui/src/window.rs:2880-2891`). Every
node outside a piece is therefore rebuilt on every frame, and the gain from a boundary is the share
of nodes it takes out of the root.

| Boundary | Chosen | Why |
|---|---|---|
| Each item of a list with ≥ 24 element children | **Yes** | The cards are about 97% of the nodes built each frame. With them cached, a typing frame rebuilds only the root's chrome (about 100 nodes) and the touched field. On a scroll frame, cards that didn't move (stock GPUI) or moved and stay fully in view (Task 12(a)) are replayed. |
| Animated subtrees | **Yes** (always: Task 13) | Idle CPU is 88.7% of a core at A0 (bar 5%). Task 13 owns this boundary. |
| Scroll containers' content | No | It is never reused on a bench frame. On a scroll frame its origin moves, so the cache key misses (`vendor/gpui/src/view.rs:545`, ruling F4). Even with Task 12(a) it would miss: content larger than the viewport is clipped, and GPUI drops fully clipped primitives when they are recorded (`vendor/gpui/src/scene.rs:339-341`), so a cached copy has no pixels for the rows that scroll into view. On a frame where the page answers a search, the `ul`s inside it are touched. Every other frame reuses the item pieces anyway, which leaves only the container's few dozen non-card nodes. |
| Text fields | No | The field is already its own entity (`TextInput`, `crates/karui-host/src/interact.rs:303`), and its node is a single element (`crates/karui-host/src/view.rs:1272-1278`). Because the root re-renders on every frame (above), making the field a piece saves about one node of the 3011 built on a typing frame. Linux's typing-frame build (2.98 ms) is the grid's, not the field's. |

**F4, recorded as ruled:** stock GPUI reuses a cached view only at identical absolute bounds and
content mask (`vendor/gpui/src/view.rs:545-546`). A piece inside scrolled content therefore helps a
scroll frame only with Task 12(a) or (b). Until Task 12 lands, every card piece in the grid
re-renders on each wheel step, and Task 11 alone leaves Titan's scroll row where it is.

### Decision 4: Task 12's option

**Option (a): origin-invariant reuse of cached views, as a patch to vendored GPUI.** Option "none"
is out, because Titan's scroll misses its half-gap line by 6.1 ms (decision 1) and F4 rules out
Task 11 fixing it. The owner leans towards (a), and ruling F28 takes it. Neither the numbers nor the
GPUI code make (a) unworkable:

- The reuse machinery is already in place. `reuse_prepaint` and `reuse_paint`
  (`vendor/gpui/src/window.rs:4849-4968`) replay a view's hitboxes, tooltips, dispatch subtree,
  deferred draws, cursor styles, mouse listeners, tab stops and scene range. Only three things in
  them carry absolute positions: hitbox bounds and masks, scene primitive bounds and masks, and
  deferred-draw `absolute_offset`. Each of these can be translated by the origin's delta while it
  is copied.
- The cache key cannot compare the content mask relative to the origin as the plan first said. A
  card scrolling through a fixed viewport has a mask that moves relative to it on every step, so it
  would never be reused. The key that works compares the visible part of what the view painted:
  `(content_mask ∩ painted bounds) − origin`. The painted bounds are the union of the clipped
  bounds of the primitives in its scene range, which `Scene` already accumulates
  (`vendor/gpui/src/scene.rs:343-346`). A card fully in view on both frames, or out of view on both, has the same
  key and is replayed. A card cut by the viewport's edge, or one coming into view, is re-rendered.
  That is correct, because primitives that were clipped away were never recorded (`scene.rs:339-341`).
- Primitives and masks are in device pixels, snapped (`vendor/gpui/src/window.rs:4089-4093`). A delta that is not a
  whole number of device pixels is a miss, so replayed glyphs and edges land exactly where a fresh
  paint would put them.
- Two things can't be moved and make a moved origin a miss. One is an input handler in the paint
  range: `ElementInputHandler` captures absolute bounds (`crates/karui-host/src/text_input.rs:1173-1175`), but the grid
  has no text fields. The other is listener closures that captured a `Hitbox` by value: GPUI passes
  `hitbox.bounds` to `DragMoveEvent` and to keyboard `ClickEvent` (`vendor/gpui/src/elements/div.rs:374`, `3188`).
  Since Task 7 the only drag-move listener is the root's (`crates/karui-host/src/drag.rs:123`), and
  no host listener reads a click's bounds. Task 12 documents that limit in `docs/notes/vendor-gpui.md`.
- The cost estimate is an estimate, not a measurement. Per 120 px step, the rows re-rendered are
  the two edge rows, about 2 × the grid's columns × 8 nodes, plus the root's roughly 100 chrome
  nodes. That is under 10% of today's 3051. Titan's scroll CPU scales with nodes built
  (25.4 ms for 3051), so it would fall well under one vsync.

(b) is not taken. Placeholders break Tab order and focus scrolling (F28). The layout store would
have to answer off-screen items from guessed positions. And (b) saves nothing that (a) doesn't,
since a card fully out of view is already a replayed range with no visible primitives under (a).

### Decision 5: typing

| Platform | Typing-frame build (ms) | Typing-frame CPU (ms) | Typing median (ms) | Build as a share of the median |
|---|---|---|---|---|
| Linux | 2.98 | 7.71 | 27.2 (repeat 29.4) | 11% (10%) |
| Titan | 7.58 | 22.48 | 54.2 | 14% (CPU 41%; two frames' CPU about 45 ms) |

**Decision: yes. Task 15's trace must target the renderer round trip (its trims 2 and 3), and it
confirms trim 1 (from Task 11) with its test.** On Linux the typing frame's CPU (7.7 ms) fits in
half a 16.0 ms frame. A sample spans one full frame by construction (the drawing frame and the
next). The remaining 11–13 ms of the median is the page's answer arriving and catching a frame.
The p95 comes from keys whose answer misses a frame (the 21–24 ms and ≥ 29 ms groups, Task 6
section). That is the round trip, not build. On Titan the typing frame's CPU (22.5 ms) is more than
a frame, and two frames of it are about 45 of the 54.2 ms median. So Titan's typing closes mostly
through Task 11 (cards reused on typing frames), and Task 15's Titan trace is read after Task 11
has landed.

### Watch item: Titan memory

Titan's warm memory rose 14.1 MB at Task 7: 145.7 to 159.8 MB, 0.456 of Electron. Cold memory rose
by the same amount (145.1 to 159.7), and Linux didn't move (165.7 to 166.6). The suspect is the
cover decode's 64 px rounding at Titan's display scale; that hasn't been verified. The headroom
under the 0.5× bar is now 15.6 MB (159.8 of 175.4). Phase B's cached pieces keep their scene ranges
and element state, so Tasks 11 and 12 log warm memory on Titan. This is a watch item, not a
decision.

## 2026-12-26: Task 11, cached pieces on by default at the checkpoint's boundaries (Linux)

KarUI `9575d1d` (on `355cbe1`): `PiecePolicy::Auto` is the default. Each element child of an
element with 24 or more element children is a cached piece (HML's grid cards). A text field, a
scroll container, a hidden node and a fixed box are built in place. The root's builder and the
pieces rendered in the same draw share one style memo. The piece probe measures a flex or grid
root at the width it was drawn at. HML `c6b247d`, Electron 44.8.0, same staged apps as A0.

**Conditions.** As A0: headless cage session, `BENCH_LINUX t11` (6 warm runs per engine, `--baseline
bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end: 1.73 / 0.62.
Out: `results/m3-linux-t11`. 6 of 6 runs completed on both engines. A repeat followed (load
0.82 / 0.46, `results/m3-linux-t11-repeat`).

| Measure | Before (Task 7) | Task 11 | Task 11 repeat | Electron (Task 11 run) | Speed gate (Task 11 run) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 473.5 | 475.5 | 473.5 | 472.0 | PASS 1.007 |
| memory (MB, PSS, warm) | 166.6 | 169.3 | 168.9 | 352.7 | PASS 0.480 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 2 | 4 | 1 | PASS (bar 5) |
| typing median (ms) | 27.2 | 32.6 | 32.4 | 27.5 | **FAIL** (bar 27.5, half-gap line 30.2) |
| typing p95 (ms) | 38.3 | 48.7 | 48.3 | 33.0 | **FAIL** (bar 41.2, half-gap line 41.7) |

(Task 7's repeat: typing 29.4 / 46.9.)

**Verdict (warm, against the A0 baseline): NO-GO** (typing median and p95, in both runs). Scroll,
long frames, launch and memory pass. Warm memory is 2.7 MB above Task 7 (169.3 against 166.6).

### Frame profile (KarUI, medians per frame, `m3-linux-t11`)

| Part | Scroll before (Task 7) | Scroll | Typing before (Task 7) | Typing |
|---|---|---|---|---|
| frames | 360 | 360 | 176 | 184 |
| walk (ms) | 0.00 | 0.00 | 0.00 | 0.00 |
| style (ms) | 0.56 | 0.54 | 0.55 | 0.19 |
| build (ms) | 3.01 | 5.23 | 2.98 | 2.09 |
| layout (ms) | 2.90 | 4.14 | 2.78 | 1.97 |
| paint (ms) | 1.44 | 1.50 | 1.40 | 0.53 |
| present (ms) | 1.19 | 1.16 | 1.15 | 1.16 |
| nodes built | 3051 | 3051 | 3011 | 695 |

The repeat reads the same within 0.1 ms (scroll build 5.22, layout 4.22; typing 2.12 / 1.96, 703
nodes).

**Where it went.** (Corrected after review with a per-key Linux trace; the first version of this
paragraph named the wrong causes.) Typing frames build a median of 695 nodes, not 3011, but that
is not "the chrome and the short lists": HML hides Favorites and Your games from the first key on,
and HML debounces its search by 150 ms while the keys come every 120 ms, so a search answer that
filters the grid should not land in a sample while the keys keep to time. None did in the traced
runs (9 warm runs over two rounds: during typing the page sent only the input's new value, plus the
first key's batch that hides the two sections). The `t11b` runs leave one doubt, taken up in round
2 below: in 4 of 12 runs two back-to-back frames of about 182 pieces came after key 1 or 2, once
with an off-pattern 38.75 ms sample. The 695 nodes are card pieces rendered again for no reason
(below). Scroll frames got more expensive too:

- **Scroll frames.** Every card piece moves on a wheel step, so stock GPUI renders it again (ruling
  F4). As a cache miss, a piece costs more than building it in place: its own builder and record,
  and its own Taffy layout (GPUI lays out a cached view on its own). Build went up 2.2 ms and layout
  1.2 ms for the same 3051 nodes. Linux still makes the 16.0 ms frame. On Titan, where CPU per node
  is about 3×, this would be worse until Task 12 lets a moved piece be replayed.
- **Typing samples, per key** (trace of one warm run: key time, answer arrival, frame start and
  end, nodes built and pieces rendered per frame). The page's answer to each key (the input's new
  value) arrives 3.3 to 5 ms after the key. A sample then waits for the next frame tick and one more
  frame, so it is quantised to the 16.0 ms ticks. Keys every 120 ms are 7.5 frames apart, so they
  land at two alternating phases half a frame apart: samples alternate two classes 8 ms apart
  (24/32 here, 25/33 after the fixes below). The median of the keys after the first is whichever
  class holds 4 of the 7 keys in most runs, which the start phase decides. A key whose answer
  misses the tick by a millisecond or so pays a whole frame; frame CPU barely matters once it is
  under the gap to the next tick.
- **What the frames did.** The first key hides Favorites and Your games, so the grid moves up and
  all 369 card pieces render again (F4): frames of 1000 to 3000 nodes, 225 to 369 pieces each. The
  first key also switched the input modality, which made GPUI refresh the window and replay no
  cached view. On the keys after it, about 90 pieces rendered again in every frame (the 695-node
  median): a card that moved between grid rows came out a pixel taller or shorter (its box
  stretched to a different row, snapped to whole pixels), and a piece whose size changed
  re-measured every card beside it in the grid, which flipped others back. Up to 600 such marks
  per key; none was a real change.
- **Tried and dropped (first round).** Leaving the input modality out of the pieces' page-wide
  inputs was slower in a 3 + 3 run A/B (first key 57 to 65 ms against 48). That A/B is not
  meaningful: GPUI's refresh on the modality switch replayed no cached view either way. It is in
  the review fixes below, together with the GPUI change that makes it count.

### Review fixes (Linux, `m3-linux-t11b`)

KarUI `6bdb290` (the review fixes, on `e8563a9`; benched from that tree before the commit):

- The vendored GPUI no longer refreshes the window on focus, blur or an input-modality switch; it
  only redraws, so cached views are replayed (`docs/notes/vendor-gpui.md`). The host redraws what
  those change itself: the pieces holding the old and new focused nodes, the hovered node's
  ancestors on a modality switch, and the pieces whose `group-` styles follow them. The input
  modality is no longer a page-wide piece input.
- A piece re-measures its grid or flex siblings only when its own unsnapped height changed (the
  probe's intrinsic height), not when its box changed by a snapped pixel or a row stretch.
- The frame profile times the per-frame piece work (`pieces`: begin-frame marking, keeping
  reused pieces' state, placing pieces, the bounds fix-up) and counts pieces rendered. Keeping
  reused pieces' state no longer copies their node sets each frame (one shared set, rebuilt only
  when a piece records), and the bounds fix-up skips a piece put back at the same place with no
  render since.

**Conditions.** As above, `BENCH_LINUX t11b`, then a repeat. Load average at start / end: 1.78 /
0.57 (`results/m3-linux-t11b`); repeat 0.58 / 0.66 (`results/m3-linux-t11b-repeat`). 6 of 6
runs completed on both engines in both.

| Measure | Task 11 | Task 11 repeat | Review fixes | Review fixes repeat | Electron (fixes run) | Speed gate (fixes run) |
|---|---|---|---|---|---|---|
| launch to first screen (ms) | 475.5 | 473.5 | 474.0 | 470.5 | 469.5 | PASS 1.010 |
| memory (MB, PSS, warm) | 169.3 | 168.9 | 170.1 | 170.3 | 352.1 | PASS 0.483 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 2 | 4 | 0 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 32.6 | 32.4 | 33.5 | 31.4 | 27.6 | **FAIL** (bar 27.6, half-gap line 30.2) |
| typing p95 (ms) | 48.7 | 48.3 | 42.2 | 57.8 | 33.2 | **FAIL** (bar 41.5, half-gap line 41.7) |
| first key (ms, 6 runs) | 48 to 65 | 48 to 49 | 41 to 58 | 37 to 58 | | |
| later keys: median (ms) | 32.2 | 32.3 | 33.2 | 28.3 | | |

| Part (medians per frame) | Scroll, Task 11 | Scroll, fixes | Typing, Task 11 | Typing, fixes |
|---|---|---|---|---|
| frames | 360 | 360 | 184 | 180 |
| style (ms) | 0.54 | 0.54 | 0.19 | 0.10 |
| build (ms) | 5.23 | 4.77 | 2.09 | 0.78 |
| layout (ms) | 4.14 | 3.51 | 1.97 | 0.97 |
| paint (ms) | 1.50 | 1.50 | 0.53 | 0.22 |
| present (ms) | 1.16 | 1.19 | 1.16 | 1.16 |
| of which pieces (ms) | | 0.56 | | 0.40 |
| pieces rendered | | 369 | | 2 |
| nodes built | 3051 | 3051 | 695 | 61 |

The repeat's profile reads the same within 0.02 ms (typing 61 nodes, 3 pieces).

**Verdict (warm, against the A0 baseline): NO-GO** (typing median and p95, both runs).

- **Typing frames now do almost nothing.** A typing frame builds 61 nodes (the search field and
  its chrome) and renders 2 pieces, with 2.1 ms of CPU against 4.8 at `t11` and 7.7 at Task 7. The
  samples did not follow, because they are tick-quantised (above): the later keys still split into
  ~25 and ~33 ms classes, and the median moves between 28.3 and 33.2 with the run's start phase.
  Electron's samples drift across the frame instead (its keys are 7.2 frames apart), from 33 down
  to 18 ms within a run, so its median sits near the middle (27.6). The mean of the later keys,
  which does not depend on which class wins, is 30.6 ms (`t11b`) and 29.5 ms (repeat), against
  Electron's 25.7 and 25.5.
- **The first key** still re-renders all 369 cards: hiding Favorites and Your games moves the grid
  (F4), a 3011-node frame with 9.6 ms of layout. When that frame misses its tick the key takes 57
  to 58 ms, otherwise 41 to 42 ms; that is the p95 (42.2 against 57.8 between the two runs).
  Only a moved piece that can be replayed (Task 12) removes it.
- **Per-piece overhead.** With all 369 pieces rendered in every scroll frame, the piece machinery
  costs 0.56 ms per frame on Linux (it was about 0.65 ms on a 369-card test page before the fixes,
  measured with a scratch timer). Scroll build fell 0.46 ms and layout 0.63 ms. So at about 3× per
  node on Titan, the overhead is roughly 1.7 ms of the ~8 ms by which Titan's cache-missing scroll
  frames grew (32 against 24 ms); the rest is the cache miss itself: each piece's own builder,
  record and Taffy layout, and the probe's second layout of each measured card.


### Review round 2 (Linux, `m3-linux-t11c`)

KarUI `3540b64` (on `0a9c25f`, the Titan log; benched from that tree before the commit).

- **A piece that changes width re-measures its siblings again.** Round 1's rule (only a change in
  a piece's own unsnapped height counts) missed a piece that gets wider or narrower without
  getting taller: in a flex row, or a grid with content-sized columns, the siblings take a new
  width but kept their old minimum height, so wrapped text could overflow. A width change of more
  than a pixel now counts too, and marks every sibling; a height change counts above half a pixel.
- **Cached boxes take the exact size their piece was measured at.** The 1829-node, 222-piece frame
  two frames after key 0, in every `t11b` run, was a correction frame. Key 0 moves the grid, 28 to
  31 cards come into image range and are measured, and the next frame caches them again, but at a
  different height: the cached box took the measured height snapped to device pixels (and the
  probe measured at the snapped width, which moves a 3:4 cover's height between 261 and 262.3 px
  for a 162 or 163 px column), so every card after them moved by a pixel and rendered again. The
  vendored GPUI now gives a cached box exact lengths (`Style::exact_width`, `exact_height`,
  `exact_min_height`, not snapped in Taffy) and reads a node's unsnapped layout size
  (`Window::unsnapped_layout_size`), and the probe measures at the unsnapped width. A measured piece
  records its unsnapped size, and its cached box takes it. That frame is gone: two frames after key
  0 now render the 30 measured cards' second render (Task 9 M1), 287 nodes. The pre-key frames that
  re-rendered 229 cards at `t11b` (frames 0 and 1 of the typing phase, the same correction after the
  scroll phase) now render 30. These frames are not moves Task 12 could replay: the layout itself
  changed between the two renders.
- **The 182-piece frame pairs** did not come back: none in the 12 `t11c` runs or 6 traced runs
  (against 4 of 12 at `t11b`), and the traced runs show no page batch but the input's value during
  typing. They had the shape of the same correction (a card's own height measured at a snapped
  width changed with its column, and round 1's rule re-measured its row), not of a search answer;
  this is inferred from their disappearance, not caught in a trace.
- **The 2 to 4 pieces each typing frame renders** are cover images finishing their decode. Key 0's
  move brings about 30 cards into the lazy-load range; their covers decode one or two per frame,
  and each finished image marks its card's piece (it must paint the picture): measured in that
  frame, cached again in the next (Task 9 M1), so one or two cards in each of two frames. About 30
  nodes a frame, 0.4 ms of piece work. Not a defect; a cover that keeps its box could skip the
  measure, a possible later saving.

**Conditions.** As above, `BENCH_LINUX t11c`, then a repeat. Load average at start / end: 1.20 /
0.40 (`results/m3-linux-t11c`); repeat 0.40 / 0.50 (`results/m3-linux-t11c-repeat`). 6 of 6 runs
completed on both engines in both.

| Measure | Round 1 (`t11b`) | Round 1 repeat | Round 2 (`t11c`) | Round 2 repeat | Electron (`t11c`) | Speed gate (`t11c`) |
|---|---|---|---|---|---|---|
| launch to first screen (ms) | 474.0 | 470.5 | 475.0 | 469.0 | 469.0 | PASS 1.013 |
| memory (MB, PSS, warm) | 170.1 | 170.3 | 169.5 | 171.0 | 351.8 | PASS 0.482 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 33.5 | 31.4 | 28.4 | 30.4 | 27.5 | **HALF-GAP** (bar 27.5, half-gap line 30.2); repeat FAIL |
| typing p95 (ms) | 42.2 | 57.8 | 46.8 | 62.5 | 32.5 | **FAIL** (bar 40.6, half-gap line 41.7) |
| first key (ms, 6 runs) | 41 to 58 | 37 to 58 | 45 to 63 | 46 to 65 | | |
| later keys: median / mean (ms) | 33.2 / 30.6 | 28.3 / 29.5 | 28.0 / 27.0 | 28.7 / 28.4 | 25.6 / 25.6 | |

Frame profile medians read as round 1 within 0.1 ms (scroll build 4.72, layout 3.51, of which
pieces 0.57; typing 61 nodes, 3 pieces).

**Verdict (warm, against the A0 baseline): NO-GO** on typing p95 in both runs and the median in the
repeat; the `t11c` median makes the half-gap line.

- **Later keys.** The two tick classes are 22 and 30 ms now (25 and 33 at `t11b`): the cheaper
  frames before the first key changed the phase the keys land at. Their mean fell 2 to 3 ms (27.0
  and 28.4 against 30.6 and 29.5), 1.4 to 2.7 ms above Electron's. Samples of about 38 ms in 5 of
  12 runs are mostly key 1 (4 of them), which arrives while key 0's 3011-node frame (16 ms of CPU)
  still runs; the fifth (key 3, 38.3 ms) is not explained by these traces.
- **The first key** reads 45 to 46 ms, or 62 to 65 when its 3011-node frame misses a tick: the same
  frame as before (all 369 cards moved, F4), now on the other side of the phase. It is the p95, and
  Task 12 (replaying a moved piece) is what removes it.

Titan: pending (controller).

## 2026-12-26: Task 11 on Titan (before the review fixes)

`BENCH_TITAN t11` at e8563a9 (pieces on, before fix round 1's `6bdb290`). 6 warm runs per engine with the
A0 Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result | Task 7 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 700.0 | 684.0 | PASS (1.023) | 680.0 |
| memory (MB) | 163.0 | 352.5 | PASS (0.462) | 159.8 |
| scroll frame median (ms) | 41.2 | 16.7 | FAIL (half-gap line 27.9) | 34.0 |
| long frames (of 360) | 354 | 0 | FAIL (half-gap line 179.5) | 348 |
| typing median (ms) | 35.3 | 25.3 | HALF-GAP (line 43.7) | 54.2 |
| typing p95 (ms) | 124.2 | 32.8 | FAIL (half-gap line 77.5) | 98.6 |

Frame profile (medians per frame):

| | Scroll | Typing |
|---|---|---|
| style (ms) | 1.61 | 0.39 |
| build (ms) | 12.95 | 3.44 |
| layout (ms) | 13.03 | 4.21 |
| paint (ms) | 6.42 | 0.68 |
| present (ms) | 0.66 | 0.54 |
| nodes built | 3051 | 69 |

Typing frames now rebuild 69 nodes instead of about 3,000. Their CPU time fell from about 21 ms to 8 ms,
and the typing median closed more than half its gap. The p95 is the first key, where focus, the modality
switch and the grid moving all re-render every card; fix round 1 targets that. Scroll got worse: every
wheel step moves every card, so each card misses GPUI's cache (ruling F4), and a missed piece costs more
than building it in place. Task 12's moved-origin replay is the fix. Titan after fix round 1 is measured
with Task 12's run.

## 2026-12-26: Task 11 fix round 1 on Titan

`BENCH_TITAN t11b` at 0a9c25f, which has fix round 1 (`6bdb290`: focus and modality keep cached pieces, cheaper per-piece work, a sibling re-measures only when a card's own height changes). It doesn't have round 2 (`3540b64`). 6 warm runs per engine with the A0 Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result | t11 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 694.0 | 715.0 | PASS (0.971) | 700.0 |
| memory (MB) | 162.9 | 351.8 | PASS (0.463) | 163.0 |
| scroll frame median (ms) | 36.5 | 16.7 | FAIL (half-gap line 27.9) | 41.2 |
| long frames (of 360) | 354 | 0 | FAIL (half-gap line 179.5) | 354 |
| typing median (ms) | 36.2 | 28.5 | HALF-GAP (line 43.7) | 35.3 |
| typing p95 (ms) | 88.6 | 33.0 | FAIL (half-gap line 77.5) | 124.2 |

Frame profile (medians per frame):

| | Scroll | Typing |
|---|---|---|
| style (ms) | 1.44 | 0.30 |
| build (ms) | 11.50 | 2.21 |
| layout (ms) | 10.05 | 3.12 |
| paint (ms) | 6.28 | 0.65 |
| present (ms) | 0.65 | 0.56 |
| pieces rendered | 369 | 2 |
| nodes built | 3051 | 55 |

The p95 fell by 36 ms once focus and the modality switch stopped re-rendering every card. What remains is the
first key: hiding two sections moves the grid, so all 369 cards render again. Cheaper per-piece work cut 4.7 ms
off the scroll median. Both the first key and scroll need moved pieces to be replayed (Task 12).

## 2026-12-26: Task 12, a moved cached piece is replayed at its new origin (Linux)

KarUI `5be7388` (on `a9c7e5d`; benched from that tree before a doc-comment fix). The vendored GPUI
replays a cached view that moved when what of it shows is the same relative to its origin: the
same size, a whole number of device pixels moved, the same visible part of its unclipped extent
and of its hitboxes, and nothing absolute in it (input handler, deferred draw, path, blur layer,
transformed or animated sprite). Hitboxes and primitives move with the replay
(`docs/notes/vendor-gpui.md`). The host puts a replayed piece's nodes at its new origin and checks
its lazy images' range (`piece::Fixup`). HML `c6b247d`, Electron 44.8.0, same staged apps as A0.

**Conditions.** As Task 11: headless cage session, `BENCH_LINUX t12` (6 warm runs per engine,
`--baseline bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end:
2.47 / 0.67 (`results/m3-linux-t12`; above 1 from the release build that had just finished, under
the protocol's 4); repeat 0.67 / 1.03 (`results/m3-linux-t12-repeat`). 6 of 6 runs completed on
both engines in both.

| Measure | Before (Task 11 round 2, `t11c`) | Before repeat | Task 12 | Task 12 repeat | Electron (`t12`) | Speed gate (`t12`) |
|---|---|---|---|---|---|---|
| launch to first screen (ms) | 475.0 | 469.0 | 475.0 | 473.0 | 467.0 | PASS 1.017 |
| memory (MB, PSS, warm) | 169.5 | 171.0 | 169.4 | 169.6 | 352.2 | PASS 0.481 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 28.4 | 30.4 | 30.7 | 28.7 | 27.2 | **FAIL** (bar 27.2, half-gap line 30.2); repeat HALF-GAP |
| typing p95 (ms) | 46.8 | 62.5 | 43.4 | 43.4 | 33.1 | **FAIL** (bar 41.4, half-gap line 41.7) |
| first key (ms, 6 runs) | 45 to 63 | 46 to 65 | 43.2 to 43.5 | 42.7 to 43.6 | 32.0 to 33.3 | |
| later keys: median / mean (ms) | 28.0 / 27.0 | 28.7 / 28.4 | 28.4 / 30.3 | 28.4 / 29.3 | 25.7 / 25.6 | |

### Frame profile (KarUI, medians per frame)

| Part | Scroll, `t11c` | Scroll, `t12` | Typing, `t11c` | Typing, `t12` |
|---|---|---|---|---|
| frames | 360 | 360 | 169 | 182 |
| style (ms) | 0.53 | 0.15 | 0.10 | 0.10 |
| build (ms) | 4.72 | 1.26 | 0.79 | 0.80 |
| layout (ms) | 3.51 | 1.71 | 1.00 | 0.99 |
| paint (ms) | 1.58 | 0.42 | 0.22 | 0.23 |
| present (ms) | 1.20 | 1.17 | 1.16 | 1.15 |
| of which pieces (ms) | 0.57 | 0.52 | 0.42 | 0.43 |
| pieces rendered | 369 | 42 | 3 | 3 |
| nodes built | 3051 | 413 | 61 | 61 |
| CPU: style + build + layout + paint (ms) | 10.34 | 3.54 | 2.11 | 2.12 |

| First key's frame (typing frame 4, every run) | `t11c` | `t12` | `t12` repeat |
|---|---|---|---|
| nodes built | 3011 | 2391 | 2391 |
| pieces rendered | 369 | 292 | 292 |
| CPU (ms, range over 6 runs) | 15.7 to 16.2 | 11.7 to 12.7 | 11.4 to 11.9 |
| of which layout (ms) | 8.7 to 9.1 | 5.8 to 6.3 | 5.7 to 5.9 |

The repeat's scroll profile reads the same within 0.02 ms (413 nodes, 42 pieces); its typing frames
build 53 nodes and render 2 pieces.

**Verdict (warm, against the A0 baseline): NO-GO** on typing p95 in both runs (1.7 ms over the
half-gap line) and the median in the `t12` run; the repeat's median makes the half-gap line.
Scroll, long frames, launch and memory pass.

- **Scroll frames do a third of the work.** A wheel step renders 42 pieces (413 nodes) instead of all
  369 (3051), and the frame's CPU fell from 10.3 to 3.5 ms. Of the 42, about 15 are cards whose
  visible part changed (cut by the scroller's edge, coming into view or leaving it, counted with a
  scratch build that logged each cache miss). The other ~27 are cards marked by the host: a 120 px
  step brings about one row into the lazy-image range and takes one out of the keep range, and each
  such card is drawn again to request or release its cover, measured and then cached again (Task 9
  M1's double render), plus covers finishing their decode. Linux was already at the 16.0 ms frame,
  so the median does not move here; Titan's scroll frames were CPU-bound (25 ms of CPU at Task 7, more
  since Task 11's cache misses) and are where this should show.
- **The first key** no longer misses a tick: 42.7 to 43.6 ms in all 12 runs, against 45 to 65 ms
  (the 62 to 65 ms class is gone), so the p95 is steady at 43.4 instead of 46.8 / 62.5. Its frame
  still renders 292 of the 369 cards. The scratch build's log says why: those cards are 1 px taller
  or shorter after the move (261 against 262 px, 280 against 281). Hiding Favorites and Your games
  moves the grid up by a distance that is not a whole number of pixels (their cards' heights are
  fractional: a 3:4 cover in a 162.67 px column), so every grid row lands at a different fraction
  of a pixel and snaps to a different whole-pixel height. A card whose box changed size lays out differently and must render
  again for the screen to be exact; only the 77 cards whose snapped height held are replayed. Making
  the grid move by whole pixels (for instance cached boxes and the probe agreeing on a height
  rounded to device pixels, or snapping grid rows) is a separate change.
- **Typing median.** Later keys still fall into the two tick classes (22 and 30 ms); which class
  holds 4 of 7 keys decides the median, and it moves between runs as before (`t11c` 28.4 / 30.4,
  `t12` 30.7 / 28.7). Typing frames themselves are unchanged (61 nodes, 2.1 ms of CPU).

### Review fix: a moved card whose place under the pointer changed renders (`t12b`)

KarUI `1b4bc30`. A moved replay kept the hover styles of the frame it was recorded in, so a card
scrolled under a still pointer kept its old look until the pointer moved. Now a cached view records
where the pointer was relative to it (when over its hitboxes) and renders instead of replaying when
that changed: at most the card the pointer leaves and the one it comes over, per frame
(`docs/notes/vendor-gpui.md`). One run, `BENCH_LINUX t12b` (`results/m3-linux-t12b`), same
conditions; load average at start / end 0.87 / 0.28; 6 of 6 runs on both engines.

| Measure | Task 12 (`t12`) | Task 12 repeat | Review fix (`t12b`) | Electron (`t12b`) | Speed gate (`t12b`) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 475.0 | 473.0 | 478.5 | 470.5 | PASS 1.017 |
| memory (MB, PSS, warm) | 169.4 | 169.6 | 168.5 | 351.3 | PASS 0.480 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 1 | PASS (bar 5) |
| typing median (ms) | 30.7 | 28.7 | 28.4 | 28.1 | HALF-GAP (bar 28.1, half-gap line 30.2) |
| typing p95 (ms) | 43.4 | 43.4 | 43.7 | 32.9 | **FAIL** (bar 41.1, half-gap line 41.7) |
| first key (ms, 6 runs) | 43.2 to 43.5 | 42.7 to 43.6 | 43.5 to 43.9 | 32.2 to 33.0 | |
| scroll frame: pieces rendered / nodes built (median) | 42 / 413 | 42 / 413 | 42.5 / 419 | | |
| scroll frame CPU (ms, median) | 3.54 | | 3.56 | | |
| first key's frame: nodes / pieces / CPU (ms) | 2391 / 292 / 11.7 to 12.7 | 2391 / 292 / 11.4 to 11.9 | 2391 / 292 / 11.7 to 12.4 | | |

**Verdict: NO-GO** on typing p95, as before; the median makes the half-gap line. The scroll path
costs the same. The drive's wheel events sit at the grid's centre, so the card under the pointer
renders on every step (the pointer is at a different place in it), with the one it leaves when the
step crosses a card's edge: half a piece and 6 nodes a frame more in the median.

Titan: pending (controller).

## 2026-12-26: Task 12 on Titan

`BENCH_TITAN t12` at 1c70042: moved-origin replay, before fix round 1's hover check (`1b4bc30`), which
renders the one or two cards whose relation to the pointer changed. 6 warm runs per engine with the A0
Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result | t11b KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 698.5 | 694.5 | PASS (1.006) | 694.0 |
| memory (MB) | 162.3 | 352.9 | PASS (0.460) | 162.9 |
| scroll frame median (ms) | 16.7 | 16.7 | HALF-GAP (equal to the bar at display precision) | 36.5 |
| long frames (of 360) | 0 | 0 | PASS | 354 |
| typing median (ms) | 37.8 | 27.8 | HALF-GAP (line 43.7) | 36.2 |
| typing p95 (ms) | 73.3 | 32.9 | HALF-GAP (line 77.5) | 88.6 |

**Verdict (warm, gating): HALF-GAP.** This is the first Titan run that isn't NO-GO: every row passes or has
closed at least half its gap to Electron. Cold is NO-GO (reported, not gating).

Frame profile (medians per frame):

| | Scroll | Typing |
|---|---|---|
| style (ms) | 0.49 | 0.32 |
| build (ms) | 3.54 | 2.35 |
| layout (ms) | 5.20 | 3.53 |
| paint (ms) | 1.26 | 0.74 |
| present (ms) | 0.63 | 0.62 |
| pieces rendered | 40 | 2 |
| nodes built | 398 | 61 |

Scroll frames render 40 cards instead of 369. CPU per scroll frame fell from about 28 ms to 10.5 ms, so
Titan now scrolls at the display rate. The typing p95 is still the first key: a sub-pixel move of the grid
snaps card heights, and 292 cards render again. Task 12b takes that on.

## 2026-12-26: Task 12b, a sub-pixel move of a container replays its cached cards (Linux)

KarUI `e09e070` (on `7de85d0`). The vendored GPUI snaps a cached view's box, and the host's measured
piece root, from its parent's snapped origin together with its siblings
(`Window::snap_layout_to_parent`), instead of in window coordinates. A grid moved by a fraction of a
device pixel then moves its cards by whole device pixels at the same snapped size, so Task 12's
moved-origin replay applies (`docs/notes/vendor-gpui.md`). HML `c6b247d`, Electron 44.8.0, same staged
apps as A0.

**Conditions.** Headless cage session, `BENCH_LINUX t12c` (6 warm runs per engine,
`--baseline bench/baselines/m3-a0-linux.json`), pinned to CPUs 0-3. Load average at start / end:
2.35 / 1.04 (`results/m3-linux-t12c`; above 1 from the release build just before, under the
protocol's 4); repeat 0.84 / 0.44 (`results/m3-linux-t12c-repeat`). 6 of 6 runs completed on both
engines in both.

| Measure | Before (Task 12 fix, `t12b`) | Task 12b (`t12c`) | Task 12b repeat | Electron (`t12c`) | Speed gate (`t12c`) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 478.5 | 482.5 | 469.5 | 467.5 | PASS 1.032 |
| memory (MB, PSS, warm) | 168.5 | 169.4 | 169.4 | 351.8 | PASS 0.482 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 0 | PASS (bar 5) |
| typing median (ms) | 28.4 | 28.6 | 31.0 | 27.2 | HALF-GAP (bar 27.2, half-gap line 30.2); repeat **FAIL** |
| typing p95 (ms) | 43.7 | 43.7 | 43.8 | 32.9 | **FAIL** (bar 41.1, half-gap line 41.7) |
| first key (ms, 6 runs) | 43.5 to 43.9 | 42.5 to 43.9 | 30.9, then 43.4 to 44.0 | 31.8 to 33.1 | |
| later keys: median / mean (ms) | 28.3 / 28.6 | 28.5 / 29.2 | 28.6 / 30.0 | | |

### Frame profile (KarUI, medians per frame)

| Part | Scroll, `t12b` | Scroll, `t12c` | Typing, `t12b` | Typing, `t12c` |
|---|---|---|---|---|
| frames | 360 | 360 | 181 | 189 |
| style (ms) | 0.15 | 0.15 | 0.10 | 0.09 |
| build (ms) | 1.28 | 1.27 | 0.79 | 0.78 |
| layout (ms) | 1.71 | 1.73 | 0.96 | 0.99 |
| paint (ms) | 0.42 | 0.43 | 0.22 | 0.22 |
| present (ms) | 0.82 | 0.81 | 0.86 | 0.87 |
| of which pieces (ms) | 0.53 | 0.52 | 0.42 | 0.42 |
| pieces rendered | 42 | 42 | 2 | 2 |
| nodes built | 419 | 419 | 61 | 61 |
| CPU: style + build + layout + paint (ms) | 3.56 | 3.58 | 2.07 | 2.08 |

| First key's frame (the frame that hides Favorites and Your games) | `t12b` | `t12c` | `t12c` repeat |
|---|---|---|---|
| nodes built | 2391 | 263 | 263 to 271 |
| pieces rendered | 292 | 28 | 28 to 29 |
| CPU (ms, range over 6 runs) | 11.7 to 12.4 | 3.2 to 3.4 | 3.1 to 3.3 |
| of which layout (ms) | 5.7 to 6.2 | 1.6 to 1.7 | 1.6 to 1.7 |

**Verdict (warm, against the A0 baseline): NO-GO** on typing p95 in both runs (43.7 / 43.8 against
the half-gap line 41.7), and the repeat's median. Scroll, long frames, launch and memory pass.

- **The first key's frame does a quarter of the work.** It renders 28 pieces and builds 263 nodes in
  3.2 ms of CPU, against 292, 2391 and 12 ms. The 28 are the cards whose visible part changed: the
  grid moves up by the two sections' height, so about two rows come into view, plus the card under
  the pointer. Every card that stays fully in view, or out of view, is replayed. The two frames after
  it render about 31 pieces each, as before this change: cards entering the lazy-image range are
  drawn again to request their covers (Task 12's concern 2).
- **The first key's time didn't move: 43.4 to 44.0 ms in 11 of 12 runs.** The cache misses weren't
  what put it over the line. The sample spans the key, the page's round trip (React on the
  renderer thread), the frame that draws the new value and the next frame, on a 16.0 ms frame clock.
  A 43.7 ms sample means the value was drawn in the second tick after the key. Its frame's CPU fell
  from 12 to 3 ms with no change in the sample, so the time before that frame is the page's answer
  arriving after the first tick. In the one repeat run where the answer made the first tick, the
  first key took 30.9 ms, under Electron's 31.8 to 33.1. What's left is the first key's round trip
  (React hiding two sections of cards), not the frame.
- **Typing median.** Later keys still fall into the 20 and 28 ms tick classes, and which class
  holds 4 of 7 keys decides the median, as in every run since Task 11. The typing frames are
  unchanged: 61 nodes and 2.1 ms of CPU.

Titan: pending (controller).

## 2026-12-26: Task 13, animations repaint only their own nodes (Linux)

KarUI `687f1ff` (on `ffbb1c2`). A node with a running animation or transition is a piece root, and a
frame that changes only how it paints asks for a paint-only frame
(`Window::request_paint_frame`). The vendored GPUI draws the root view as a cached view and, on a
draw whose only notifications are paint-only frames, replays the root's last output around the
holes and draws only the root's child views they are in (`docs/notes/vendor-gpui.md`). Nodes under
`display: none` don't animate. HML `c6b247d`, same staged apps as A0.

### Task 13 (Linux): idle CPU

`karui-bench --idle-cpu` on `target/stage-pulse`, 3 runs, 20 s window, 15 s after launch, unpinned
(as A0), headless cage session started by the bench (private runtime dir and D-Bus), nothing else
building. The desktop had a game running (about 1.3 cores busy), so load was higher than A0's.

| Build | CPU (% of one core), 3 runs | Median | Load average (start / end) |
|---|---|---|---|
| A0 (`60e0a2f`) | 88.5, 89.7, 88.7 | 88.7 | 1.3-1.6 |
| Before Task 13 (`ffbb1c2`) | 17.5, 16.4, 16.6 | 16.6 | |
| **Task 13 (`687f1ff`)** | 8.8, 8.8, 8.6 | **8.8** | 2.61 / 2.41 |

**Result: FAIL against the 5% bar** (HALF-GAP against A0: under the half-gap line 46.9). Every
pulse frame now splices (no root render, no whole-tree pass; 1 node built). An earlier build of
the same change measured 9.0, 7.7, 8.0 (median 8.0) under similar load.

Where the 8.8% goes (one splice frame, ~62 a second, from temporary timers not committed): about
0.35 ms to copy the root's prepaint state around the hole (dispatch nodes 0.09, line layouts 0.13,
element state keys 0.05, the rest), 0.14 ms to replay its paint, 0.29 ms in the frame's finish
(moving 7,600 element states, sorting the scene) and 0.07 ms clearing the old frame; the hole itself
takes 0.03 ms. Present is about 1 ms of wall time. GPUI rebuilds each frame from the last one, so
these costs follow the whole page (3,800 dispatch nodes, 2,300 hitboxes, 7,600 element states), not
the dot. Reaching 5% needs the last frame patched in place (or the pulse ticking under 60 Hz), not
done here.

### Speed rows (`BENCH_LINUX t13`)

The root's change touches every frame, so the speed gate was run: 6 warm runs per engine, pinned to
CPUs 0-3, `results/m3-linux-t13`, load average 4.90 / 2.78 (the game above; over the protocol's 4
at start). 6 of 6 runs completed on both engines.

| Measure | Task 12b (`t12c`) | Task 12b repeat | Task 13 (`t13`) | Electron (`t13`) | Speed gate (`t13`) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 482.5 | 469.5 | 488.0 | 491.5 | PASS 0.993 |
| memory (MB, PSS, warm) | 169.4 | 169.4 | 175.0 | 364.7 | PASS 0.480 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 1 | PASS (bar 5) |
| typing median (ms) | 28.6 | 31.0 | 31.6 | 27.2 | **FAIL** (bar 27.2, half-gap line 30.2) |
| typing p95 (ms) | 43.7 | 43.8 | 43.6 | 33.2 | **FAIL** (bar 41.5, half-gap line 41.7) |

| Part (medians per frame) | Scroll, `t12c` | Scroll, `t13` | Typing, `t12c` | Typing, `t13` |
|---|---|---|---|---|
| build (ms) | 1.27 | 1.32 | 0.78 | 0.76 |
| layout (ms) | 1.73 | 1.91 | 0.99 | 1.11 |
| paint (ms) | 0.43 | 0.48 | 0.22 | 0.26 |
| pieces rendered | 42 | 42 | 2 | 2 |
| nodes built | 419 | 419 | 61 | 61 |

**Verdict: NO-GO, as before Task 13** (typing p95, and the median's tick class, which moved between
runs before too). Scroll, long frames and launch are unchanged. Memory is up 5.6 MB and the root
render frames' layout and paint are up 0.1-0.2 ms (the cached root's bookkeeping, measured under
the higher load; a first run before a span-recording fix had layout 2.07 / 1.27 and memory 176.0).

### Task 13 fix round 1 (Linux): idle CPU on a quiet machine

KarUI `3bd31c1`. Besides the review fixes (group hitboxes restored in holes, no piece changes while
a button is down), a spliced frame now keeps last frame's element states and line layouts whole
(swapped maps and key-only line reuse) instead of moving 7,600 states and every line layout key by
key. Same bench and flags as above, unpinned. No game or build was running (checked with `ps`).
Load average 0.80 at the start of the first set, 1.11 at the start of the second (just after the
release build) and 1.04 at its end.

| Build | CPU (% of one core), 3 runs | Median | Result |
|---|---|---|---|
| `3bd31c1` | 4.1, 4.1, 4.0 | **4.1** | **PASS** (bar 5) |
| `3bd31c1` (rebuilt, repeat) | 4.1, 4.1, 4.0 | 4.1 | PASS |

Where a pulse frame's CPU goes (main-thread CPU time, from temporary timers not committed, measured
under the game's load, so read the shares, not the sum):
- the draw: 0.44 ms. That is copying the root's dispatch nodes, hitboxes and element state keys
  around the hole, replaying its scene and clearing the old frame; the hole itself is 0.03 ms;
- the present: 0.43 ms (the wgpu renderer encoding the whole scene);
- outside both: 0.05 ms (the frame callback and the event loop).

Every other thread was idle (`/proc/<pid>/task`: the JS, renderer, IPC and disk threads at 0.0%),
and system time was 0.3 points of the 7%. With the swapped maps, the frame's finish went from
0.29 ms to 0.007 ms and the line-layout copy from 0.13 ms to almost nothing. The earlier 8.8% was
under the game's load; on the same loaded machine this build measured 6.0%.

The draw still copies the root's frame state around the hole, so its cost grows with the page.
Patching the last frame in place would remove most of the draw's 0.44 ms, but not the present's.
Not done, since the bar is met.

### Speed rows after fix round 1 (`BENCH_LINUX t13b`)

6 warm runs per engine, pinned to CPUs 0-3, `results/m3-linux-t13b`. Load average 1.04 at the start,
1.36 at the end. 6 of 6 runs completed on both engines.

| Measure | Task 12b (`t12c`) | Task 13 (`t13`, loaded) | Fix round 1 (`t13b`) | Electron (`t13b`) | Speed gate (`t13b`) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 482.5 | 488.0 | 489.0 | 481.5 | PASS 1.016 |
| memory (MB, PSS, warm) | 169.4 | 175.0 | 172.4 | 365.4 | PASS 0.472 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 1 | PASS (bar 5) |
| typing median (ms) | 28.6 | 31.6 | 28.3 | 27.2 | HALF-GAP (bar 27.2, half-gap line 30.2) |
| typing p95 (ms) | 43.7 | 43.6 | 43.6 | 32.6 | **FAIL** (bar 40.8, half-gap line 41.7) |

| Part (medians per frame) | Scroll, `t12c` | Scroll, `t13b` | Typing, `t12c` | Typing, `t13b` |
|---|---|---|---|---|
| build (ms) | 1.27 | 1.28 | 0.78 | 0.75 |
| layout (ms) | 1.73 | 1.78 | 0.99 | 1.02 |
| paint (ms) | 0.43 | 0.44 | 0.22 | 0.23 |
| pieces rendered | 42 | 42 | 2 | 3 |
| nodes built | 419 | 419 | 61 | 61 |

**Verdict: NO-GO, as before Task 13** (on typing p95). On a quiet machine the speed rows match
Task 12b: the cached root adds about 0.05 ms of layout to a root render, and 3 MB of memory. The
larger differences in the `t13` run came from the game's load.

Titan: pending (controller).

## 2026-12-26: Task 12b on Titan

`BENCH_TITAN t12c` at ffbb1c2 (a sub-pixel container move replays its cards). 6 warm runs per engine with
the A0 Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result | t12 KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 681.0 | 693.0 | PASS (0.983) | 698.5 |
| memory (MB) | 163.8 | 352.5 | PASS (0.465) | 162.3 |
| scroll frame median (ms) | 16.7 | 16.7 | HALF-GAP (equal to the bar at display precision) | 16.7 |
| long frames (of 360) | 0 | 0 | PASS | 0 |
| typing median (ms) | 37.9 | 23.5 | HALF-GAP (line 43.7) | 37.8 |
| typing p95 (ms) | 54.5 | 32.4 | HALF-GAP (line 77.5) | 73.3 |

**Verdict (warm, gating): HALF-GAP.** Cold is NO-GO (reported, not gating).

On Linux the first key didn't get faster when its frame's CPU dropped from 12 ms to 3.2 ms, because Linux
frames already fit inside a tick. On Titan, where that frame cost about three times as much, the typing p95
fell by 19 ms. Typing on both platforms is now bounded by what happens before the frame: the round trip to
the page, React's work and applying the batch. Task 15's trace splits those up.

## 2026-12-26: Task 13 on Titan

`BENCH_TITAN t13` at 30977b0 (the root is drawn as a cached view; animation frames redraw only their
piece). 6 warm runs per engine with the A0 Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result | t12c KarUI |
|---|---|---|---|---|
| launch to first screen (ms) | 700.0 | 708.5 | PASS (0.988) | 681.0 |
| memory (MB) | 162.2 | 352.1 | PASS (0.461) | 163.8 |
| scroll frame median (ms) | 16.9 | 16.7 | HALF-GAP (line 27.9) | 16.7 |
| long frames (of 360) | 0 | 0 | PASS | 0 |
| typing median (ms) | 37.6 | 27.8 | HALF-GAP (line 43.7) | 37.9 |
| typing p95 (ms) | 51.6 | 33.1 | HALF-GAP (line 77.5) | 54.5 |

**Verdict (warm, gating): HALF-GAP.** Cold is NO-GO (reported, not gating). The cached root
changed nothing measurable on the speed rows: the scroll median is within 0.2 ms, and the frame profile
matches t12c within 0.35 ms per phase. Titan has no idle gate. Linux idle passed at 4.1% of a core
(see Task 13's Linux section).

## 2026-12-26: Task 15, the typing round trip traced key by key (Linux)

KarUI `4c833c9` (on `0f0ce34`, `1e9f36b`, `8482614`, on `d376733`). HML `c6b247d`, same staged apps
as A0.

- **The trace (`8482614`).** The drive now follows each key through the round trip (`TypingTrace` in
  the interactive report), and the bench prints a "Typing trace (KarUI, medians)" table.
  - The host stamps three points: the `input` event's send, the answer batch's receipt (after the
    page check), and its apply.
  - The renderer thread stamps two: when the page's dispatcher starts on the `input` event (just
    before `__karuiDispatch`), and when it commits the answer.
  - The drive reads the drawing frame and the next.
- **A drive race the trace exposed (`1e9f36b`).** An answer applied after a frame had started was
  counted as drawn by that frame, so one key of 84 (in `t15a`, at `8482614`) ended a frame early. The
  drive now takes the first frame that started after the answer was applied.
- **Two fixes after review (`4c833c9`).**
  - The drive now focuses the field, then waits two frames with frames running, then sends key 0.
    That matches Electron's probe (`probe.js`: focus, then two `requestAnimationFrame`s). Before, it
    focused just before key 0.
  - A decoded cover now notifies the view at the next frame (`window.on_next_frame`, as a piece's
    image-ready does), not at once. A key that arrives between a decode and the next frame is then
    no longer preceded by a draw, and the cover still draws in that same frame.

**Conditions.** Headless cage session, pinned to CPUs 0-3, nothing else building. Each run is
`BENCH_LINUX` with 6 warm runs per engine and `--baseline bench/baselines/m3-a0-linux.json`. 6 of 6
runs completed on both engines in every run.

- `t15` at `1e9f36b`: load average at start / end 2.58 / 1.32; repeat 1.16 / 1.14. The repeat's
  Electron had 13 long frames, all in one run. The two runs before the drive fix (`t15a`,
  `t15a-repeat`, at `8482614`) read typing 28.2 / 43.5 and 28.3 / 43.7.
- `t15b` at `4c833c9`: **load above the protocol's 4.** A game the owner was playing took about
  3.3 cores the whole time. I waited about 25 minutes and the load never dropped below 4.6.
  - `t15b`: 4.76 / 5.13; repeat 4.59 / 5.26. Earlier tries at load 7 to 9 are kept in
    `results/m3-linux-t15b-try1` and `-try1-repeat`; they read typing 35.5 / 43.7 and 34.7 / 43.1.
  - The load shows on the renderer thread: later keys' page time went from 3.7 to 4.7 ms. Read
    `t15b`'s typing medians with that in mind; its first-key stages and pre-key draws are the point.

| Measure | Before (`t13b`) | `t15` | `t15` repeat | `t15b` | `t15b` repeat | Electron (`t15b`) | Speed gate (`t15b`) |
|---|---|---|---|---|---|---|---|
| launch to first screen (ms) | 489.0 | 485.0 | 481.0 | 501.0 | 508.0 | 518.5 | PASS 0.966 |
| memory (MB, PSS, warm) | 172.4 | 173.4 | 173.3 | 166.0 | 167.0 | 349.8 | PASS 0.475 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 0 | 1 | 2 | PASS (bar 5) |
| typing median (ms) | 28.3 | 29.5 | 28.4 | 28.4 | 33.2 | 27.6 | HALF-GAP (bar 27.6, half-gap line 30.2); repeat **FAIL** |
| typing p95 (ms) | 43.6 | 43.7 | 43.7 | 44.0 | 43.8 | 32.7 | **FAIL** (bar 40.9, half-gap line 41.7); repeat **FAIL** |
| first key (ms, 6 runs) | | 41.2 to 46.4 | 42.0 to 43.7 | 42.4 to 47.7 | 43.0 to 46.8 | 32.2 to 33.0 | |
| later keys: median / mean (ms) | | 28.3 / 29.2 | 28.2 / 28.9 | 28.2 / 29.7 | 28.8 / 30.8 | | |
| later keys with a draw before the key | | 8 of 36 | 7 of 36 | 0 of 36 | 0 of 36 | | |

The repeat's median of 33.2 is the frame grid, not a new cost. KarUI's samples fall in two classes
about 8 ms apart (see "Later keys" below). In the repeat, 21 of 42 samples are in the lower class
(at most 29.1 ms) and the next is 31.3, so the median sits on the gap: (31.3 + 35.1) / 2. Under
load, the slower page time pushes a few keys into the upper class.

### Frame profile (KarUI, medians per frame)

| Part | Scroll, `t13b` | Scroll, `t15` | Scroll, `t15b` | Typing, `t13b` | Typing, `t15` | Typing, `t15b` |
|---|---|---|---|---|---|---|
| frames | 360 | 360 | 360 | | 179 | 167 |
| style (ms) | | 0.15 | 0.17 | | 0.10 | 0.11 |
| build (ms) | 1.28 | 1.34 | 1.43 | 0.75 | 0.81 | 0.88 |
| layout (ms) | 1.78 | 1.79 | 2.05 | 1.02 | 1.04 | 1.22 |
| paint (ms) | 0.44 | 0.43 | 0.51 | 0.23 | 0.23 | 0.29 |
| present (ms) | | 0.88 | 0.43 | | 0.91 | 0.35 |
| pieces rendered | 42 | 42 | 43 | 3 | 3 | 3 |
| nodes built | 419 | 419 | 421 | 61 | 61 | 61 |

The `t15b` repeat matches `t15b` within 0.08 ms per part. The 5 to 15% rise in build, layout and
paint over `t15` is the load (the same nodes and pieces are built).

### Typing trace (KarUI, medians, ms after the key)

| Stage | First key, `t15` | First key, `t15b` | First key, `t15b` repeat | Later keys, `t15` | Later keys, `t15b` | Later keys, `t15b` repeat |
|---|---|---|---|---|---|---|
| key to `input` sent (host) | 3.0 | 3.5 | 3.8 | 0.0 | 0.0 | 0.0 |
| queued until the page's dispatcher runs it | 0.2 | 0.2 | 0.2 | 0.1 | 0.1 | 0.1 |
| page: handlers, React, commit | 11.2 | 12.9 | 13.8 | 3.7 | 4.7 | 4.8 |
| batch transfer to the UI thread | 1.2 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| batch apply | 0.1 | 0.1 | 0.1 | 0.0 | 0.0 | 0.0 |
| wait for the drawing frame | 11.8 | 11.0 | 9.6 | 8.3 | 8.0 | 7.8 |
| drawing frame to the next (sample end) | 16.0 | 16.0 | 16.0 | 16.0 | 16.0 | 16.0 |
| key to answer applied | 15.5 | 17.1 | 17.9 | 4.0 | 4.9 | 5.0 |
| sample | 43.0 | 44.0 | 43.5 | 28.3 | 28.2 | 28.8 |

In `t15`, the "queued" stage ended when the renderer took the event off its queue. Since `4c833c9`,
it ends when the page's dispatcher starts on it. Both read 0.1 to 0.2 ms.

**Verdict (warm, against the A0 baseline): NO-GO** on typing p95 in every run (43.7 to 44.0 against
the half-gap line 41.7). Scroll, long frames, launch and memory pass. The median is HALF-GAP in
`t15`, `t15` repeat and `t15b`, and FAIL in the loaded `t15b` repeat. The trace itself adds nothing
measurable: `t15`'s typing frames match `t13b` within 0.06 ms per part.

**A0's half-gap lines use the old drive.** A0's KarUI typing numbers, which the half-gap lines are
computed from, were measured with the drive that focused the field just before the first key.
That put the focus draw in front of key 0. Electron's probe never had it.

- **No renderer queueing (trim 2 not taken).** The `input` event waits 0.1 to 0.2 ms before the
  page's dispatcher runs it (largest of 84 keys: 0.22 ms in `t15`, 0.57 ms in the loaded `t15b`).
  Nothing on the renderer thread runs ahead of it.
- **No missed frame (trim 3 not taken), by construction.**
  - The UI thread is single. An answer batch is applied there between frames, never during one.
  - Applying it calls `batch_applied`, which invalidates the touched pieces and calls `cx.notify`
    (`piece.rs:1118-1121`). That marks the window dirty.
  - GPUI's frame callback draws a dirty window at its next frame (`window.rs:2550-2556`).
  - So an applied answer is drawn by the first frame that starts after it, and there is no later
    frame for it to miss. `typing_answer_applied_after_a_frame_started_is_drawn_by_the_next` pins
    the drive's side of this.
- **Trim 1 confirmed.** `answer_batch_rebuilds_only_touched_pieces`: the answer frames render no list
  item and build only the 4 nodes outside them. HML's typing frames build 61 nodes and render 3
  pieces.
- **Later keys: the page's 3.7 ms and the frame grid.** Each sample has three parts: the time to the
  answer, the wait for the next 16.0 ms tick (0 to 16 ms), and one frame.
  - The time to the answer is 4.0 ms in `t15`: React takes 2.8 to 5.6 ms on the renderer thread,
    and the rest is under 0.3 ms.
  - Keys come every 120 ms, which is 7.5 ticks, so consecutive keys land half a frame apart. That
    is why samples alternate between about 20-28 and 28-36 ms.
  - Electron's keys are 7.2 frames apart at 16.7 ms, so its samples step down 3.3 ms a key (33, 30,
    27, 24.5, 21.7, 18.4, then 32). It answers in about 1 ms, where KarUI takes 4.
- **Pre-key draws from covers: fixed (`4c833c9`).** When the window is dirty as a key arrives, GPUI
  draws it before it routes the key (`Window::dispatch_key_event`).
  - In `t15`, that delayed the `input` event by 2.2 to 2.5 ms on 15 of 72 later keys. Those keys
    averaged 31.7 / 33.4 ms, against 28.5 / 27.8 for the rest.
  - The dirty windows came from covers arriving: the image pump notified the view as soon as a
    decode landed. Cards that the first key's hide brought into view load their covers over the
    next keys.
  - The pump now notifies at the next frame. In `t15b`, 0 of 72 later keys have a draw before the
    key.
  - Tests:
    - `decoded_cover_is_drawn_by_the_next_frame`: the cover still draws in that frame.
    - `key_after_a_decode_is_not_preceded_by_a_draw`.
    - `image_ready_inside_cached_piece_repaints` and the images suite still pass.
- **The first key, after the focus fix.** In every run the first key is the top sample, so it sets
  p95. In `t15b` its answer is applied 17.1 ms after the key:
  - **3.5 ms (repeat 3.8) in a draw before the key.** The `t15` text called the 3.0 ms there the
    drive's own focus. That was a drive asymmetry, and `4c833c9` removed it: the field is now
    focused two frames earlier, and `typing_focuses_the_field_two_frames_before_the_first_key` pins
    the order.
  - The draw that remains is GPUI's, and it is a real KarUI cost. The first key-down after mouse
    input flips GPUI's input modality from mouse to keyboard. That flip calls
    `redraw_keeping_cached_views()` (vendored `window.rs:7319-7328`), which marks the window dirty.
    `dispatch_key_event` then draws before it routes the key (`window.rs:7749`). In `t15`, the focus
    change and the modality flip were dirty together, so they cost one draw.
  - A user's first key after using the mouse pays the same draw. The controller ruled to take it:
    `c50d311` moves the modality redraw to after the key is dispatched (see `t15c` below).
  - **12.9 ms (repeat 13.8) of page time, under load.** It was 11.2 at load 1 to 2. React hides
    Favorites and Your games on the renderer thread (SpiderMonkey).
  - **Transfer 0.0 ms.** It was about 1 ms in `t15`, where the focus change was still in front of
    key 0. The trace does not show what held the UI thread then.

  With ticks 16.0 ms apart, an answer at 15 to 18 ms misses the first tick, so the sample is about
  43.5 ms. Getting the first key under the half-gap line needs the answer well inside one frame.
  That means a cheaper page render for the hide (React's work, not the host's) and no modality
  draw before the key. Special-casing HML or the bench is out.

### After the modality fix (`t15c`, KarUI `c50d311`)

`c50d311` changes the vendored GPUI (`docs/notes/vendor-gpui.md`, "The input-modality switch
doesn't draw before a key"). When the first key-down after mouse input switches the modality, and
that switch is the only thing that dirtied the window, `dispatch_key_event` routes the key without
drawing first. The next frame then draws the modality's styles together with the key's change.
- `first_key_after_mouse_input_is_not_preceded_by_a_draw` fails without the change (2 draws for the
  key against 1).
- `focus_visible_shows_by_the_frame_that_draws_the_first_keys_answer` checks the modality's styles
  still show by the answer's frame.
- The Task 11 modality tests and the focus and hover piece tests still pass.

The same commit makes the trace's host stamps optional. A stamp the probe never made now reads
"missing" instead of being filled in from the drawing frame; no key in `t15c` had one.

Load average at start / end: 3.69 / 3.56 (`results/m3-linux-t15c`); repeat 3.10 / 3.40. The game was
still running, and I waited for the load to drop below 4 before starting. 6 of 6 runs completed on
both engines in both.

| Measure | `t15b` | `t15c` | `t15c` repeat | Electron (`t15c`) | Speed gate (`t15c`) |
|---|---|---|---|---|---|
| launch to first screen (ms) | 501.0 | 498.5 | 499.5 | 522.5 | PASS 0.954 |
| memory (MB, PSS, warm) | 166.0 | 178.1 | 178.1 | 357.6 | PASS 0.498 |
| scroll frame median (ms) | 16.0 | 16.0 | 16.0 | 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 | 0 | 0 | 2 | PASS (bar 5) |
| typing median (ms) | 28.4 | 28.2 | 29.8 | 27.9 | HALF-GAP (bar 27.9, half-gap line 30.2); repeat HALF-GAP |
| typing p95 (ms) | 44.0 | 43.6 | 44.9 | 32.8 | **FAIL** (bar 41.0, half-gap line 41.7); repeat **FAIL** |
| first key (ms, 6 runs) | 42.4 to 47.7 | 27.7 to 44.1 | 41.5 to 57.0 | 32.2 to 33.1 | |
| first key: key to `input` sent (median) | 3.5 | 0.0 | 0.0 | | |
| later keys: median / mean (ms) | 28.2 / 29.7 | 28.2 / 28.8 | 28.3 / 29.4 | | |
| later keys with a draw before the key | 0 of 36 | 0 of 36 | 2 of 36 | | |

Memory reads 178.1 in both `t15c` runs, against 173.4 in `t15` and 166 to 167 in `t15b`. Nothing
in this change holds memory, and the readings move by this much between sessions. Close-out's clean
runs should confirm it.

Typing frames (medians, `t15c`): style 0.09, build 0.78, layout 1.08, paint 0.24 ms, 3 pieces, 61
nodes built. That is within 0.04 ms of `t15`.

**The first key, stage by stage (medians, `t15c` / repeat):**
- 0.0 / 0.0 ms from the key to the `input` event going out. It was 3.5 / 3.8 ms; the draw before
  the key is gone.
- 0.2 ms queued before the page's dispatcher runs it.
- 12.0 / 14.5 ms of page time (the two-section hide in React).
- 1.5 / 1.8 ms of transfer, then the answer is applied at 15.9 / 17.9 ms.

The first key still sets p95, because its answer comes in around one frame after the key, as
before. Where the commit lands decides it:
- In 2 of the 6 `t15c` runs, the commit landed just before a tick, and the first key read 27.7 ms.
- In most of the others, the commit (at about 11.5 to 13 ms) arrived while the UI thread was
  drawing that tick's frame. That frame is the deferred draw of the key's own change and the
  modality's styles. The batch waited 3 to 4 ms for the frame to finish, was applied just after it
  started, and was drawn by the next tick: about 43.6 ms.
- So the draw has moved from before the key to the tick, and on the first key it now sometimes
  holds the answer back instead.
- What would bring the first key inside the half-gap line is still the page time: React's 12 ms
  hide puts the commit close to the first tick.

**Verdict (warm, against the A0 baseline): NO-GO** on typing p95 in both runs (43.6 / 44.9 against
the half-gap line 41.7). Median HALF-GAP in both; scroll, long frames, launch and memory pass.

Titan: pending (controller).

## 2026-12-26: Task 15 on Titan (before the drive fix)

`BENCH_TITAN t15` at 0f0ce34: the typing trace, before fix round 1 (`4c833c9`, which made KarUI's drive focus
two frames before the first key, as probe.js does; `c50d311`, which stopped the keyboard-modality switch from
drawing before the key is routed). 6 warm runs per engine with the A0 Titan baseline; all runs completed.

| Measure | KarUI | Electron | Result |
|---|---|---|---|
| launch to first screen (ms) | 689.5 | 695.0 | PASS (0.992) |
| memory (MB) | 165.3 | 352.7 | PASS (0.469) |
| scroll frame median (ms) | 16.8 | 16.7 | HALF-GAP (line 27.9) |
| long frames (of 360) | 0 | 0 | PASS |
| typing median (ms) | 37.2 | 24.0 | HALF-GAP (line 43.7) |
| typing p95 (ms) | 58.5 | 32.9 | HALF-GAP (line 77.5) |

**Verdict (warm, gating): HALF-GAP.**

Typing trace (KarUI, medians, ms):

| Stage | First key (6) | Later keys (36) |
|---|---|---|
| key to `input` sent (host) | 7.6 | 0.1 |
| queued until the renderer takes it | 0.6 | 0.3 |
| page: handlers, React, commit | 20.4 | 6.8 |
| batch transfer to the UI thread | 2.5 | 1.2 |
| batch apply | 0.2 | 0.0 |
| wait for the drawing frame | 8.3 | 6.3 |
| drawing frame to the next (sample end) | 15.5 | 16.9 |
| sample | 55.8 | 36.6 |

The first key's 7.6 ms before `input` is sent is the old drive's focus draw plus the modality redraw. Both
are gone after fix round 1; Titan is re-measured at close-out. What remains on Titan is page time: React takes
6.8 ms per later key and 20.4 ms for the first letter, which hides two sections, against Electron's whole
sample of 24 ms. That is JS-engine speed, not frame or round-trip cost.

## 2026-12-26: final on Titan (`08c27c1`, then `8c1f82e`)

`BENCH_TITAN final` and `final2`, 6 warm runs per engine with the A0 Titan baseline, HML `c6b247d`,
on Titan's signed-in desktop. All runs completed, with 0 re-takes. `final` was provisional: the CI
fixes changed code after it. Load average: not measured (Windows).

| Measure | `final` (`08c27c1`) KarUI / Electron | `final2` (`8c1f82e`) KarUI / Electron | `final2` result |
|---|---|---|---|
| launch to first screen (ms) | 685.5 / 737.0 (0.930) | 681.0 / 698.0 | PASS (0.976) |
| memory (MB) | 165.6 / 351.8 (0.471) | 165.6 / 352.6 | PASS (0.470) |
| scroll frame median (ms) | 16.8 / 16.7 | 16.7 / 16.7 | PASS (bar 16.7) |
| long frames (of 360) | 0 / 0 | 0 / 0 | PASS |
| typing median (ms) | 37.3 / 28.0 | 36.6 / 24.0 | HALF-GAP (line 43.7) |
| typing p95 (ms) | 54.1 / 32.6 | 45.7 / 32.5 | HALF-GAP (line 77.5) |

**Verdict (warm, gating): HALF-GAP** in both (`final` also reads scroll HALF-GAP). Cold is NO-GO in
both (reported, not gating): `final` launch 0.988, memory 0.468; `final2` launch 0.999, memory 0.461.

## 2026-12-26: final on Saturn (Linux, reference)

`BENCH_LINUX final` twice at `8c1f82e`, then an A/B at `e085aa4` (the commit before the
font-fallback fix). `--baseline bench/baselines/m3-a0-linux.json`, HML `c6b247d`, pinned to CPUs
0-3. The owner was gaming: load 4.3 at the start of `final`, 2 to 3 for `final-b`, 4 to 5 for the
A/B. Out: `results/m3-linux-final`, `-final-b`, `-ab-e085aa4`.

| Measure (KarUI / Electron) | `final` | `final-b` | A/B `e085aa4` |
|---|---|---|---|
| launch to first screen (ms) | 457.5 / 480.5 (0.952) | 473.5 / 481.5 (0.983) | 542.0 / 539.0 (1.006) |
| memory (MB, PSS) | 189.0 / 372.3 (0.508 FAIL) | 188.2 / 368.6 (0.511 FAIL) | 185.2 / 372.4 (0.497) |
| scroll frame median (ms) | 16.0 / 16.7 | 16.0 / 16.7 | 16.0 / 16.7 |
| long frames (of 360) | 0 / 0 | 0 / 1 | 0 / 5 |
| typing median (ms) | 28.7 / 27.1 (HALF-GAP) | 28.5 / 27.1 (HALF-GAP) | 31.0 / 27.4 (FAIL) |
| typing p95 (ms) | 36.6 / 33.1 (PASS) | 43.6 / 32.6 (FAIL) | 43.3 / 32.8 (FAIL) |

**Verdict: NO-GO** in all three. These are reference numbers; the Linux verdict comes from Venus.
The font fix costs about 3.5 MB of Linux memory, and session drift since Task 15 is about 7 MB.

**Idle CPU** at `8c1f82e`, under game load 3.5: median 6.9% of a core (HALF-GAP against A0's 88.7%;
bar 5%). The quiet-machine reading is Task 13's 4.1% at `ad5a0fd`.

## 2026-12-26: A0 and final on Venus (the gating Linux run)

Venus: Ubuntu 24.04, Ryzen 9 6900HX, Radeon 680M (radv), balanced power profile. Headless cage
0.1.5 with a private D-Bus, `BENCH_LINUX` (nice 19, CPUs 0-3, 6 warm runs per engine). A0 is
`259a2c8`, final is `8c1f82e`, HML `c6b247d`. Electron ran with `ELECTRON_DISABLE_SANDBOX=1`, and
cage needed an `LD_PRELOAD` crash shim. Two failed A0 attempts (sandbox, cage crash) are not used.

Load averages (1, 5, 15 min), before and after: A0 0.62/0.44/0.97 and 1.10/0.63/0.96; final
1.09/0.63/0.96 and 0.69/0.74/0.96; repeat 0.69/0.74/0.96 and 0.74/0.71/0.92.

| Measure (KarUI / Electron) | A0 | `venus-final` | `venus-final-b` |
|---|---|---|---|
| launch to first screen (ms) | 564.0 / 691.0 (0.816) | 554.0 / 717.0 (0.773) | 545.0 / 697.5 (0.781) |
| memory (MB, PSS) | 140.7 / 349.8 (0.402) | 144.1 / 349.9 (0.412) | 143.6 / 349.8 (0.410) |
| scroll frame median (ms) | 51.0 / 16.1 | 16.0 / 16.1 | 16.0 / 16.1 |
| long frames (of 360) | 344 / 0 | 4 / 1 | 4 / 0 |
| typing median (ms) | 83.8 / 26.1 | 33.4 / 25.8 | 32.8 / 25.9 |
| typing p95 (ms) | 121.8 / 32.3 | 46.4 / 32.8 | 40.8 / 32.6 |

**Verdict (warm, gating):** A0 NO-GO; final and repeat HALF-GAP (typing median and p95; half-gap
lines 54.9 and 81.1).

**Idle CPU** (pulse dot, unpinned, nice 19, 3 runs of 20 s):

| Build | Runs (% of one core) | Median | Load average (start / end, 1 min) |
|---|---|---|---|
| A0 (`259a2c8`) | 100.0, 100.0, 100.0 | 100.0 | 0.68 / 1.00 |
| final (`8c1f82e`) | 13.6, 13.6, 13.8 | 13.6 (HALF-GAP, line 52.5) | 1.00 / 0.66 |
| A/B `8c1f82e` | 14.0, 13.6, 13.6 | 13.6 | 1.19 / 0.49 |
| A/B `08c27c1` (before the CI fixes) | 13.5, 13.8, 13.9 | 13.8 | 0.49 / 0.67 |
