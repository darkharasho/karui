# M1 go/no-go decision

KarUI is Electron's programming model with React drawn natively on GPUI. Milestone 1 was a spike: draw HML's game grid from HML's real components, with HML's real main process on KarUI, and measure the whole app against Electron. Spec §6: **GO only if memory is ≤ 50% of Electron's and launch is no slower, on both Linux and Windows.** Otherwise stop and report.

**M2 (the renderer complete for HML) followed: see the [M2 results](m2.md).**

Details: [Linux results](2026-12-m1-linux.md), [Windows real-GPU results](2026-12-m1-windows-gpu.md), [Linux optimisation pass](2026-12-m1-linux-opt.md), [Windows results](2026-12-m1-windows.md), [optimisation log](../notes/m1-optimisation-log.md).

## Verdict

**Update 2026-12-24: GO on both platforms.** The owner chose option (a) below. On a real GPU (Titan, Radeon 780M) Windows passes: memory 0.382, launch 0.980 ([results](2026-12-m1-windows-gpu.md)). The WARP row is kept for the record; it was a setup v1 doesn't support and is superseded. The quiet-machine Linux re-run (caveats) is still open.

*Original verdict:* Formally NO-GO, because Windows fails on memory. Linux passes. The Windows number comes from a setup v1 doesn't support (no GPU), so it doesn't settle the question.

