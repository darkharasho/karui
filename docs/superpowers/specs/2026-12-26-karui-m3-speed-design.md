# KarUI M3: speed first, plus the small Electron-layer gaps

Date: 2026-12-26. Status: M3 complete 2026-12-26, closed under the stopping rule (HALF-GAP; [results](../../results/m3.md)). Approved by owner 2026-12-26 (approach C; stopping rule in §2).
Parent spec: [2026-12-20-karui-design.md](2026-12-20-karui-design.md) (§7 milestones).
Inputs: [docs/results/m2.md](../../results/m2.md) ("Carried to M3", bench tables).

## 1. Intent

KarUI exists to be a lighter, faster Electron. M2 met the memory goal (0.45× Electron on Linux, 0.41×
on Windows) with launch time about level. It loses badly on interactivity:

| Measure (warm, HML) | Linux KarUI | Linux Electron | Windows KarUI | Windows Electron |
|---|---|---|---|---|
| scroll frame median (ms) | 16.0 | 16.7 | **38.7** | 16.7 |
| long frames (> 25 ms, of 360) | 4 | 1 | **354** | 0 |
| typing median (ms) | **37.4** | 10.8 | **63.8** | 17.8 |
| typing p95 (ms) | 54.5 | 32.8 | **117.0** | 34.1 |
| idle CPU with one `animate-pulse` dot | ~97% of a core | n/a | n/a | n/a |

The cause is known: every frame (a scroll step, a keystroke, an animation tick) rebuilds the whole
GPUI element tree from the page tree, and M2 roughly doubled the work per node. M3 makes KarUI fast,
and folds in the few Electron-layer gaps HML actually hits, Tab focus navigation, and the automated
checks that replace manual hand checks.

The spec's original M3 ("Electron layer on GPUI") is mostly done already: M1/M2 built the host on
GPUI, and HML's main process uses only single instance, deep links, `Notification` and
`autoUpdater` (M4); no tray, no menus.

## 2. Goals

1. **Speed (the gate).** On Titan (real GPU, Windows) and on Linux, HML's whole app:
   - scroll frame median ≤ Electron's on the same machine, and long frames (> 25 ms) ≤ 2× Electron's
     count (or ≤ 5 of 360, whichever is larger);
   - typing median ≤ Electron's and typing p95 ≤ Electron's p95 × 1.25, measured fairly: first change
     the bench so Electron's sample also starts at a real keystroke (CDP `Input.dispatchKeyEvent` or
     equivalent), like KarUI's, and re-record Electron's baseline (call made in review: measuring both
     engines the same way is not special-casing);
   - idle with one `animate-pulse` dot on screen: ≤ 5% of one core on Linux (measured as in M2);
   - memory and launch stay within the M2 gate (memory ≤ 0.5× Electron, launch ≤ 1.05×).
   **Stopping rule (owner, 2026-12-26):** M3 may close with a speed row still missing only if that
   row closed at least half of its gap to Electron (measured from the M2 numbers) and the remaining
   cause is written up in the results; otherwise M3 stays open. The other goals don't wait for the
   speed gate; they run alongside it.
2. **Electron-layer gaps HML hits:**
   - `nxm://` deep links, at the API level: `app.setAsDefaultProtocolClient` registers a command
     line the `karui` binary can start from (`--app-dir <dir>` plus the URL) on Windows (registry) and
     Linux, and a second launch with a URL reaches the running instance's `second-instance` handling
     as Electron does. Tests isolate `XDG_DATA_HOME` / `mimeapps.list` / the registry key so they never
     take over the installed Electron HML's handler. HML's own Register button end to end is M4: it
     needs `app.isPackaged` (hard-coded false today, `app.js:66`), what `process.execPath` points at
     (HML writes `hml-nxm.desktop` with `Exec="<execPath>" %u`), and a launcher that knows the app dir;
     those are packaging decisions (call made in review).
   - `Notification`: real desktop notifications (Linux via the freedesktop notification D-Bus
     service, Windows via toast) for what HML uses; today it's a stub.
   - Windows stale single-instance lock: after a hard kill the next launch must not wait ~2 s.
3. **Keyboard focus navigation** (carried must-do 3): Tab / Shift+Tab in DOM order over focusable
   elements (honouring `tabindex`, `disabled`, `inert`, hidden), focus rings drawn as outlines
   outside the box (not a spread shadow that fills transparent controls), `sr-only` elements
   focusable but invisible (so HML's hidden radios work with arrow keys and `has-[:focus-visible]`).
4. **Automated checks instead of hand checks.** Every row of M2's hand-check sheet gets an automated
   test, and three new kinds of check cover the classes of bug the M2 hand checks found:
   - **Layout parity with Chromium:** for each main HML screen, the bounds of key elements in KarUI
     match Electron's at the same window size within a tolerance (a few px), measured headlessly.
   - **Paint order and hit testing:** overlapping content (menus, popovers, modals, badges) is
     clicked and hovered in tests that assert which element receives the event.
   - **Native dialogs:** the dialog request/answer path is tested with a fake backend; only the
     real OS picker remains a once-per-milestone look.
   Manual checks shrink to what truly can't be automated (clicking through a native picker, a real
   notification appearing), listed explicitly and kept tiny.
   The Rustron-name rename (m2.md must-do 9) is already done (5b0ef83).
5. **Carried correctness must-dos that touch the same code:** the page-generation race (output of a
   new page reaching the old tree on reload, `TODO(M2)` in `commands.rs` / `prestart.rs`); the second
   synchronous commit losing its answer in a controlled textarea when typing ahead; the M1 robustness
   items (trim-thread spawn failure panics the UI, `gpu-adapter.failed` never cleared, two quick loads
   mixing trees, `loadFile` never settling on unreadable HTML, HTML read on the UI thread).

