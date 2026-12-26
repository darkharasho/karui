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
