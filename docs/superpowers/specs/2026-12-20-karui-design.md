# KarUI: design

**Status:** draft for the owner's approval, 2026-12-20 (builder check done; owner's answers folded in).
**Owner:** darkharasho. **First app:** HML (`~/Documents/GitHub/hml`).
**Name:** KarUI — *karui* (軽い, "light") + UI. Packages and repo: `karui`.

## 1. Intent

The owner builds many desktop apps on Electron (22 in `~/Documents/GitHub`). Electron is heavy:
HML uses about 346 MB (PSS, Linux) for its game grid. The goal has always been a **lighter, faster,
less memory-hungry Electron**.

The first attempt, Rustron, kept the web engine and swapped Chromium for Servo. It works (M1–M3:
HML's main-process tests pass, windows, IPC, preload, dialogs and deep links run on real Servo), but
**Servo uses more memory than Electron** (+48% Linux, +112% Windows) and that is the one number that
matters most. Meanwhile the owner's sai-rs, a full chat editor with a terminal, is written in Rust on
GPUI and runs in **59 MB**.

So this project keeps Electron's *programming model* (main process in Node-style JS, the `electron`
API, React renderers, IPC) and replaces the *web engine* with native GPUI rendering: React renders to
GPUI elements, the way React Native renders to native views. Apps are **adapted, not rewritten**: the
owner accepted adapting each app's UI code in exchange for the memory win.

## 2. Goals, non-goals, anti-goals

**Goals**
1. HML runs on the project with its features working, on Windows and Linux (including Steam Deck).
2. Memory: HML's game grid at **≤ 50% of Electron's** memory on the same screen and data
   (Linux PSS, Windows private bytes) — target ≈ 100–175 MB vs 346 MB.
3. No slower than Electron: launch to first screen, scroll frame times, typing latency, IPC round trip
   (the Rustron M1 parity bench rows).
4. Adaptation stays small: HML's renderer is ~11,750 lines over 51 files; changes to adopt the
   project should stay **under ~10% of renderer lines** and be mechanical where possible.
5. After HML, the other React + Tailwind apps can adopt it the same way; the axidps in-game overlay is
   the planned second customer (§9).

**Non-goals (v1)**
- Running unmodified Electron apps, arbitrary HTML/CSS, or arbitrary web pages as app UI.
- Apps built on camera, WebRTC, `<webview>`/WebContentsView, or `<canvas>` drawing.
- macOS (later; GPUI supports it).
- Full accessibility parity with Chromium (GPUI's is limited; track as a known gap).
- The axidps overlay in v1 (§9).

**Anti-goals (failure even if it works)**
- Heavier or slower than Electron on any parity row.
- "Adaptation" that turns into a rewrite of an app's UI.
- A second JS engine in the process (one SpiderMonkey only).

## 3. Constraints

- Windows and Linux first; most HML users are on Windows, a sizeable share on Linux / Steam Deck
  (Gaming Mode is X11/XWayland — GPUI supports Wayland and X11).
- One JS engine: SpiderMonkey via Rustron's `rustron-js` (V8 would add a second engine and size).
  SpiderMonkey's known costs remain (JSON ~1.4× and sort+localeCompare ~2–2.7× slower than V8, from
  Rustron M1); they are tracked on the parity bench, not solved by this project.
- Public open source under the `darkharasho` account; the owner's real name must never appear in
  code, docs, commits or release text.