## 3. Non-goals

- Packaging, data carry-over (LevelDB `localStorage`), `autoUpdater`, signing: M4.
- Preload isolation (spec §5.7): stays as is unless the speed work makes it cheap (it doesn't
  obviously touch rendering).
- The "can wait" CSS / events / blur lists in m2.md, except where a fix falls out of the speed work.
- Tray, application menus, global shortcuts: HML doesn't use them.
- A second customer app or the axidps overlay.

## 4. Anti-goals (failure even if the numbers pass)

- Stale screen: any cached part of the view showing old content after its nodes changed. A faster
  KarUI that sometimes doesn't repaint is worse than a slow one.
- Regressing memory: caches that push memory past 0.5× Electron.
- Beating the bench by special-casing it (e.g. a fast path only the bench's scroll or typing hits).
- Changing HML to hide KarUI slowness. HML adaptations stay limited to the `karui` branch's existing
  kinds (platform files, documented approximations).

## 5. Approaches (owner picked C)

- **A. Trim the rebuild.** Keep rebuilding the whole view every frame but make it cheap: compute each
  element's style once per frame (today `Styled` is computed three times: `flow()`, `children()`,
  `node()`), cache `divider_for`'s parent lookup, drop or make incremental the whole-tree passes
  (`element_ids`, `ScrollWants`, `frame_mask`, `disclosure.sync`, `node_states`, the layout store's
  per-frame map refill), attach drag listeners only where needed instead of every node, and decode /
  upload cover images off the frame path. Low risk, quick wins, but cost still scales with page size.
- **B. Rebuild only what changed.** Split the view into cached pieces with GPUI's view caching
  (`AnyView::cached` / `Entity::cached`, vendor/gpui/src/view.rs), so a piece re-renders only when its
  own page nodes change; scrolling moves an offset without rebuilding content; a keystroke re-renders
  one text field; an animation repaints only the animated nodes. Real fix, cost scales with the
  change, but a bigger change to view code with stale-screen risk.
- **C (picked). A, then B.** Land A's trims first, measuring after each on Linux and Titan, then build
  B's cached pieces where the measurements say they're needed: scroll containers, text fields,
  animated nodes, long lists (the game grid, mod lists, browse lists). A's wins land early; the
  numbers decide how far B goes.

## 6. Decided parts of the how

- **Measurement first.** Before any optimisation, add a per-frame profile to the host (time spent in
  tree walk, style resolution, element build, layout, paint; nodes rebuilt per frame), exposed to the
  bench and to tests. Each optimisation lands with before/after numbers from the bench rows in §2.
- **Benches:** Linux runs on this desktop (cage headless, as in M2) or on Venus via sai-rs peer chats;
  Windows runs on Titan via `scripts/titan-bench.ps1` driven by an agent in Titan's desktop session
  (Titan has no GitHub runner since 2026-12-25). CI stays GitHub-hosted.
- **Invalidation model for B:** the page tree already knows which nodes a batch touched. Map each
  touched node to the cached piece that owns it and notify only those pieces. Style changes that
  cascade (theme variables, `group-hover`, inherited text styles, accent colour) must invalidate every
  piece that reads them; this is where stale-screen bugs hide, so it gets dedicated tests (change a
  variable / class on an ancestor, assert a cached descendant repaints).
- **Animations:** an animated node's tick notifies only its own piece (or paints through GPUI's
  per-frame animation without rebuilding), and hidden-by-class nodes stop animating.
- **Parity harness:** Electron (from hml-karui's node_modules, `--ozone-platform=x11` under cage
  headless, private D-Bus, random debug port, never 9333) and KarUI headless each render the same HML
  commit with the same throwaway profile at the same window size; a script collects key elements'
  bounds from both (Chromium via CDP, KarUI via the layout store) and compares. Runs in CI on Linux.
- **Execution:** subagent-driven, as M1/M2, with a ledger in `.superpowers/sdd/`; one worktree for
  the milestone branch that's removed after merge (its `target/` deleted).

- **Typing beyond caching:** if a fair bench still shows the React round trip over budget, a general
  optimistic local echo in controlled text fields (draw the typed character on the UI thread, then
  reconcile with React's answer) is allowed, because it applies to every field, not to the bench. It
  must stay correct when React rejects or rewrites the value, and must land with the
  "second synchronous commit" fix (call made in review).
- **Renderer work is in scope** (D3D11 / wgpu renderers, GPUI present and frame pacing) when the
  per-frame profile shows the time is there, not in the rebuild.

## 7. Left to the planner / builder

- The order of A's trims (measure, then cheapest-first is the default).
- Exactly where B's piece boundaries go (per scroll container, per list item, per text field, per
  animated subtree) and whether long lists need virtualisation beyond caching.
- How notifications map onto each platform API, and which HML notification options matter.
- The tolerance and element set for layout parity per screen.
- Whether the typing path's cross-thread round trip (UI thread to the page's React and back) needs
  its own change beyond B (the m2.md notes flag it).

## 8. Risks

- GPUI view caching may not fit KarUI's dynamic tree (pieces keyed by page node ids that come and go);
  if `cached` views can't be created/dropped cheaply per subtree, B falls back to coarser pieces.
- Windows' slowness may be partly in the D3D11 renderer or present path, not the rebuild; the profile
  in §6 must separate CPU build time from GPU/present time before B starts.
- Typing latency includes the React round trip; caching alone may not reach Electron's median.
