# KarUI M2: Renderer Complete for HML — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every element, event, style and DOM API that HML's renderer uses works on KarUI, and HML (on a `karui` branch that still runs on Electron) works by hand on Linux and Windows, with its adaptation under 10% of renderer lines.

**Architecture:** Four phases on the M1 pipeline (react-dom ops → `karui-tree` → GPUI host; host events → synthetic events). **A** adds the two missing channels: a layout store the renderer reads synchronously (measurement), and a global-listener mask so document/window listeners see every event. **B** finishes styling and brings back the build-time error. **C** adds the missing elements and inputs. **D** adapts HML, tests whole-app flows headless, fills the interactive bench rows and closes the milestone.

**Tech Stack:** Rust (GPUI vendored at `vendor/gpui`, SpiderMonkey via `karui-js`), TypeScript (`@karui/react-dom` on react-reconciler, `@karui/vite-plugin` on Tailwind v4 + lightningcss), pulldown-cmark (Markdown), vitest, cargo test on GPUI's test platform.

**Spec:** `docs/superpowers/specs/2026-12-20-karui-design.md` (§5.3–5.6, §6a, §7 item 2). Inputs: `docs/results/m1-decision.md` ("What M2 inherits"), `docs/results/2026-12-m1-linux.md` (style approximations).

## Owner decisions this plan relies on (2026-12-24)

- **O1 `getSelection`:** spec §5.4 wins. `window.getSelection()` returns the selection in the focused text block. §5.6 gets corrected in Task 23.
- **O2 Windows:** one renderer runtime per window stays. Its 6–7 MB (Linux) / ~12.5 MB (Windows) per extra window is accepted until a multi-window app needs better.
- **O3 HML changes:** go on a long-lived `karui` branch in `darkharasho/hml`, rebased on HML `main` and merged only once proven on Electron. KarUI's stage and bench pin a commit on that branch.

## Deviations for the owner to confirm at plan review

- **D1 Approximations allow-list (Task 5).** These CSS features are accepted with a fixed approximation and listed in the report; everything else is a build error:
  - `backdrop-filter` / `backdrop-blur-*` → none
  - `scale-*` and `scale()` in keyframes → none
  - `text-shadow` → none
  - `letter-spacing` / `tracking-*` → none (GPUI has no letter spacing)
  - `::-webkit-scrollbar*` → ignored
  - `-webkit-font-smoothing` / `antialiased` → ignored
  - `@media (prefers-reduced-motion)` → never matches
  - `translate-x/y` → relative offset (as M1 did)
  - `ring` → spread shadow
- **D2 Element-to-element `draggable` drags are deferred.** HML has none, only OS file drops (Task 17). Spec §5.4 lists `draggable` with `dataTransfer`; it moves to the second-customer milestone.
- **D3 `requestAnimationFrame` stays a 16 ms timer.** HML doesn't use it. Frame-synced rAF waits for an app that needs it.
- **D4 Small DOM conveniences beyond §5.6:** `offsetWidth`, `offsetHeight`, `offsetParent`, `scrollHeight`, `clientHeight`, `isConnected`, `contains()`, `dataset`, and the `HTMLInputElement`/`HTMLTextAreaElement` globals for `instanceof`. All come from the layout store or the JS instance tree, and they save HML adaptation lines. `querySelector*`, `MutationObserver` and `innerHTML` stay unprovided, as §5.6 says.

## Global Constraints

- One JS engine (SpiderMonkey). No second engine, no browser DOM, no webview for app UI.
- The UI thread never blocks on JS. JS may block on the UI for a bounded time, only in the layout-store read (Task 1), at most 100 ms.
- Every HML adaptation also works under `react-dom` on Electron (spec §6a). HML's own `npm test`, `npm run typecheck` and `npm run lint` pass on the `karui` branch.
- HML's adaptation diff (`src/renderer`, `main..karui`) stays under 10% of renderer lines: under 1,175 lines changed against 11,749 (corrected in Task 23: the plan first said 1,190 against 11,914; the real renderer line count at HML 634a969 is 11,749).
- Unsupported CSS fails the build, naming the rule (spec §5.5), apart from the D1 allow-list.
- The owner's real name never appears in code, docs, commits, CI logs or artifacts. Commits use `darkharasho`.
- Local builds and tests run as `nice -n 19 taskset -c 0-3`, cargo `-j 4`, vitest `--maxWorkers=2`.
- Tests never open windows on the owner's desktop. They use GPUI's test platform, `HeadlessAppContext`, or cage with a private D-Bus, as `tests/no_gpu.rs` does.
- Rust test commands follow `.github/workflows/ci.yml`. Every new `--test` target gets a Linux and a Windows step there.
- The op protocol stays host-agnostic (spec §9): new ops carry no GPUI types.

## Review Focus

1. **Measuring right after mount.** `ContextMenu` measures in `useLayoutEffect` before the host has laid the node out. The read must wait for the batch's layout (bounded) and not return zeros. Test: Task 1 `layout_read_waits_for_pending_batch`.
2. **Controlled inputs under fast typing.** React rewrites `value` while keystrokes are in flight; text must not jump or lose characters, in inputs, textareas and the number filter. Tests: Task 10 `number_input_rejects_letters_keeps_caret`, Task 12 `textarea_controlled_rewrite_keeps_caret`.
3. **Escape and outside-click ordering across layers.** The context menu (capture keydown) closes before the dialog, and the dialog before the dropdown, as in Chromium. Test: Task 21 `escape_closes_context_menu_then_dialog`.
4. **Removing a node while it is focused, hovered or being measured.** No panic, `document.activeElement` falls back to `body`, and a pending read returns null. Tests: Task 1 `layout_read_of_removed_node_is_null`, Task 2 `removing_focused_node_resets_active_element`.
5. **Long text blocks.** HML's log viewer shows thousands of lines in a `pre` with `select-text`. Scroll and selection stay responsive and memory stays flat. Test: Task 15 `select_text_in_10k_line_pre_under_budget`.

---

## Phase A — Measurement and event plumbing

### Task 1: Layout store and synchronous measurement

**Files:**
- Create: `crates/karui-host/src/layout_store.rs`, `crates/karui-host/tests/layout.rs`
- Modify: `crates/karui-host/src/view.rs` (publish after layout), `crates/karui-host/src/commands.rs` (page batch generation), `crates/karui-renderer/src/lib.rs` (op `karuiLayout`, store handle per page), `crates/karui-renderer/js/renderer_setup.js`, `packages/react-dom/src/elements.ts`, `packages/react-dom/src/ops.ts`
- Test: `crates/karui-host/tests/layout.rs`, `packages/react-dom/test/measure.test.tsx`

**Interfaces:**
- Produces (Rust): `pub struct LayoutStore` (`Arc` inside, cheap clone) with:
  - `publish(&self, generation: u64, nodes: impl Iterator<Item=(u64, NodeLayout)>)`
  - `read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout>`
  - `forget(&self, id: u64)`
- Produces (Rust): `pub struct NodeLayout { x: f32, y: f32, w: f32, h: f32, scroll_top: f32, scroll_height: f32, client_height: f32, visible: bool }`. Window coordinates, CSS px.
- Produces (JS op): `ops.karuiLayout(id) -> null | {x,y,width,height,scrollTop,scrollHeight,clientHeight,visible}`. It passes the page's last committed generation; the host bumps the generation per applied batch.
- Produces (ops): pseudo-props `__scrollTop` (number) and `__scrollIntoView` (`true`), queued with `queuePseudo`.
- Produces (TS, `KarElement`): `getBoundingClientRect()`, `offsetWidth`, `offsetHeight`, `offsetParent` (`null` when not `visible`), `scrollTop` get/set, `scrollHeight`, `clientHeight`, `scrollIntoView()`, `isConnected`, `contains(other)`, `dataset`.