- Windows builds are code-signed (Azure Artifact Signing; see the owner's signing template).
- Builds and tests on the owner's machine run under `nice -n 19 taskset -c 0-3`, cargo `-j 4`.
- **A GPU is required.** GPUI renders on the GPU (DirectX on Windows, Vulkan on Linux). v1 has no
  software fallback: on start it detects a missing or unusable GPU and shows a clear message naming
  the problem, instead of a blank or crashing window. *(Claude's call, approved.)*

## 4. Approaches considered

1. **React renders native GPUI (chosen).** Keep React and the app's JS; swap `react-dom` for our own
   React renderer that sends create/update/remove operations to a GPUI window. JSX keeps HTML tag
   names and Tailwind `className`s; Tailwind is compiled to GPUI styles at build time. Adapting an
   app means replacing unsupported pieces only. Chosen because HML's React + Tailwind code mostly
   carries over and the memory should land near sai-rs's.
2. **Rust draws the UI, JS only holds state.** Lighter still, but every app's UI is rewritten in a
   second language; that throws away "adapt, don't rewrite". Rejected.
3. **A lean web engine from Rust parts (Blitz: Stylo, Taffy, Parley, Vello) plus our DOM.** Runs apps
   unchanged, but a long tail of CSS/DOM features and an uncertain memory win. Rejected once the
   owner accepted adaptation.
4. **Compile TSX to Rust.** Translating arbitrary React and hook logic to Rust isn't feasible. Rejected.
5. **Stay on Servo and trim it (Rustron M4).** Capped by how far Servo can be trimmed; already above
   Electron. Kept only as a fallback for apps that truly need a web engine.

## 5. Architecture

```
 one process
 ┌──────────────────────────────────────────────────────────────────────┐
 │ OS main thread: GPUI app + windows (native UI host)                  │
 │    ▲ UI ops (create/update/remove)          │ events, layout queries │
 │    │                                        ▼                        │
 │ renderer JS thread(s): one realm per window — React + our renderer   │
 │    ▲ IPC (ipcRenderer/ipcMain, structured clone)                     │
 │    ▼                                                                 │
 │ main JS thread: app's main process — rustron-js (Node) +             │
 │                 rustron-electron (the `electron` module)             │
 └──────────────────────────────────────────────────────────────────────┘
```

### 5.1 What carries over from Rustron
KarUI takes **its own copy** of the reused Rustron crates (renamed into the KarUI workspace) and is
free to change them, including upgrading `mozjs` (pinned to Servo's version in Rustron). Rustron is
frozen and doesn't need to keep building against KarUI's changes. *(Claude's call, approved.)*

- `rustron-js`: the Node-compatible runtime on SpiderMonkey (M2; HML's main tests pass on it).
- `rustron-electron`: the `electron` module, the `UiCommand`/`UiEvent` protocol between main-process
  JS and the UI host, the structured-clone IPC codec, preload/`contextBridge`, and its test suite
  recorded against real Electron 44.8.0 (M3 tasks 1–8). It was built engine-independent for a CEF
  fallback; GPUI becomes a new implementation of the UI host.
- `rustron-bench`: the parity bench (memory, launch, scroll, typing, IPC).
- From sai-rs (same owner): GPUI text input, markdown rendering (pulldown-cmark), and the `wry`
  webview pane (§5.8).

### 5.2 Processes and threads (owner-visible call: one process)
All windows live in **one process**. Each window's renderer JS runs in **its own SpiderMonkey realm**
on a renderer JS thread; main-process JS on its own thread; GPUI on the OS main thread, which never
blocks on JS (as Rustron M3 D1). One process is chosen for memory (no per-window process overhead).
Cost: a native crash takes the whole app down, where Electron would lose only a renderer. JS
exceptions don't crash anything. *(Claude's call, for memory; owner can overrule.)*

### 5.3 The React renderer
- A package that apps alias `react-dom` / `react-dom/client` to, built on `react-reconciler`.
  Supports `createRoot().render`, `createPortal`, refs, and React's event props.
- Host instances are numeric ids. Each React commit becomes one batched message of operations:
  create element (tag, props), set props (diff), set text, append/insert/remove child. The GPUI host
  applies a batch atomically and repaints once.
- Events flow back from GPUI to the renderer realm and are dispatched through a React-compatible
  synthetic event layer (bubbling, `stopPropagation`, `preventDefault`, `currentTarget`):
  click, mouse enter/leave/move/down/up, key down/up, focus/blur, change/input, submit, wheel/scroll,
  drag enter/over/leave/drop (with file paths).
- Controlled text inputs use a native GPUI input (from sai-rs) kept in sync with React `value`.

### 5.4 Elements
Supported in v1 (what HML uses, plus obvious neighbours): `div`, `span`, `p`, `h1`–`h6`, `ul`, `ol`,
`li`, `label`, `button`, `a` (opens via `shell.openExternal` or in-app handler), `form`, `input`
(text, password, search, number, checkbox, range), `textarea`, `select`/`option` (GPUI popup),
`img` (file/app/https/data URLs), inline `svg` (rendered from its markup), and `Markdown` (a
project component, replacing `marked` + `dangerouslySetInnerHTML`), plus `dialog` (modal layer),
`title` tooltips (HML has ~112), and `draggable` with `dataTransfer`. `img` also loads from the app's
own schemes registered with `protocol.handle` (HML's `hml-art://`). Unknown tags are an error in
development builds and render as `div` in release.

**Markdown (mod READMEs).** GitHub-flavoured markdown plus an allow-list of raw HTML that mod READMEs
commonly use: `img` (remote, lazy-loaded, size-capped), `br`, `table`/`thead`/`tbody`/`tr`/`th`/`td`,
`details`/`summary`, `center` and `align`, `a`, `b`/`i`/`em`/`strong`/`code`/`pre`, `hr`, `sub`/`sup`.
Everything else is dropped as text-safe output (no scripts, no styles). *(Claude's call, approved.)*

**Text selection.** Text is selectable and copyable **within one text block**: a `Markdown` element,
an element marked `select-text` (HML's log viewer), and inputs. Selection does not span separate
React elements across the page. `window.getSelection()` returns the selection in the focused block.
*(Claude's call, approved.)*

### 5.5 Styling
- **Tailwind** (HML uses Tailwind v4 via `@tailwindcss/vite`): a build plugin compiles every class
  candidate to a style record in a table shipped with the app. At runtime a `className` string is
  split and looked up (results cached per string), which also covers HML's ~70 template-literal
  classNames. Classes used in HML: flex/grid layout, spacing, sizing, text and font, borders and
  rounding, background, opacity, overflow, position/inset, truncate/line-clamp, cursor,
  pointer-events, ring/outline, backdrop-blur, `sr-only`.
- **Variants**: `hover:`, `focus:`, `focus-visible:`, `active:`, `disabled:`, `placeholder:`,
  `group-hover:`, and breakpoint `md:` map to GPUI interaction states / window-width queries.
- **Theme**: the `@theme` block and CSS variables in `main.css` become theme tokens; changing a
  token (HML's accent colour) restyles live.
- **Plain CSS**: HML's 165-line `main.css` (two `@keyframes`, one `@media`, `@apply`, a transition)
  is supported through a small CSS subset (lightningcss parsing; class selectors, variables, the
  properties Tailwind uses, simple transitions/keyframes on opacity/transform/colour). Anything
  outside the subset is a build-time error naming the rule.
- `style={{…}}` inline styles take the same property subset.
- Layout is Taffy (GPUI's own), so flexbox and grid behave as in the browser for the supported
  properties. Fonts: the app's bundled fonts plus system fonts.

### 5.6 DOM APIs the renderer provides
Sized to HML's actual use: refs to host elements with `focus()`, `blur()`, `scrollTop` (get/set),
`scrollIntoView()`, `getBoundingClientRect()` (synchronous query to the UI thread, rare);
`document.activeElement`; `document`/`window` `addEventListener` for key and visibility events;
`window.innerWidth/innerHeight` and `resize`; `document.visibilityState`; `navigator.clipboard`
(native clipboard); `localStorage` (per-app file store, synchronous); `requestAnimationFrame`;
`setTimeout`/`setInterval`; `fetch`; `window.getSelection()`, which returns the selection in the
focused text block, as §5.4 says (owner decision O1, M2).

Small read-only conveniences added in M2 (deviation D4 and the Task 11 ruling), because they come
straight from the layout store or the JS instance tree and save HML adaptation lines:
`offsetWidth`, `offsetHeight`, `offsetParent`, `scrollHeight`, `clientHeight`, `isConnected`,
`contains()`, `dataset`, `getAttribute(name)` (read from the props), `type` and `disabled`; and the
globals `HTMLElement`, `Element`, `Node`, `HTMLInputElement`, `HTMLTextAreaElement`,
`HTMLSelectElement`, `HTMLDetailsElement`, `HTMLDialogElement`, `KeyboardEvent` and `MouseEvent`, so
`instanceof` checks work. `document.documentElement` takes `data-*` attributes (through `dataset`
or `setAttribute`), which variants such as `[:root[data-x]_&]:` read.

`requestAnimationFrame` is a 16 ms timer, not synced to frames (deviation D3, M2): HML doesn't use
it; frame-synced rAF waits for an app that needs it. Element-to-element `draggable` drags with
`dataTransfer` (§5.4) are deferred to the second-customer milestone (deviation D2, M2); M2 provides
OS file drops only, which is all HML uses.

**Not provided** (adapt instead): `querySelector*`, `getElementById`, `MutationObserver`,
`innerHTML`, `<canvas>`. HML touches these in a handful of places (2 `MutationObserver`, 4 query
calls, 1 `innerHTML`); M2 adapted each in HML, with a `.karui.tsx` twin or code that runs on
both engines (spec §6a).

### 5.7 Windows, main process and preload
- `BrowserWindow` creates a GPUI window via the existing `UiCommand` protocol; frameless windows,
  drag regions, maximize/minimize/close and window state events map to GPUI window APIs.
- `loadFile`/`loadURL` of the app's `index.html` loads the app's **renderer bundle** (the JS that
  `index.html` would have loaded) into a new realm; the HTML file itself only supplies the script
  entry and title.
- Preload scripts run in their own realm and `contextBridge.exposeInMainWorld` copies the API into
  the page realm — real realm isolation, stronger than Rustron's emulation.
- `ipcMain`/`ipcRenderer` keep the M3 codec; within one process no serialization across processes is
  needed, but structured-clone semantics are kept so apps behave as on Electron.

### 5.8 Escape hatch: web panes
For content that must be web (an OAuth page, a third-party page), a `WebPane` element embeds the OS
webview via `wry`, reusing sai-rs's GPUI webview pane (WebView2 on Windows, WebKitGTK on Linux).
It costs memory only while shown. HML doesn't use it in v1; it exists so other apps aren't blocked,
and it is not a priority for the first milestones.

### 5.8a HML's Nexus Mods window (owner decision)
Today HML opens the Nexus Mods website in its own Chromium `BrowserWindow` (`src/main/nexus/
pagesWindow.ts`: a `persist:nexus` session, `will-download` capture, popup/navigation guards), and
Cloudflare's sign-in check passes only because it is real Chromium. On KarUI, **Nexus pages open in
the user's own browser** (`shell.openExternal`), and downloads arrive through Nexus's
"mod manager download" (`nxm://`) links handed to HML as a registered protocol client (deep links
already work in Rustron M3). The in-app Nexus window and its session are dropped on KarUI.
Manual-download capture from file pages without `nxm://` is not supported in v1.

### 5.9 Build and packaging
- The app keeps electron-vite / Vite. A project Vite plugin aliases `react-dom`, compiles Tailwind and
  `main.css` to style tables, and emits the renderer bundle. The main process bundle is unchanged.
- A `rustron`-style CLI (name follows the project) packages the app from its electron-builder config:
  Windows installer (signed) and Linux AppImage. Updates: electron-updater-compatible feed, as HML
  uses today. (Rustron M6 scope, carried over.)
- Users' data carries over on switch (Rustron M5 scope): HML's own settings files are already
  app-managed. Changed in M4 ([spec](2026-12-27-karui-m4-packaging-design.md), §4 and §5.4):
  - `localStorage` is not imported. HML keeps only an accent colour per game there and works it out again. The old
    files stay where they are.
  - `safeStorage` values are not migrated but read in place: KarUI uses Electron's format and key, both ways, so
    secrets also survive going back to Electron.

## 6. Measurement and gates

- Reuse the Rustron M1 parity bench on HML's game grid with recorded IPC data, Windows and Linux,
  6 runs each: memory, launch → first screen, scroll frame median and long frames, typing p50/p95,
  IPC round trip, JS errors.
- **First gate (the spike, before the full build):** a minimal renderer + GPUI host draws HML's
  game-grid screen from HML's real components. The measured process is the **whole app**: HML's main
  process running on the KarUI JS runtime and answering the grid's requests over real IPC (recorded
  data behind it, as Rustron M1 did), not a renderer alone. It must pass on **Linux and Windows**.
  **Go** if memory ≤ 50% of Electron's on both and launch is no slower; otherwise stop and report.
  *(Claude's calls, approved.)*
- **Ship gate:** every parity row passes on Windows and Linux, HML's main features work by hand,
  and HML's adaptation diff is under ~10% of renderer lines.

## 6a. Rollout (owner decisions)

- **HML builds on both Electron and KarUI until KarUI ships.** Every adaptation must work under
  `react-dom` on Electron too: KarUI's project components (`Markdown`, etc.) ship a web version, and
  replacements for DOM-only code (`MutationObserver`, `querySelectorAll` in `modalLayers.ts`, etc.)
  must run in both. This keeps a way back for users if KarUI misbehaves, and lets the parity bench
  compare one HML commit against itself. After KarUI ships and settles, Electron support is dropped.
- **Beta channel first.** The first KarUI builds of HML go to a separate opt-in beta channel; the
  main channel stays on Electron. Once the beta has proven itself, the main channel's
  electron-updater moves users in place (same `appId` `com.darkharasho.hml`, same install location,
  data migrated). Published versions can't be pulled back, so the in-place switch also ships a way
  back (an Electron build at a higher version) ready before it goes out.

## 7. Milestones (outline; each gets its own plan)

1. **Spike + gate** (§6): renderer, GPUI host, Tailwind compile for the grid screen, measured.
2. **Renderer complete for HML**: all elements, events, styling, DOM APIs above; HML adapted.
3. **Electron layer on GPUI**: `rustron-electron` UI host on GPUI; windows, dialogs, menus/tray as
   HML uses, deep links, single instance, IPC.
4. **Data carry-over, packaging, updates, signing.**
5. **Parity gate and ship HML.**
6. **Second customer**: next React + Tailwind app, then the axidps overlay study (§9).

## 8. Rustron's future

Rustron's repo stays as it is. Its engine-independent crates move to (or are depended on by) the new
project. The Servo host remains the fallback for apps that need a full web engine; M3 work in flight
(Windows path and IPC crash fixes) finishes and is kept, but no further Servo milestones are planned
unless an app needs them.

## 9. Later: the axidps overlay

The overlay draws into the game's frame, not its own window, at game frame rates. GPUI renders to its
own window today, so the overlay needs either an offscreen GPUI path or a drawing layer of our own on
wgpu/Vello behind the same renderer protocol. The renderer protocol (§5.3) must therefore not assume
GPUI: GPUI is one host implementation. The overlay's HTML/JS themes and plugins would move to the
component model; that migration is its own design.

## 10. Risks

- **GPUI is pre-1.0** and made for Zed: API churn, gaps (accessibility, IME edge cases). Mitigation:
  pin a version, wrap it behind our host layer, and lean on sai-rs's experience with it.
- **SpiderMonkey per-realm and per-thread memory** may eat into the win; the spike measures it.
- **Tailwind/CSS subset gaps** surface as build errors, which is intended; the subset grows with apps.
- **Event semantics** (focus order, keyboard shortcuts, text selection) are where React Native ports
  usually hurt; HML's keyboard handling (`document`/`window` key listeners and
  `webContents.cut/copy/paste/selectAll`) is the test.

## 11. Left to the builder

- The exact op encoding between renderer realm and GPUI host, and batching details.
- Whether renderer realms share one JS thread or get one each (measure memory).
- How style tables are represented and cached.
- The internal crate layout and how sai-rs's pieces are shared (copy vs shared crate).
- Animation scope beyond what HML's `main.css` uses.
- The renderer API and op protocol are sized for HML; generalising them waits for the second app
  (breaking changes before then are fine). *(Claude's call, approved.)*