Judged on warm launches (the installed app's second launch, which is how users start it). 6 of 6 runs completed per engine on both platforms; 0 JS errors.

| Platform | Memory ratio (bar ≤ 0.50) | Launch raw ratio (bar ≤ 1.05) | Result |
|---|---|---|---|
| Linux (NVIDIA GPU, run under load ~10) | **0.427** (146.5 vs 343.5 MB PSS) | **0.798** (554.5 vs 694.5 ms) | GO |
| Windows (CI VM, **measured on WARP/SwiftShader, no GPU**) | **0.604** (105.1 vs 174.0 MB private bytes) | **0.900** (686.0 vs 762.0 ms) | **NO-GO on memory** |
| **Windows (Titan, real GPU: Radeon 780M)** | **0.382** (155.6 vs 407.3 MB private bytes) | **0.980** (674.0 vs 687.5 ms) | **GO** (supersedes the WARP row) |

- The failing row: Windows warm memory, KarUI 105.1 MB against a bar of 87.0 MB (18.1 MB over). KarUI's six runs were 103.9-105.5 MB, so this is not noise.
- Launch has a 5% tolerance (spec says "no slower"; the tolerance absorbs run-to-run noise, see C31). It was applied, but both raw ratios pass without it.
- The Linux run was taken under heavy load (1-minute load average 5.7-12.6, mean 9.8, the owner's game running), with the owner's approval. Both engines ran in the same session, interleaved.

### Why the Windows number may not be the real one

- **No GPU.** GitHub's Windows runner has no GPU, so GPUI drew with Windows' software renderer (WARP) and Electron with SwiftShader/WARP. Spec §3 says KarUI v1 requires a GPU. Software rendering keeps buffers in the app's own memory, and how much that costs each engine is unknown. A real GPU could move the ratio either way.
- **Three Linux levers don't exist on Windows.** On Windows GPUI uses its own Direct3D 11 renderer, not wgpu, and there's no glibc. So the Vulkan-only/one-driver lever (about 23 MB on Linux), the allocator cap and trim (about 29 MB on Linux) and the pipeline cache (launch only) are missing from the Windows build. The two memory levers together saved about 52 MB on Linux. Nothing equivalent has been tried on Windows yet.
- Memory is measured differently: PSS on Linux, private bytes on Windows. Compare ratios, not MB, across platforms.

## The decision you need to make

**(a) Measure Windows on a real GPU (your laptop) and port memory levers to Windows before M2.** Run the same bench on the laptop. If it passes, the gate is GO. If it fails, try Windows versions of the Linux levers under the same lever rules: give freed heap memory back to Windows after the page goes quiet (the Linux trim's counterpart), and check what the Direct3D 11 path loads and keeps (on Linux, loading one GPU driver instead of all of them saved 23 MB). Then re-run.

**(b) Accept Windows as it is for now** and start M2, treating the WARP result as unrepresentative and fixing Windows memory during M2.

**Recommendation: (a), starting with the laptop run.** It is cheap (one bench run), and it is the only way to get a Windows number that means something. Spec §6 requires Windows to pass, and HML ships on Windows, so building M2 on a Windows result we can't read is the riskier choice. If the laptop run fails by a similar margin, a short Windows lever pass (like the Linux one) should come before M2 planning. In the same session, do a quiet-machine Linux re-run (see caveats) so both platforms are confirmed together.

## How we got here

The first gate (Task 14) was NO-GO on both rows. The bench was then fixed (warm and cold runs, isolated, headless) and a fair baseline taken (Task 17). Six levers followed (Tasks 18-23), each measured against a control run in the same session; the deltas below are against those controls. Noise is 15 ms and 2 MB.

| Step | Warm launch | Warm memory | Ratios (launch / memory) |
|---|---|---|---|
| First gate, Task 14 (cold only, on the desktop) | 902 ms | 260.8 MB | 1.476 / 0.652, NO-GO |
| Fair baseline, Task 17 (warm, headless; bars 533.9 ms / 169.0 MB) | 719.0 ms | 211.3 MB | 1.414 / 0.625, NO-GO |
| 18: native structured-clone IPC wire | -123 ms | -4.4 MB | |
| 19: start the page's JS while the window and GPU are created | -30 to -56 ms | noise | |
| 20: Vulkan only, load only the chosen GPU driver (Linux) | -79.5 ms | -23.4 MB | |
| 21: SpiderMonkey GC tuning (small nursery, shrink when quiet) | -17.5 ms | -16.0 MB | |
| 22: glibc allocator cap and trim after quiet (Linux) | noise | -29.2 MB | |
| 23: persisted wgpu pipeline cache (Linux) | noise (-162 ms with driver caches off) | noise | |
| **Linux gate, Task 24 (under load ~10)** | **554.5 ms** | **146.5 MB** | **0.798 / 0.427, GO** |
| **Windows gate, Task 15 (WARP)** | **686.0 ms** | **105.1 MB** | **0.900 / 0.604, NO-GO** |

The lever deltas don't add up to the total: each was measured in its own session at its own load. Baseline to Linux gate: warm -164.5 ms and -64.8 MB.

## Caveats

- **The Linux launch margin is inflated by load.** Under load Electron's warm launch slowed to 694.5 ms (641-871 ms run to run), while KarUI held steady at 548-571 ms. In quieter sessions KarUI was about 512 ms (Task 22, load 4-7) and Electron about 509 ms (Task 17, load about 3). Those are different sessions, but they put KarUI roughly level with Electron, about 1% slower: a pass only through the 5% tolerance, about 4% under the bar. Memory's margin is solid either way (0.427, and 0.43-0.44 at 3-30 s in a separate check).
- **Cold launch is 12% slower on Linux** (787.0 vs 704.5 ms, ratio 1.117). Cold doesn't gate (ruling: users launch warm), but a first launch after install or a reboot is slower than Electron. On Windows cold passes (0.881).
- **Memory while scrolling and typing is unmeasured.** KarUI can't be scripted to scroll or type yet, so the scroll and typing rows are empty for both engines. The gate measures memory at the first grid screen only.
- **The allocator trim only runs after the page goes quiet.** It gives back 27-31 MB once nothing has drawn for 1 s (backing off to 8 s). A page that never goes quiet keeps about 177 MB warm, which is over the 171.75 MB bar of this run. The grid does go quiet.
- **The cold rows of Tasks 20-23 were not truly cold for KarUI.** The lever bench used a relative output path, which KarUI ignores as a cache dir, so those runs read and wrote the real home cache. Warm rows are unaffected, and the gate run used absolute paths. The bench now makes the paths absolute.
- **The interactive cost of the arena cap is unmeasured.** Capping glibc malloc at two arenas (`ARENA_MAX=2`) saves memory, but threads share arenas and may contend under scrolling and typing. The gate only measures the first grid screen.
- **The quiet-time GC discards JIT code.** The shrinking GC that runs when the page goes quiet throws away compiled code each quiet period, so the next interaction may start slower. That cost is unmeasured.
- **Electron ran through XWayland; KarUI ran native Wayland.** The bench used the same headless cage session for both, but Electron went through XWayland. An earlier check found Wayland slightly favours KarUI, so the comparison is a little tilted that way.
- **Single machine, single GPU.** In the headless session GPUI picked the NVIDIA card. On a real desktop the compositor may sit on the AMD iGPU; not measured.
- **A quiet-machine Linux re-run is recommended** before M2 is planned on these margins. The machine never fell below the 1.5 load threshold during the pass.

## Spec deviations and owner flags

- **K1: the IPC wire is SpiderMonkey's structured clone, not the M3 codec (spec §5.7).** It was lever 18 (-123 ms). The 51-value codec corpus behaves the same. Two differences from before: an `Error` read across IPC has no own `stack` property (it inherits one with the same text; Electron's is its own property, so `hasOwnProperty('stack')` differs), and a Proxy is now refused, like Electron (the old codec cloned it as a plain object). The old codec stays as a fallback.
- **C29: CSS outside the subset is dropped and listed, not a build error** (spec §5.5 wants an error). Accepted for the spike; M2 restores the error. The list is in the [Linux results](2026-12-m1-linux.md#style-approximations).
- **C30: DOM stubs the spec says aren't provided (spec §5.6).** The spike provides `document.getElementById('root')` (HML's `main.tsx` mounts on it) and `window.getSelection()` returning `null` (HML's context menu calls it). Spec §5.6 lists both as "not provided". **The spec also contradicts itself:** §5.4 says `window.getSelection()` returns the selection in the focused block, while §5.6 says `getSelection` isn't provided. Please pick one for M2.
- **C31: launch has a 5% tolerance** where the spec says "no slower". The raw ratio is always printed (0.798 Linux, 0.900 Windows), so you can overrule.
- **C32: the Windows gate was measured on WARP, a setup v1 doesn't support.** Resolved 2026-12-24: the real-GPU run on Titan passes (memory 0.382, launch 0.980).

## What M2 inherits

Findings:

- **HML's modals need `MutationObserver`.** Opening Settings (any modal) throws `MutationObserver is not defined` in HML's `modalLayers.ts` and React tears the page down. Spec §5.6 leaves `MutationObserver` out, so per spec §6a HML gets an adaptation that also works under Electron.
- **Windows: stale single-instance lock after a crash.** After a hard kill the next launch waits about 2 s on a dead loopback port before starting. Clean exits are fine.
- **`flex-1` loses its basis.** The style table has no `flex-basis`, so `flex: 1` keeps grow and shrink but not `basis: 0%`. Fine on the grid; may matter elsewhere.
- **GPUI gaps** worked around or dropped in the spike: no CSS auto-fill grid (KarUI computes the column count each frame); no `position: fixed` or z-index (fixed nodes go to an overlay layer sorted by z-index); no transforms (`translateY(%)` becomes a margin; scale and translate-x are dropped); no rings (drawn as a spread shadow); no backdrop blur or letter-spacing; gradients only as one two-stop linear gradient; one border colour for all sides; inline SVG is single-colour (coloured SVGs are rasterised as images); images can't be clipped to a rounded parent.
- **Real window controls are untested by hand.** Minimize, maximize, drag and double-click-to-maximize were tested off screen only. On Wayland, starting a window move on the first mouse-down may eat the second click of a double-click.

Carried from the spike plan:

- **One renderer runtime per window**, each on its own thread. Measured cost: 6-7 MB per window on Linux (PSS), 12.5-12.7 MB on Windows (private bytes, WARP). M2 decides whether that is acceptable for multi-window apps.
- **Preload isolation.** Preload and page share one global in the spike; real isolation is M3's job (spec §5.7).
- **Dropped CSS** (backdrop blur, letter-spacing, transitions and the rest of the list) and restoring spec §5.5's build-time error.
- **DOM stubs:** `offsetWidth`/`offsetHeight` return 0, `getElementById('root')`, `getSelection()` returns `null`, `localStorage` is in memory only, `getComputedStyle` returns empty values (so window dragging must stay native), and the DOMPurify shim passes HTML through unsanitised (must never ship once HTML is rendered).
- **The scroll and typing bench rows**, which need KarUI to be scriptable.
- **The Rustron names still in the code**, listed in [rename-later.md](../notes/rename-later.md) (including `RustronSingleton` and the `RUSTRON_EXPOSE_GC` variable, which is read at run time).
- **`karui-electron` gaps from Task 10:** none. HML's main process ran on it unchanged; the only gaps were renderer DOM shims (`document.nodeType`, a `createElement` stub, `window.Element`, `getComputedStyle`).

Deferred minor items worth carrying (the full lists are in the controller's ledgers, which are local and not in the repo: `.superpowers/sdd/2026-12-20-karui-m1-spike/progress.md` and `.superpowers/sdd/2026-12-20-karui-m1-optimisation/progress.md`, lines marked "minor"):

- Robustness: the trim thread's spawn failure panics the UI (should be best-effort); the `gpu-adapter.failed` marker is never cleared; a page reload can race (needs a page generation); two quick loads of the same window can mix trees; `loadFile` may never settle if the HTML can't be read; HTML is read on the UI thread.
- Rendering: numeric `lineHeight` is treated as px (React treats it as unitless); `text-align` isn't inherited into nested rows; clicks on parts of the page with no `onClick` never reach `document`/`window` listeners; the image loader favours look-ahead over on-screen covers during slow scrolling.
- Performance: style objects are rebuilt every render (cache them per class string if interactive numbers are tight).
- Tests: a timer flake in `karui-js` (`loop_`, inherited from Rustron); two no-GPU tests share a temp dir name; the Windows `build` CI job skips the stage tests (only `bench-windows` runs them).

## What's next if GO is confirmed

M2, per spec §7: **the renderer complete for HML.** All the elements, events, styling and DOM APIs the spec lists, and HML adapted to them, with every adaptation also working under Electron (spec §6a). In practice that starts with the items above: the `MutationObserver` adaptation for modals, the remaining CSS (with the build-time error back), the `getSelection` decision, scriptable scroll and typing so the interactive rows can be measured, and the Windows memory work if option (a) shows it is needed. M3 (the Electron layer on GPUI: windows, dialogs, menus, tray, single instance) follows.