- [ ] **Step 1: Write the failing tests.**
  - Rust `layout.rs`:
    - `layout_reports_bounds_after_paint`: a 100×40 div at (10,20) reads `{x:10,y:20,w:100,h:40}`.
    - `layout_read_waits_for_pending_batch`: a batch applied, then read before paint, returns the new node's bounds once the frame runs, not `None`.
    - `layout_read_times_out_at_100ms`: no frame ever runs → `None`, elapsed between 100 and 150 ms.
    - `layout_read_of_removed_node_is_null`.
    - `scroll_top_pseudo_prop_scrolls_container`: an `overflow-y-auto` container with 1000 px of content; `__scrollTop: 300` → `scroll_top == 300`.
    - `scroll_into_view_brings_child_into_viewport`.
  - TS `measure.test.tsx` (bridge mock answering `karuiLayout`):
    - `getBoundingClientRect returns host layout`
    - `offsetParent is null for hidden nodes`
    - `contains follows the instance tree`
    - `isConnected is false after removal`
    - `scrollTop setter queues __scrollTop`
- [ ] **Step 2: Run them and confirm they fail.**
  - `nice -n 19 taskset -c 0-3 cargo test --release -p karui-host --test layout -j 4` → fails to compile (no `layout_store`).
  - `npx vitest run --maxWorkers=2 packages/react-dom/test/measure.test.tsx` → FAIL.
- [ ] **Step 3: Implement.**
  - **Store:** `LayoutStore` is a `Mutex<HashMap<u64, NodeLayout>>` plus a `Condvar` and the published generation.
  - **Publishing:** `WindowView` publishes, after each prepaint, every element node (not text nodes). The view already knows bounds through `bounds_of`. Scroll state comes from the node's `ScrollHandle`.
  - **Generations:** `HostCore` bumps the page's generation on each applied batch. The renderer's op blocks on the `Condvar` until `published >= want` or the timeout. `forget` runs on remove.
  - **Store per page:** the store is created per page in `prestart.rs` and handed to both the view and the renderer runtime.
- [ ] **Step 4: Run both commands again and confirm they pass.** Also run `cargo test --release -p karui-host --test events --test view` to confirm nothing regressed.
- [ ] **Step 5: Add the `layout` test to both host steps in `ci.yml`, then commit.**
  `git commit -m "host: layout store for synchronous measurement; element measure and scroll APIs"`

### Task 2: Global listeners, capture phase, and the remaining pointer, key and visibility events

**Files:**
- Modify: `packages/react-dom/src/events.ts`, `crates/karui-renderer/js/dom.js` (`eventTarget`), `crates/karui-tree/src/props.rs` (`EventMask`), `crates/karui-tree/src/ops.rs` (new op), `crates/karui-host/src/interact.rs`, `crates/karui-host/src/view.rs`, `crates/karui-host/src/events.rs`
- Test: `packages/react-dom/test/events.test.tsx`, `crates/karui-host/tests/events.rs`, `crates/karui-tree/tests/tree.rs`

**Interfaces:**
- Produces (op): `["l", eventType, on]` sets the page-wide listener mask, which tells the host to send `eventType` for any node, even without an `onX` prop. `dom.js` emits it when the first document/window listener of a type is added and the last one removed.
- Produces (`EventMask`): adds `MOUSE_MOVE`, `KEY_UP`, `SCROLL`, `WHEEL`, `SUBMIT`, `TOGGLE`, `DRAG`, `INPUT` (bit 12 upward).
- Produces (`HANDLERS`):
  - `mouseenter`/`mouseleave` (target-only, as in React)
  - `mousemove`, `keyup`, `wheel`, `scroll` (target-only for elements; window capture still sees it)
  - `submit`, `toggle`, `dragenter`/`dragover`/`dragleave`/`drop`
- Produces (host events): `{"type":"visibilitychange","state":"visible"|"hidden"}`, plus window `focus`/`blur` (`target:null`).
- Produces (`dom.js`): `addEventListener(type, fn, capture)`, where `capture` is `true` or `{capture:true}`.
  - Capture listeners on `window` and then `document` run before the target's bubble path; bubble listeners on `document` and then `window` run after it. React's own handlers run in between (React root listeners behave as Chromium's do relative to document listeners).
  - `e.defaultPrevented` set by React handlers is visible to later document/window bubble listeners.
- Produces: a `mousedown` whose default is prevented makes the renderer send `__refocus` (the previously focused id). The host restores that focus, so a button press doesn't steal it, as `ui.tsx:387` relies on.

- [ ] **Step 1: Write the failing tests.**
  - `events.test.tsx`:
    - `document capture keydown runs before element handler`
    - `window bubble listener sees defaultPrevented from React`
    - `mouseenter does not bubble`
    - `prevented mousedown queues __refocus`
    - `removing_focused_node_resets_active_element` (`document.activeElement === document.body`)
  - `tree.rs`: `listener_op_sets_page_mask`.
  - Host `events.rs`:
    - `mousedown_reaches_document_without_onmousedown`: mask `l mousedown` set → a mousedown on a plain div sends `mousedown` with that div as target.
    - `mouse_enter_leave_fire_once_per_crossing`
    - `keyup_sent_to_focused_node`
    - `window_deactivate_sends_blur_and_visibility_hidden_on_minimize`
- [ ] **Step 2: Run them and confirm they fail.**
  `npx vitest run --maxWorkers=2 packages/react-dom`; `cargo test --release -p karui-tree -p karui-host --test events -j 4`
- [ ] **Step 3: Implement.**
  - **Listener mask:** stored on the page in `HostCore` and consulted by `pointer_listeners` and `key` interception alongside node masks.
  - **Enter/leave:** come from GPUI hover changes per node with an enter/leave mask. Move is throttled to one per frame.
  - **Visibility:** comes from window activation and minimise callbacks. `document.visibilityState` becomes a getter backed by the last event.
- [ ] **Step 4: Run both commands and confirm they pass.**
- [ ] **Step 5: Commit.**
  `git commit -m "events: global listener mask, capture phase, enter/leave/move, keyup, visibility, refocus on prevented mousedown"`

### Task 3: Scroll and wheel events

**Files:**
- Modify: `crates/karui-host/src/view.rs`, `crates/karui-host/src/events.rs`, `packages/react-dom/src/events.ts`
- Test: `crates/karui-host/tests/events.rs`, `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Consumes: Task 1 `LayoutStore` (updated on scroll) and Task 2 masks `SCROLL`/`WHEEL`.
- Produces (host events):
  - `{"type":"scroll","target":id,"scrollTop":f,"scrollHeight":f,"clientHeight":f}`, at most once per frame per node. Sent when the node has `onScroll`, or when any window/document capture `scroll` listener exists.
  - `{"type":"wheel","target":id,"deltaX":f,"deltaY":f}`.
- Produces: `e.currentTarget.scrollTop/scrollHeight/clientHeight` read inside an `onScroll` handler equal the payload, because the store is updated before dispatch.

- [ ] **Step 1: Write the failing tests.**
  - `scroll_event_carries_metrics`: wheel 120 px on a scroll container → one `scroll` event with `scrollTop == 120`.
  - `scroll_events_coalesce_per_frame`
  - TS: `onScroll currentTarget reads payload metrics` (LogViewer's at-bottom check: `scrollHeight - scrollTop - clientHeight < 4`).
- [ ] **Step 2: Run them and confirm they fail** (same commands as Task 2).
- [ ] **Step 3: Implement.** Hook GPUI `on_scroll_wheel` and the scroll handle's offset change; publish to the store first, then send.
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "events: scroll and wheel with scroll metrics"`

## Phase B — Styling

### Task 4: Platform files and strict CSS reporting in the Vite plugin

**Files:**
- Modify: `packages/vite-plugin/src/index.ts`, `packages/vite-plugin/src/compileClasses.ts`
- Create: `packages/vite-plugin/src/approximations.ts`
- Test: `packages/vite-plugin/test/plugin.test.ts`, `packages/vite-plugin/test/compileClasses.test.ts`

**Interfaces:**
- Produces: plugin option `strict: boolean` (default `true`; env `KARUI_CSS_STRICT=0` turns it off for development). In strict mode the build fails if any candidate or `main.css` rule lands in `Dropped[]` and is not in `APPROXIMATED`. The error lists every offending candidate or rule with its file and line, not just the first.
- Produces: `export const APPROXIMATED: { match: (decl: string) => boolean; note: string }[]`, exactly the D1 list. Approximated items still go to `karui-styles.report.txt` under an `approximated:` heading.
- Produces: **platform files.** When resolving a relative import `./X` from app code, the plugin tries `X.karui.tsx`, `X.karui.ts`, then the normal file, the way React Native resolves `.native`. Only the KarUI build does this; Electron's electron-vite never sees it.

- [ ] **Step 1: Write the failing tests.**
  - `strict build fails listing every unsupported rule`: fixture with `skew-x-3` and `@container` → the error contains both, with locations.
  - `approximated rules pass and are reported`: `backdrop-blur-sm` → build OK, report has `approximated: backdrop-blur-sm (none)`.
  - `karui platform file wins over the plain file`: fixture `Foo.tsx` + `Foo.karui.tsx` → the bundle contains the karui marker string.
- [ ] **Step 2: Run them and confirm they fail.** `npx vitest run --maxWorkers=2 packages/vite-plugin`
- [ ] **Step 3: Implement.** Use a `resolveId` hook for platform files and a `buildEnd` check for strict mode.
- [ ] **Step 4: Run the tests and confirm they pass.** Then run the HML KarUI build with `KARUI_CSS_STRICT=0` and save the report's unsupported list to `docs/notes/m2-css-backlog.md`. Tasks 5–8 burn it down.
- [ ] **Step 5: Commit.** `git commit -m "vite-plugin: strict unsupported-CSS error, D1 approximations, .karui platform files"`

### Task 5: The remaining variants

**Files:**
- Modify: `packages/vite-plugin/src/compileClasses.ts` (`VARIANTS`, `splitCandidate`), `crates/karui-tree/src/table.rs` (`ResolvedStyle` slots), `crates/karui-host/src/view.rs` (variant application)
- Test: `packages/vite-plugin/test/compileClasses.test.ts`, `crates/karui-host/tests/view.rs`

**Interfaces:**
- Produces variants (TS name → host meaning):
  - `group-focus-within` (an ancestor `group` contains the focused node)
  - `group-focus-visible`
  - `peer-checked` (the nearest previous sibling with class `peer` is a checked input)
  - `has-checked`, `has-disabled`, `has-focus-visible` (from `has-[:checked]` etc.: some descendant matches)
  - `open` (from `[&[open]]:`: the node has the `open` prop)
  - `max-w:<px>` and `min-w:<px>` (from `max-[Npx]:`, `min-[Npx]:`, and `sm/md/lg/xl/2xl` as min-widths 640/768/1024/1280/1536), matched against the window's inner width
- Produces: the `ResolvedStyle` variant slots become a `Vec<(VariantKey, Decl)>` in table order, so later classes win as in CSS. Width variants re-resolve on `resize`.
- Unsupported: `after:`/`before:` pseudo-elements stay unsupported and error. HML replaces its one use (Task 20).

- [ ] **Step 1: Write the failing tests.**
  - TS: one snapshot per variant spelling from HML (`group-focus-within:text-fg`, `peer-checked:bg-ember`, `has-[:checked]:ring-1`, `[&[open]]:bg-raised`, `max-[1000px]:sr-only`) → the expected `variant` key.
  - Host:
    - `peer_checked_applies_when_previous_peer_input_checked`
    - `has_checked_applies_to_label_wrapping_checked_radio`
    - `max_width_variant_toggles_on_resize` (1200 → 900 px wide makes `sr-only` apply)
    - `open_variant_follows_open_prop`
- [ ] **Step 2: Run them and confirm they fail.** `npx vitest run --maxWorkers=2 packages/vite-plugin`; `cargo test --release -p karui-host --test view -j 4`
- [ ] **Step 3: Implement.** The view computes per-frame node state flags (checked, focus-within, has-*) in one tree pass before styling.
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "styling: group-focus-*, peer-checked, has-*, open and width variants"`

### Task 6: Missing properties and length forms

**Files:**
- Modify: `crates/karui-tree/src/decl.rs` (`decl!` fields), `packages/vite-plugin/src/compileClasses.ts` (`mapDeclaration`), `packages/vite-plugin/src/cssValue.ts`, `crates/karui-host/src/style_map.rs` (`base_refinement`), `crates/karui-tree/src/props.rs` (`LEN_KEYS`, `react_style`), `crates/karui-host/src/view.rs`
- Test: `packages/vite-plugin/test/compileClasses.test.ts`, `crates/karui-host/tests/style_map.rs`, `crates/karui-tree/tests/tree.rs`

**Interfaces:**
- Produces `Decl` fields:
  - `flexBasis` (length)
  - `fontVariantNumeric: "tabular-nums"` → GPUI `FontFeatures` `tnum`
  - `textTransform: "uppercase"|"lowercase"`, applied to the text before shaping
  - `whiteSpace: "normal"|"nowrap"|"pre"|"pre-wrap"`
  - `width`/`height` `"fit"`
  - `objectPosition` (x%, y%)
  - `aspectRatio` (f32)
  - `textAlign`, now inherited by descendants
  - `outline` (width, colour, offset) → a spread shadow like `ring`, so `main.css`'s `:focus-visible` outline and `outline-*` classes draw
- Produces length kinds: `{vw: f}`, `{vh: f}`, and `{calc: [{vw|vh|px|pct: f}, ...]}` (a sum), resolved at layout against the viewport or parent. This covers `max-w-[calc(100vw-2rem)]`.
- Produces: in inline `style`, a numeric `lineHeight` is unitless (a multiple of font size), as in React DOM. `width: "37%"` keeps working.
- Produces: `StyleTable::resolve` results are cached per `(class string, variant-state bits)`, so a re-render with the same `className` does no allocation (M1 deferred item).

- [ ] **Step 1: Write the failing tests.**
  - TS: `basis-0`, `tabular-nums`, `uppercase`, `whitespace-pre`, `w-fit`, `object-[center_35%]`, `aspect-[3/4]` and `max-w-[calc(100vw-2rem)]` and `outline-2 outline-ember` each map to the expected `Decl` JSON.
  - Rust:
    - `flex_1_has_zero_basis`
    - `calc_vw_resolves_against_viewport`: 1000 px wide window → 968 px
    - `text_align_inherits_into_nested_rows`
    - `inline_numeric_line_height_is_unitless`: `lineHeight: 1.5` at 14 px font → 21 px
    - `resolve_cache_hits_for_same_class_string`
- [ ] **Step 2: Run them and confirm they fail.** `npx vitest run --maxWorkers=2 packages/vite-plugin`; `cargo test --release -p karui-tree -p karui-host --test style_map -j 4`
- [ ] **Step 3: Implement**, following "adding a property end to end": `decl!` → `mapDeclaration` → `base_refinement` → `LEN_KEYS`.
- [ ] **Step 4: Run the tests and confirm they pass.** Remove the closed items from `docs/notes/m2-css-backlog.md`.
- [ ] **Step 5: Commit.** `git commit -m "styling: flex-basis, tabular-nums, text-transform, white-space, fit, object-position, aspect, calc/vw lengths, inherited text-align, cached resolve"`

### Task 7: Live theme variables

**Files:**
- Modify: `packages/vite-plugin/src/compileClasses.ts` (`resolveThemeValue`), `packages/vite-plugin/src/color.ts`, `crates/karui-tree/src/decl.rs` (colour value form), `crates/karui-tree/src/ops.rs` (new op), `crates/karui-host/src/style_map.rs`, `crates/karui-renderer/js/dom.js` (`documentElement.style`)
- Test: `packages/vite-plugin/test/compileClasses.test.ts`, `crates/karui-host/tests/style_map.rs`, `crates/karui-renderer/tests/runtime.rs`

**Interfaces:**
- Produces: colour values in the table may be `{var: "--color-ember", fallback: "#rrggbbaa", alpha?: f}`, or `{mix: [colorA, colorB, pct], space: "srgb"|"oklab"}` for `color-mix()` whose inputs include a var. Values that are constant at build time stay baked, as today.
- Produces (op): `["v", name, value | null]` sets or unsets a page variable. `documentElement.style.setProperty/removeProperty` emit it; `getPropertyValue` reads the JS map.
- Produces: the host keeps `HashMap<String, Hsla>` per page, resolves var and mix colours at styling time, and marks the window dirty when a variable changes. Everything restyles on the next frame.

- [ ] **Step 1: Write the failing tests.**
  - TS: `theme colour referencing @theme token compiles to var form`, and `color-mix with a var compiles to mix form`.
  - Rust: `setting_var_restyles_bg`: `bg-ember` → set `--color-ember` to `#00ff00` → the node's background is green next frame.
  - Runtime: `setProperty emits v op`.
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.** Variables that `gameTheme.ts` sets must be the ones `@theme` tokens reference, so HML's accent works unchanged.
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "styling: live CSS variables and color-mix for theme tokens"`

### Task 8: Transitions and keyframe animations

**Files:**
- Create: `crates/karui-host/src/animate.rs`, `crates/karui-host/tests/animate.rs`
- Modify: `packages/vite-plugin/src/compileClasses.ts` (`compileRoot`: `@keyframes`, `transition*`, `animation*`, `animate-spin/pulse`), `crates/karui-tree/src/decl.rs`, `crates/karui-host/src/view.rs`
- Test: `crates/karui-host/tests/animate.rs`, `packages/vite-plugin/test/compileClasses.test.ts`

**Interfaces:**
- Produces `Decl` fields:
  - `transition: {props: ["opacity"|"color"|"backgroundColor"|"borderColor"|"width"|"offset"], ms: u32, ease: "linear"|"ease"|"ease-in"|"ease-out"|"ease-in-out"}`
  - `animation: {name, ms, iterations: u32 | "infinite", ease}`
- Produces: the table's `keyframes: {name: [{at: 0..1, opacity?, offsetX?, offsetY?, rotate?}]}`. A keyframe `scale` is approximated away (D1).
- Produces (host): `Animator` per window keeps start times per `(node, property)`.
  - A transition starts when a transitioned property's resolved value changes, and interpolates from the current value.
  - `rotate` applies only to `svg` nodes, using GPUI `with_transformation`; this is `animate-spin` on HML's spinner.
  - Animations request frames only while running. An idle window draws nothing, which protects the quiet-time memory trim.

- [ ] **Step 1: Write the failing tests.**
  - `opacity_transition_interpolates`: 200 ms ease-linear, sampled at 100 ms → 0.5 ± 0.05.
  - `toast_in_keyframes_offset_and_fade`
  - `spin_rotates_svg_only`
  - `idle_after_animation_requests_no_frames`
  - TS: HML's `@keyframes toast-in`/`dialog-in`, `transition-[width]` and `animate-pulse` compile to the expected JSON.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test animate -j 4`; `npx vitest run --maxWorkers=2 packages/vite-plugin`
- [ ] **Step 3: Implement.** The vite plugin parses `@keyframes` with lightningcss and keeps only opacity, translate and rotate; anything else is a strict error unless it's in D1.
- [ ] **Step 4: Run the tests and confirm they pass.** Then run HML's KarUI build with strict mode on; the unsupported list in `m2-css-backlog.md` must be empty apart from `after:` (Task 20). Delete the note once it is.
- [ ] **Step 5: Add `animate` to `ci.yml`, then commit.** `git commit -m "styling: transitions and keyframe animations (opacity, colour, width, offset, svg rotate)"`

## Phase C — Elements and inputs

### Task 9: The remaining tags, forms, links, `inert`, and unknown tags

**Files:**
- Modify: `crates/karui-tree/src/tree.rs` (`Tag`), `crates/karui-tree/src/props.rs` (`href`, `inert`, `open`, `checked`, `name`, `type` for buttons), `crates/karui-host/src/view.rs`, `crates/karui-host/src/interact.rs`, `packages/react-dom/src/hostConfig.ts` (`createInstance`), `packages/react-dom/src/events.ts`
- Test: `crates/karui-tree/tests/tree.rs`, `crates/karui-host/tests/events.rs`, `packages/react-dom/test/hostConfig.test.tsx`, `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Produces `Tag` variants: `H4, H5, H6, Ol, A, Form, Aside, Fieldset, Legend, Output, Pre, Code, Textarea, Select, Option, Details, Summary`. `Pre` defaults to `whiteSpace: pre` and the monospace font; `Code` defaults to monospace.
- Produces: **links.** A click on `a[href]` with `http:`, `https:` or `mailto:` that React didn't `preventDefault` sends `RendererOutput::OpenExternal(href)`, which the host routes to `shell.openExternal`. Nothing happens for other schemes.
- Produces: **forms, in react-dom.**
  - A click on `button` (type `submit`, which is the default inside a form) or Enter `keydown` in a single-line input inside a `form` dispatches a synthetic `submit` on the form, unless the click or keydown was default-prevented.
  - `type="button"` never submits.
- Produces: **fieldsets.** `fieldset[disabled]` disables every descendant control: no focus, no events, and `disabled:` variants apply.
- Produces: **`inert`.** On `inert` (React 19 boolean prop), the node and its subtree receive no pointer or keyboard events and can't be focused. Focus inside moves to `body`.
- Produces: **image URLs.** `img` also loads `file:` URLs and the app's own `app:`-relative paths (resolved against the page's app dir), next to the existing `data:`, `http(s)` and `protocol.handle` schemes (spec §5.4).
- Produces: **unknown tags.** `createInstance` throws `KarUI: <tag> is not supported` when `process.env.NODE_ENV !== 'production'`. Release builds keep the host's div fallback and warning.

- [ ] **Step 1: Write the failing tests.**
  - TS:
    - `button click inside form dispatches submit`
    - `type=button does not submit`
    - `Enter in input submits enclosing form`
    - `prevented click does not submit`
    - `unknown tag throws in development`
  - Host:
    - `inert_subtree_ignores_clicks_and_focus`
    - `fieldset_disabled_blocks_descendant_input`
    - `link_click_requests_open_external`
    - `pre_preserves_whitespace`
    - `img_loads_file_url_and_app_relative_path`
- [ ] **Step 2: Run them and confirm they fail.** `npx vitest run --maxWorkers=2 packages/react-dom`; `cargo test --release -p karui-tree -p karui-host --test events -j 4`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "elements: h4-h6, ol, a, form submit, aside, fieldset, legend, output, pre, code; inert; dev error for unknown tags"`

### Task 10: Checkbox, radio, password, number and range

**Files:**
- Create: `crates/karui-host/src/controls.rs`
- Modify: `crates/karui-host/src/view.rs` (`input_type` dispatch at `view.rs:715`), `crates/karui-host/src/text_input.rs` (mask, char filter), `crates/karui-host/src/interact.rs`, `packages/react-dom/src/elements.ts` (`checked`), `packages/react-dom/src/events.ts`
- Test: `crates/karui-host/tests/controls.rs`, `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Produces: **checkbox and radio.** These render a box (or circle) styled by the node's classes. Unstyled, they are 16 px with the theme's border colour. When an app hides the native box with `sr-only` or `appearance-none`, as HML does, only the label and peer styling show.
  - Clicking the input, or its wrapping or `htmlFor` label, sends `{"type":"change","target":id,"checked":bool}`.
  - The controlled `checked` prop is authoritative; the host shows `checked` from props after each batch, like the text `__restoreValue` flow.
  - `name` groups radios only for keyboard arrow movement. React state decides what's checked.
- Produces: **password.** `TextInput` mask mode shows `•` per grapheme. Copy and cut are disabled.
- Produces: **number.** `TextInput` filter accepts `[0-9]`, one leading `-` and one `.`, and ArrowUp/ArrowDown step by `step` (default 1) within `min`/`max`.
- Produces: **range.** A track plus a thumb. Dragging or arrow keys send `input` with `value` as a string, snapped to `step` within `min`/`max` (defaults 0, 100, 1).
- Produces (`events.ts`): `change` with `checked` runs `onChange`, and `e.target.checked` reads the payload.

- [ ] **Step 1: Write the failing tests.**
  - `checkbox_click_sends_checked_true_then_controlled_false_reverts`
  - `label_click_toggles_wrapped_radio`
  - `password_renders_bullets_and_blocks_copy`
  - `number_input_rejects_letters_keeps_caret` (type `1a2` → value `12`, caret at 2)
  - `range_drag_snaps_to_step`
  - TS: `checkbox change exposes target.checked`
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test controls -j 4`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Add `controls` to `ci.yml`, then commit.** `git commit -m "inputs: checkbox, radio, password, number, range"`

### Task 11: Editing commands and selection on focused fields

**Files:**
- Modify: `crates/karui-host/src/text_input.rs`, `crates/karui-host/src/commands.rs`, `crates/karui-electron/src/` (`webContents.cut/copy/paste/selectAll` handlers; find them with `grep -rn selectAll crates/karui-electron/src`), `packages/react-dom/src/elements.ts`, `packages/react-dom/src/events.ts`
- Test: `crates/karui-host/tests/events.rs`, `crates/karui-electron/tests/` (existing webContents suite), `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Produces (host): `HostCore::edit(window_id, EditCommand)`, where `enum EditCommand { Cut, Copy, Paste, SelectAll }`. It acts on the focused `TextInput`, or on the focused `select-text` block for Copy and SelectAll (Task 15), and is a no-op otherwise.
- Produces: `webContents.cut()/copy()/paste()/selectAll()` from the main process route to `HostCore::edit` for that window. This is how HML's context menu works.
- Produces: input and keyup events carry `selectionStart`/`selectionEnd` (UTF-16 offsets, as in the DOM). `KarInputElement.selectionStart/selectionEnd/readOnly` read the last values, and `select()` keeps working.
- Produces: globals `HTMLInputElement = KarInputElement` and `HTMLTextAreaElement = KarTextAreaElement` for `instanceof` (D4). `isContentEditable` is `false`.

- [ ] **Step 1: Write the failing tests.**
  - `edit_cut_removes_selection_and_fills_clipboard`
  - `edit_paste_inserts_at_caret_and_sends_input`
  - `select_all_then_copy_on_unfocused_page_is_noop`
  - electron: `webcontents_copy_routes_to_focused_window`
  - TS: `input event updates selectionStart/End`, and `instanceof HTMLInputElement`.
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** `cargo test --release -p karui-host --test events -p karui-electron -j 4`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 5: Commit.** `git commit -m "inputs: cut/copy/paste/selectAll via webContents; selection offsets; HTMLInputElement globals"`

### Task 12: Multi-line `textarea`

**Files:**
- Modify: `crates/karui-host/src/text_input.rs` (multi-line mode: line wrapping, vertical caret movement, scroll-to-caret), `crates/karui-host/src/view.rs`, `crates/karui-host/src/interact.rs`
- Test: `crates/karui-host/tests/controls.rs`

**Interfaces:**
- Produces: `TextInput::multi_line(bool)`. In multi-line mode, Enter inserts `\n` and never submits a form, and Up/Down/Home/End/PageUp/PageDown work per visual line. `rows` sets the minimum height; the box scrolls internally.
- Consumes: Task 10's controlled-value flow, and Task 11's edit commands and selection offsets.

- [ ] **Step 1: Write the failing tests.**
  - `textarea_enter_inserts_newline`
  - `textarea_down_moves_by_visual_line`
  - `textarea_controlled_rewrite_keeps_caret`: React uppercases each keystroke; caret stays at the end after 20 quick keys.
  - `textarea_50k_chars_edits_under_16ms` (HML's raw config editor): one keystroke's handling under 16 ms in release.
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test controls -j 4`
- [ ] **Step 3: Implement.** Port sai-rs's multi-line editing (it's the same owner's code; see `~/Documents/GitHub/sai-rs`) and keep `TextInput`'s single-line behaviour unchanged.
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "inputs: multi-line textarea"`

### Task 13: `select` and `option`

**Files:**
- Modify: `crates/karui-host/src/controls.rs`, `crates/karui-host/src/view.rs`
- Test: `crates/karui-host/tests/controls.rs`

**Interfaces:**
- Produces: `select` renders its selected option's text in the node's box. A click or Space/Enter opens a popup in the window's overlay layer, listing the `option` children (their text, `value`, and `disabled`).
  - Choosing an option, or Up/Down while closed, sends `{"type":"change","target":selectId,"value":optionValue}`.
  - Escape or an outside click closes the popup. The controlled `value` prop picks the shown option.
- Consumes: the overlay layer (`view.rs::overlay`) and Task 2's masks.

- [ ] **Step 1: Write the failing tests.**
  - `select_click_opens_popup_listing_options`
  - `choosing_option_sends_change_with_value`
  - `disabled_option_not_choosable`
  - `escape_closes_popup_without_change`
  - `arrow_down_on_closed_select_changes_value`
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** `cargo test --release -p karui-host --test controls -j 4`
- [ ] **Step 5: Commit.** `git commit -m "inputs: select popup"`

### Task 14: `details`/`summary`, `dialog`, and `title` tooltips

**Files:**
- Modify: `crates/karui-host/src/view.rs`, `crates/karui-host/src/interact.rs`, `packages/react-dom/src/elements.ts` (`open` property, `show()`, `close()`), `packages/react-dom/src/events.ts`
- Test: `crates/karui-host/tests/events.rs`, `packages/react-dom/test/events.test.tsx`

**Interfaces:**
- Produces: **details and summary.** A click on a `summary` toggles its `details`' `open` and sends `{"type":"toggle","target":detailsId,"open":bool}`. While `open` is false, children other than the summary are not drawn.
  - The element's `open` property reads and writes the `open` pseudo-prop (`ui.tsx` closes menus with `menu.open = false`).
  - `[&::-webkit-details-marker]:hidden` is accepted; there is no marker to hide.
- Produces: **dialog.** It's drawn only when `open`. `show()` and `close()` set the pseudo-prop `open`, and `close()` dispatches `close`. `showModal()` throws "not supported; use modal layers"; HML doesn't call it.
- Produces: **tooltips.** `title` shows a GPUI tooltip after 500 ms of hover, using the node's text style and the theme's raised colour.

- [ ] **Step 1: Write the failing tests.**
  - `summary_click_toggles_details_and_sends_toggle`
  - `closed_details_hides_body`
  - `dialog_show_close_roundtrip_dispatches_close`
  - `title_shows_tooltip_after_hover_delay`
  - TS: `details.open = false queues open pseudo-prop`
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** `cargo test --release -p karui-host --test events -j 4`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 5: Commit.** `git commit -m "elements: details/summary, dialog show/close, title tooltips"`

### Task 15: Text selection in blocks and `getSelection`

**Files:**
- Create: `crates/karui-host/src/selection.rs`, `crates/karui-host/tests/selection.rs`
- Modify: `crates/karui-host/src/view.rs` (blocks with `select_text` from `decl.rs:326`), `crates/karui-renderer/js/dom.js` (`getSelection`), `crates/karui-renderer/src/lib.rs`
- Test: `crates/karui-host/tests/selection.rs`, `crates/karui-renderer/tests/runtime.rs`

**Interfaces:**
- Produces: a node whose style has `select_text` (Tailwind `select-text`) is a **selection block**. Drag, double-click (word), triple-click (line) and Shift+click select within that block's text, including its nested text nodes, never across blocks. Ctrl/Cmd+C and `EditCommand::Copy` copy the text, and a click elsewhere clears it.
- Produces: the host pushes `{"type":"selectionchange","text":string}` (`""` when cleared). `window.getSelection()` returns `{ toString(): string, rangeCount: 0|1, isCollapsed: bool }` from the last value (O1).
- Produces: `Markdown` blocks (Task 16) are selection blocks by default.

- [ ] **Step 1: Write the failing tests.**
  - `drag_selects_within_block_only`
  - `double_click_selects_word`
  - `ctrl_c_copies_selected_text`
  - `click_outside_clears_and_sends_empty_selectionchange`
  - `select_text_in_10k_line_pre_under_budget`: 10,000 lines, select-all plus copy under 50 ms, and the selection adds no more than 2 MB of PSS on Linux.
  - runtime: `getSelection toString reflects host selection`
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test selection -p karui-renderer -j 4`
- [ ] **Step 3: Implement.** Selection is stored as (block id, start, end) UTF-8 offsets into the block's concatenated text, highlighted at paint time.
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Add `selection` to `ci.yml`, then commit.** `git commit -m "selection: per-block text selection, copy, getSelection (owner decision O1)"`

### Task 16: The `karui-markdown` element

**Files:**
- Create: `crates/karui-host/src/markdown.rs`, `crates/karui-host/tests/markdown.rs`
- Modify: `crates/karui-tree/src/tree.rs` (`Tag::Markdown` for `karui-markdown`), `crates/karui-tree/src/props.rs` (`source`), `crates/karui-host/Cargo.toml` (`pulldown-cmark`, the same version as sai-rs), `crates/karui-host/src/view.rs`, `crates/karui-renderer/js/dom.js` (delete the DOMPurify passthrough at `dom.js:61`)
- Test: `crates/karui-host/tests/markdown.rs`

**Interfaces:**
- Produces: `<karui-markdown source={string} onLinkClick={(e) => e.href}>` renders GitHub-flavoured markdown: tables, task lists, strikethrough and autolinks.
  - Raw HTML is limited to the spec §5.4 allow-list: `img`, `br`, `table`/`thead`/`tbody`/`tr`/`th`/`td`, `details`/`summary`, `center`, `align`, `a`, `b`/`i`/`em`/`strong`/`code`/`pre`, `hr`, `sub`/`sup`.
  - Anything else is dropped as text-safe output: its text is kept, the tag isn't.
- Produces: images inside Markdown load lazily through the existing image loader, are capped at 4096 px on either side and at the block's width, and send no referrer.
- Produces: a link click sends `{"type":"linkclick","target":id,"href":string}` and never navigates on its own.
- Produces: styling uses a fixed Markdown stylesheet in `markdown.rs`. It takes theme variables (Task 7) for text, muted, line and accent colours, matching HML's `.md` block in look; it is not CSS.

- [ ] **Step 1: Write the failing tests.**
  - `renders_gfm_table`
  - `script_tag_dropped_text_kept`
  - `style_attribute_ignored`
  - `img_lazy_and_capped`: 8000 px source → drawn ≤ block width, request deferred until near view
  - `link_click_sends_linkclick_not_navigate`
  - `details_in_readme_toggles`
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-host --test markdown -j 4`
- [ ] **Step 3: Implement.** Port sai-rs's pulldown-cmark rendering and add the allow-list filter over `Event::Html`/`InlineHtml`.
- [ ] **Step 4: Run the tests and confirm they pass.** Confirm with `grep -rn -i dompurify crates/karui-renderer/js` that nothing is left.
- [ ] **Step 5: Add `markdown` to `ci.yml`, then commit.** `git commit -m "elements: karui-markdown (GFM + README HTML allow-list); remove DOMPurify passthrough"`

### Task 17: OS file drag and drop

**Files:**
- Modify: `crates/karui-host/src/interact.rs` (GPUI `on_drop::<ExternalPaths>` and drag-move), `crates/karui-host/src/events.rs`, `packages/react-dom/src/events.ts` (`dataTransfer`), `crates/karui-electron/src/` (`webUtils.getPathForFile`)
- Test: `crates/karui-host/tests/events.rs`, `packages/react-dom/test/events.test.tsx`, `crates/karui-electron/tests/`

**Interfaces:**
- Produces (host): `dragenter`/`dragover`/`dragleave`/`drop` with `{"target":id,"paths":[string],"x":f,"y":f}`. `dragover` goes at most once per frame, to the topmost node under the pointer with a drag mask or a global drag listener.
- Produces (`events.ts`): `e.dataTransfer` is `{ files: FileLike[], types: ["Files"], dropEffect }`, where `FileLike = { name, path, size: 0, type: "" }`. Setting `dropEffect` is accepted. `preventDefault` on `dragover` marks the node a drop target (Chromium's rule); a drop on a node that never prevented `dragover` goes to `window` listeners only.
- Produces: `webUtils.getPathForFile(file)` returns `file.path`.

- [ ] **Step 1: Write the failing tests.**
  - `external_drop_sends_paths_to_target`
  - `dragleave_when_pointer_exits_window`
  - TS: `drop exposes dataTransfer.files with path`, `drop without dragover preventDefault reaches window only`
  - electron: `get_path_for_file_returns_path`
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** `cargo test --release -p karui-host --test events -p karui-electron -j 4`; `npx vitest run --maxWorkers=2 packages/react-dom`
- [ ] **Step 5: Commit.** `git commit -m "events: OS file drag and drop with paths; webUtils.getPathForFile"`

### Task 18: Clipboard and persistent `localStorage`

**Files:**
- Modify: `crates/karui-renderer/src/lib.rs` (ops `karuiClipboardRead/Write`, async; `RendererOutput::Clipboard*`), `crates/karui-host/src/commands.rs`, `crates/karui-renderer/js/dom.js` (`navigator.clipboard`, `localStorage`), `crates/karui-host/src/prestart.rs` (store path)
- Test: `crates/karui-renderer/tests/runtime.rs`, `crates/karui-host/tests/prestart.rs`

**Interfaces:**
- Produces: `navigator.clipboard.writeText(s): Promise<void>` and `readText(): Promise<string>`, served by the UI thread through GPUI's clipboard.
- Produces: **`localStorage`.** `getItem`, `setItem`, `removeItem`, `clear`, `key(i)` and `length` are synchronous against an in-memory map. Writes are flushed to `<userData>/Local Storage/karui.json`, atomically (temp file + rename), 250 ms after the last write and on page close. It's loaded at page start.
- Produces: a corrupt or unreadable store file is renamed to `karui.json.bad` and the page starts empty, with one console warning.

- [ ] **Step 1: Write the failing tests.**
  - `clipboard_write_then_read_roundtrips`
  - `local_storage_survives_page_restart`
  - `corrupt_store_is_set_aside`
  - `writes_are_debounced_and_atomic`: 100 quick writes → 1 file write
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-renderer -p karui-host --test prestart -j 4`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.**
- [ ] **Step 5: Commit.** `git commit -m "dom: navigator.clipboard and persistent localStorage"`

## Phase D — HML on KarUI

### Task 19: The HML `karui` branch, the stage and the adaptation-size check

**Files:**
- In `darkharasho/hml`: create branch `karui` from `634a969`. Create `src/renderer/src/main.karui.tsx` (`createRoot()` without `getElementById`) and `src/renderer/src/components/Markdown.karui.tsx` (renders `<karui-markdown>` and calls the existing link handler on `onLinkClick`). Add the `karui-markdown` JSX intrinsic to `env.d.ts`.
- In karui: create `scripts/adaptation-size.mjs`. Modify `scripts/stage-hml.mjs` (accept `--ref`), `.github/workflows/ci.yml` and `bench-gpu.yml` (`HML_SHA` → the `karui` branch head, with `ref: karui` for checkout), and `crates/karui-renderer/js/dom.js` (remove the `getElementById('root')` stub)
- Test: `packages/vite-plugin/test/plugin.test.ts` (an HML fixture build), HML's own `npm test`

**Interfaces:**
- Consumes: Task 4's `.karui.tsx` platform files and Task 16's `karui-markdown`.
- Produces: `node scripts/adaptation-size.mjs --hml <dir> [--base main] [--head karui]` prints `changed <n> of <total> renderer lines (<pct>%)` and exits 1 at 10% or more. It counts added plus removed lines under `src/renderer` from `git diff --numstat`, against the renderer's ts/tsx line total at the base.

- [ ] **Step 1: Write the failing test.** In `plugin.test.ts`: `HML karui build uses main.karui.tsx and Markdown.karui.tsx`. The bundle contains `karui-markdown`, and contains neither `marked` nor `dompurify`.
- [ ] **Step 2: Run it and confirm it fails.** `HML_DIR=~/Documents/GitHub/hml npx vitest run --maxWorkers=2 packages/vite-plugin`
- [ ] **Step 3: Create the branch and the two platform files, and remove the stub.** Run HML's `npm test && npm run typecheck && npm run lint` on the branch; the Electron build doesn't see `.karui` files.
- [ ] **Step 4: Run the plugin test, then `node scripts/adaptation-size.mjs --hml ~/Documents/GitHub/hml`, and confirm both pass.** Expect well under 1%.
- [ ] **Step 5: Push the HML branch (the owner approved the branch in O3) and commit karui.**
  `git -C ~/Documents/GitHub/hml push -u origin karui`; karui: `git commit -m "hml: build from the karui branch; .karui entry and Markdown; adaptation-size check"`

### Task 20: HML adaptations that also run on Electron

**Files (in hml, on branch `karui`):**
- Modify: `src/renderer/src/modalLayers.ts` (add `registryModalHost()`), `src/renderer/src/components/ui.tsx` (Modal focus without `querySelector`; host from the registry), `src/renderer/src/App.tsx` (`dialog[open]` → `modalLayers.anyOpen()`; `input[data-find]` → `searchBoxes` registry), `src/renderer/src/components/ConfigEditor.tsx:87` (same `anyOpen()`), `src/renderer/src/components/GithubDialog.tsx` (first-radio ref; custom radio's `after:` → a real `span`), `TitleBar.tsx`, `Toast.tsx`, `App.tsx:61` (`data-inert-under-modal` → `useInertUnderModal()`)
- Create: `src/renderer/src/searchBoxes.ts`
- Test: `tests/renderer/modalLayers.test.ts`, `tests/renderer/searchBoxes.test.ts`

**Interfaces:**
- Produces:
  - `registryModalHost(): ModalHost & { register(el: { inert: boolean }): () => void }`. `covers()` returns the registered elements, and `watch(cb)` calls `cb` on each register or unregister.
  - `useInertUnderModal(): React.RefCallback<HTMLElement>`, which registers the element while mounted.
  - `modalLayers.anyOpen(): boolean`.
  - `searchBoxes.register(ref, isActive: () => boolean)` and `searchBoxes.focusActive(): boolean`.
- `domModalHost` stays exported for tests, but nothing uses it any more. Both builds use the registry host, so no `MutationObserver` or `querySelectorAll` is left in the renderer.

- [ ] **Step 1: Write the failing tests.**
  - `registry host makes registered elements inert while a modal is open`
  - `element registered while a modal is open becomes inert` (what the MutationObserver used to do)
  - `anyOpen tracks the stack`
  - `focusActive focuses the visible search box`
- [ ] **Step 2: Run them and confirm they fail.** In hml: `npx vitest run --maxWorkers=2 tests/renderer/modalLayers.test.ts tests/renderer/searchBoxes.test.ts`
- [ ] **Step 3: Implement the adaptations** listed under Files. `grep -rn "querySelector\|MutationObserver\|getElementById" src/renderer/src` must return nothing except `domModalHost`.
- [ ] **Step 4: Run HML's full `npm test && npm run typecheck && npm run lint` and confirm it passes.** Build and launch HML on Electron headless (`npm run build`, then the existing HML smoke if present) to confirm modals, Ctrl+F and the radio dialog behave as before. Then in karui:
  - `node scripts/stage-hml.mjs --hml ~/Documents/GitHub/hml` with strict CSS → no errors.
  - `node scripts/adaptation-size.mjs` → under 10%.
- [ ] **Step 5: Commit and push in hml; bump `HML_SHA` in karui's workflows and commit.**
  hml: `git commit -m "renderer: modal layers and search boxes via registries (runs on Electron and KarUI)"`; karui: `git commit -m "hml: pin the adapted karui branch"`

### Task 21: Whole-app interaction tests in CI

**Files:**
- Modify: `crates/karui-host/tests/hml_interact.rs` (turn the env-driven exploration into named scenarios over the staged HML; skip cleanly without a stage, and fail when `KARUI_REQUIRE_STAGE=1`), `.github/workflows/ci.yml` (a Linux step after staging; the Windows `bench-windows` step)
- Test: `crates/karui-host/tests/hml_interact.rs`

**Interfaces:**
- Consumes: Tasks 1–20, the staged HML (`target/stage/karui`) and the bench profile fixture (`bench/fixtures/hml-profile`).
- Produces scenarios, each on `HeadlessAppContext`, driving `PlatformInput` and asserting on tree text, focus and screenshots:
  - `open_settings_modal_and_escape_closes`
  - `escape_closes_context_menu_then_dialog`
  - `ctrl_f_focuses_game_search_and_filters_grid`
  - `toggle_mod_checkbox_round_trips_ipc`
  - `open_package_readme_renders_markdown_table`
  - `log_viewer_follows_tail_until_scrolled_up`
  - `config_editor_ctrl_s_saves`
  - `drop_zip_on_mod_list_starts_install` (synthetic `ExternalPaths`)
  - `accent_colour_change_restyles_live`
  - `zero_js_errors_across_all_scenarios`

- [ ] **Step 1: Write the scenarios.** Each asserts one visible outcome, for example the "Settings" title is gone after Escape.
- [ ] **Step 2: Run them and confirm which fail.**
  `nice -n 19 taskset -c 0-3 cargo test --release -p karui-host --test hml_interact -j 4 -- --nocapture`
  Any failure is a real gap: fix it in the owning Phase A–C file with a unit test there first, then re-run.
- [ ] **Step 3: Confirm all scenarios pass on Linux.**
- [ ] **Step 4: Add them to CI and dispatch the workflow.** Confirm they pass on `windows-latest` (WARP is fine for behaviour).
- [ ] **Step 5: Commit.** `git commit -m "tests: whole-app HML interaction scenarios in CI"`

### Task 22: Interactive bench rows (scroll and typing)

**Files:**
- Create: `crates/karui-host/src/bench_drive.rs`
- Modify: `crates/karui-host/src/bench.rs`, `crates/karui-bench/src/gate.rs` (remove the `na(...)` rows at `gate.rs:199-202`), `crates/karui-bench/src/prepare.rs` (Electron probe: `firstScreenOnly: false`), `bench/probe.js`
- Test: `crates/karui-bench/tests/gate.rs`, `crates/karui-host/tests/bench.rs`

**Interfaces:**
- Produces: `karui --bench-drive <spec.json>` runs after the first screen.
  - **Scroll:** 60 wheel steps of 120 px on the game grid's scroll container (the node with `data-bench="grid-scroll"`, a no-op attribute added on the HML branch). It records each frame's present interval.
  - **Typing:** types `"valheim"` into the game search input, one key every 120 ms. It records keystroke → first frame showing the new text.
  - It writes `frame_ms[]` and `type_ms[]` into the existing `ProbeReport`.
- Produces: Electron's `probe.js` does the same 60 × 120 px scroll and the same typing on the same nodes, using `data-bench` selectors.
- Produces: the gate fills "scroll frame median", "long frames" (> 16.7 ms) and "typing median/p95" for both engines. The report labels them **reported, not gating** in M2; spec §6's ship gate makes them gating in M5.

- [ ] **Step 1: Write the failing tests.**
  - gate: `interactive_rows_present_when_probe_has_samples`
  - host bench: `bench_drive_records_60_scroll_frames_and_7_keystrokes` (headless)
- [ ] **Step 2: Run them and confirm they fail.** `cargo test --release -p karui-bench -p karui-host --test bench -j 4`
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and confirm they pass.** Then run the whole-app bench on Linux (headless cage, as M1 did) and dispatch `bench-gpu.yml` on Titan. The warm memory and launch gate must still pass on both; record the interactive rows.
- [ ] **Step 5: Commit.** `git commit -m "bench: scriptable scroll and typing rows for KarUI and Electron"`

### Task 23: M2 close-out

**Files:**
- Create: `docs/results/m2.md`
- Modify: `docs/superpowers/specs/2026-12-20-karui-design.md` (§5.6: drop `getSelection` from "not provided" (O1), list the D4 conveniences, note D2 and D3), `docs/results/m1-decision.md` (link to the M2 results)

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Run the hand checklist with the owner** on Linux (the real desktop session, by the owner) and on Windows (Titan, through RDP or a monitor, the owner's choice). Record each feature as pass, fail or note in `m2.md`:
  - **Shell and navigation:** game grid and search, title bar with its window buttons and drag, profiles (create, rename, delete).
  - **Launching and mods:** launch bar, mod list toggles and menus, drag-drop install.
  - **Browsing:** Thunderstore, Nexus and GitHub browse and detail, including READMEs.
  - **Tools:** config editor (structured and raw, Ctrl+S), log viewer (follow, select and copy).
  - **Dialogs:** share and import, settings (including the accent colour), context menus (cut, copy, paste, copy selection).
  - **Feedback:** toasts.
- [ ] **Step 2: Fix any failure as a new task on this plan** (test first in the owning file), then re-check that row.
- [ ] **Step 3: Write `m2.md`.**
  - Results: the checklist, the bench (warm gate re-check plus interactive rows on Linux and Titan), the adaptation size, and the strict-CSS approximations actually used.
  - Carried to M3: preload isolation, the page-generation race if still open, the Windows stale single-instance lock, the rename list in `docs/notes/rename-later.md`, and the other M1 robustness items.
- [ ] **Step 4: Run every CI step locally on Linux and dispatch `CI` and `bench-gpu.yml`; confirm both are green** and `report.md` shows GO.
- [ ] **Step 5: Commit.** `git commit -m "docs: M2 results; spec §5.6 updated for O1/D2-D4"`

## Owner additions (2026-12-25, after reading the M2 results)

The owner asked for blur to be drawn properly (not a D1 no-op) and for relative README images to show. Both are added to M2 before the hand checks.

### Task 24: Real blur — `backdrop-filter: blur()` and `filter: blur()`

**Files:**
- Modify: the GPUI scene/renderers — vendor/gpui (scene primitive + element API) and the Linux renderer vendor/gpui_renderer_wgpu (wgsl), plus the Windows Direct3D 11 renderer (find where GPUI's Windows platform lives; vendor it into `vendor/` if it is a git/registry dependency, following docs/notes/vendor-gpui*.md)
- Modify: `crates/karui-tree/src/decl.rs` (`backdropBlur`, `blur` lengths), `packages/vite-plugin/src/compileClasses.ts` + `approximations.ts` (remove `backdrop-blur-*` and `blur`/`blur-*` from APPROXIMATED; compile them), `crates/karui-host/src/style_map.rs` / view wiring
- Test: renderer unit tests where the backend allows, `crates/karui-host/tests/view.rs` (decl → element), a screenshot/pixel test on Linux (headless) proving blur spreads a hard edge

**Interfaces:**
- Produces: `backdrop-blur-*` / `backdrop-filter: blur(Npx)` — the content already drawn behind the node's rounded box is blurred (Gaussian, radius = N px, CSS semantics: σ = N) before the node's own background paints. HML: modal backdrop `backdrop-blur-[2px]`, grid badges `backdrop-blur-sm`.
- Produces: `blur-*` / `filter: blur(Npx)` — the node and its subtree are rendered to an offscreen layer and blurred (σ = N). HML: ProfileSidebar's blurred game cover `blur-2xl` (with `scale-125` still approximated per D1 and `opacity-45`).
- Both work on Linux (wgpu) and Windows (D3D11). An idle window still requests no frames (blur is part of a frame, not an animation).

- [ ] **Step 1: Write failing tests** — compile mapping (TS), decl→element (view), a Linux headless pixel test: a black/white hard edge under a `backdrop-blur-[8px]` box has intermediate grey values across ~16 px; same for `blur-[8px]` on a subtree.
- [ ] **Step 2: Confirm they fail.**
- [ ] **Step 3: Implement** both blur kinds in both renderers (separable two-pass Gaussian over a copied/offscreen region; clip to the node's rounded bounds).
- [ ] **Step 4: Confirm they pass; build and run the Windows renderer path on CI (windows-latest WARP) and, if feasible, Titan.** Re-run the HML strict build (blur no longer approximated) and the whole-app memory/launch bench on Linux to confirm no regression.
- [ ] **Step 5: Commit.** `git commit -m "renderer: real backdrop-filter and filter blur on wgpu and D3D11"`

### Task 25: Relative README images

**Files:**
- Modify: `crates/karui-host/src/markdown.rs` (a `base` prop), `crates/karui-tree/src/props.rs`
- In hml (`karui` branch worktree ~/Documents/GitHub/hml-karui): `src/renderer/src/components/Markdown.karui.tsx` and `Markdown.tsx` (both renderers get the same behaviour), the call sites that render READMEs (Thunderstore PackageDetail, GitHub GithubCatalogDetail, Nexus NexusDetail) pass the README's base URL
- Test: `crates/karui-host/tests/markdown.rs`, HML vitest

**Interfaces:**
- Produces: `<karui-markdown base="https://…/">` — a relative image `src` (and a relative link href, for `onLinkClick`) is resolved against `base` with standard URL resolution; the result must still be http(s) (otherwise dropped, as today). Without `base`, behaviour is unchanged.
- Produces (HML): a shared helper giving each README its base — GitHub: `https://raw.githubusercontent.com/<owner>/<repo>/<default-branch-or-ref>/<readme dir>/` for images (and the github.com blob URL for links); Thunderstore/Nexus: whatever base their README source implies, or none if their READMEs only use absolute URLs (say which). Electron's Markdown.tsx resolves the same way (DOMPurify hook or marked option), so both engines show the same images.

- [ ] **Step 1: Write failing tests** — host: `![x](docs/a.png)` with base `https://raw.githubusercontent.com/o/r/main/` requests `…/main/docs/a.png`; `../a.png` resolves; a base of `file:`/`app:` is ignored; no base → alt text as today. HML: the helper returns the right base for a GitHub catalog entry.
- [ ] **Step 2–4: Implement, run, pass** (karui markdown suite, HML npm test/typecheck/lint, adaptation-size).
- [ ] **Step 5: Commit both repos, push the HML branch, bump HML_SHA.**
