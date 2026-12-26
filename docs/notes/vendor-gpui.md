# Vendored gpui

`vendor/gpui` is a copy of gpui 0.3.0 from crates.io, patched in the root `Cargo.toml` (`[patch.crates-io]`).

Why: `mozjs_sys 153.6.0-2` pins `icu_capi =2.1.2` (ICU4X 2.1), while gpui 0.3.0 requires `icu_segmenter ^2.3.0` (ICU4X 2.3). Cargo can't resolve both `icu_collections ~2.1` and `~2.3`, so GPUI and SpiderMonkey couldn't link into one binary.

The one change: in `vendor/gpui/Cargo.toml`, `[dependencies.icu_segmenter]` `version = "2.3.0"` became `"2.1.2"`. gpui's only ICU use is `LineSegmenter::new_for_non_complex_scripts(..).segment_str(..)` (`src/text_system/line_wrapper.rs`), which has the same API in icu_segmenter 2.1.2.

Remove when mozjs_sys depends on icu_capi >= 2.3.

## Blur (Task 24)

A second change, marked `KarUI`: `src/scene.rs` has two primitives, `BackdropBlur` (`backdrop-filter: blur()`) and `BlurLayer` (`filter: blur()`), with batches `PrimitiveBatch::BackdropBlurs` / `BlurLayers`. A blur sorts first in its draw order and only shares one with another blur; a backdrop blur is ordered by the pixels it reads (its bounds plus 3 sigma). `Scene::push_blur_layer` / `pop_blur_layer` route what is painted in between into the layer's own scene (`Scene::layer_scenes`); replay re-creates the layer from the recorded start/end operations. Layers (`push_layer`) are split around blurs as around native views. A sprite animated inside a blur layer is drawn still. `Window::paint_backdrop_blur` and `Window::with_blur_layer` paint them; `Style::backdrop_blur` / `Style::blur` are painted by `Style::paint` (before the shadows) and div's `Interactivity::paint` (around the element). Renderers: `vendor/gpui_renderer_wgpu` (Linux) and `vendor/gpui_renderer_d3d11` (Windows).

## Frame timing (M3 Task 1)

A third change, marked `KarUI`, in `src/window.rs`: `Window::last_frame_timing() -> FrameTiming` gives the last drawn frame's time in `request_layout` (the root's, which includes rendering the views), `prepaint` (taffy layout and prepaint) and `paint`, and its `present` (the platform draw call: encode, submit and the swap chain's acquire or present wait). Plain `std::time::Instant` stamps around the existing phase boundaries in `draw_roots()` and `present()`, always compiled (not behind the `profiler` feature). The phases are written at the end of the draw, so the next frame's render still reads the frame before's; `present` is reset to zero by each draw and set by that frame's first present only (a scene animation presents the same frame again). GPUI's test platform draws without presenting, so `present` stays zero there. `src/gpui.rs` re-exports `window::FrameTiming` by name, so it wins over the profiler's `FrameTiming` (still `gpui::profiler::FrameTiming`) when the `profiler` feature is on. The host's per-frame profile (`crates/karui-host/src/frame_profile.rs`) reads it.

## Measuring a subtree (M3 Task 9)

A fourth change, marked `KarUI`, in `src/taffy.rs` and `src/window.rs`: `Window::measure_subtree(layout_id, available_space) -> Size<Pixels>`. It lays a subtree out on its own and returns the size, which is the intrinsic size the parent's stretch would otherwise hide. The host's piece `Probe` uses it to get a cached piece's own height (`docs/notes/pieces.md`).
- **Inputs:** call it during prepaint. `TaffyLayoutEngine::measure_subtree` first caches the frame bounds of every node in the subtree (`layout_bounds`). Anything that prepaints later, such as a deferred draw, then reads the frame's layout rather than this pass's.
- **The pass:** it runs the same Taffy computation as `compute_layout` (factored out as `run_taffy`) with `probe = true`. Measure functions are then told it isn't the final layout, so a text keeps the lines it will paint. It doesn't touch `computed_layouts` or the absolute-bounds caches.
- **The root's width (M3 Task 11):** given a definite width, the root takes it, unsnapped (since Task 11's second review), as its own `size.width` for the pass, and its style is put back afterwards. Taffy stretches only a block root to a definite available width; a flex or grid root (HML's `flex flex-col` cards) would shrink to fit its content and a percentage width would resolve against the given width, so a child sized from the root's width, such as an `aspect-[3/4]` cover, measured smaller than it draws.
- **Afterwards:** the subtree's Taffy layouts now hold the probe's results. The node is marked dirty (clearing it and its ancestors' Taffy caches), so the next frame lays them out in place again.

## Auto-fill grid columns (M3 Task 10)

A fifth change, marked `KarUI`, in `src/style.rs` and `src/taffy.rs`: `Style::grid_cols_auto_fill: Option<Pixels>`. When set, the grid's columns are `repeat(auto-fill, minmax(<min>, 1fr))` (Taffy's `RepetitionCount::AutoFill`), replacing `grid_cols`. Taffy works out the column count from the grid's width in the same layout, so a resize reflows an auto-fill grid in its own frame. The host used to pick the count from the grid's width in the frame before and correct it one frame late.

## Focus and input modality keep cached views (M3 Task 11)

A sixth change, marked `KarUI`, in `src/window.rs`: `Window::focus`, `Window::blur` and the input-modality switch in `dispatch_event` call the new `Window::redraw_keeping_cached_views`, not `refresh`. It schedules a draw (`invalidator.set_dirty(true)`) without setting `refreshing`, so cached views that aren't dirty are reused (`view.rs`'s reuse check needs `!window.refreshing`). Stock GPUI drew every cached view again on each of these, and KarUI's 369 grid-card pieces were all rebuilt when a field took focus and again on the first key typed after mouse input.
- **What has to follow:** these events change only GPUI's state styles. Those are `focus`, `focus_visible` and `in_focus` refinements, and hover styles, which GPUI drops under keyboard input (`Hitbox::is_hovered`). A cached view replays them as drawn. The host draws the affected pieces again itself (`WindowView::render`, `restyled`): the pieces of the old and new focused nodes on a focus change, and on a modality switch the piece of the focused node and those on the pointer's chain of nodes (with the pieces around them, and the pieces whose `group-hover:` follows one of them). Its node states cover `group-focus-*` and `has-[:focus-visible]`.
- **Other GPUI users** would need the same care; the only cached views in KarUI are its pieces.

## Exact lengths and unsnapped sizes (M3 Task 11, second review)

A seventh change, marked `KarUI`, in `src/style.rs`, `src/taffy.rs` and `src/window.rs`.
- **`Style::exact_width`, `exact_height`, `exact_min_height: Option<Pixels>`.** When set, they replace `size.width`, `size.height` and `min_size.height` in the Taffy style, and they aren't snapped to device pixels as GPUI's absolute lengths are (`AbsoluteLength::to_taffy` rounds). They are part of `LayoutStyle`, so changing one re-converts the style.
- **`Window::unsnapped_layout_size(layout_id)`.** Returns a node's border-box size as this frame laid it out, before `layout_bounds` snapped its edges. Read it in prepaint, before `measure_subtree` (which lays the subtree out again).
- **Why:** a cached piece's box used to take its measured size snapped to device pixels. The measured piece had laid out at a fractional height (a 3:4 cover in a 162.67 px column), so the cached box moved every row after it by a fraction of a pixel. That was enough to put the cards below on another pixel, and GPUI re-renders a cached view whose bounds moved. The host's `Probe` now records the unsnapped size of each measured piece root, and the cached box takes it (`docs/notes/pieces.md`). `measure_subtree` likewise takes the definite width unsnapped.


## Cached views replayed at a moved origin (M3 Task 12)

An eighth change, marked `KarUI`, in `src/view.rs`, `src/window.rs` and `src/scene.rs`. Stock GPUI reuses a cached view only at the same absolute bounds and content mask. A cached piece inside a scroller, or below something that grew, moved on every such frame, and all of HML's 369 grid cards rendered again on each wheel step and on the first search key. Now a cached view that moved is replayed, moved, when a fresh render at the new origin would draw the same thing moved (`ViewElementState::replay_offset`).

- **The rule.** All of these must hold:
  - the size, text style, opacity and scale factor are the same, and the view isn't dirty or refreshing;
  - the move is a whole number of device pixels, and the old and new content masks lie on whole device pixels. Layout bounds and element offsets are snapped, so in practice every move qualifies; a fresh paint then snaps every edge and glyph to the same place moved;
  - what of the view the content mask shows is the same relative to its origin. That is `(content_mask ∩ extent) − origin`, compared for its primitives (in device pixels) and its hitboxes (in logical pixels);
  - nothing in it holds a position the move can't update. An input handler in the paint range (`ElementInputHandler` holds absolute bounds) makes it a miss, as do a deferred draw in the prepaint range, and a path, surface, native view, blur layer (`filter: blur()`), animated sprite or transformed sprite (`Primitive::movable`). A backdrop blur moves: it reads what is drawn around it when it is drawn, so moved it reads what a fresh paint there would (HML's cards have one, a 24 px badge).
- **The extent.** It is the union of the primitives' bounds *before* their content masks, including the primitives that were clipped away and never recorded (`Scene::extent`, collected around each fresh paint of a cached view: `Window::begin_paint_extent` / `end_paint_extent`). Text skips the glyphs outside the content mask before they become primitives (`text_system/line.rs`); each skipped glyph's box counts too (`Window::note_unpainted`). Without it, a card whose lower lines were below the viewport's edge, with nothing else of it cut, would compare as fully in view and be replayed without them. The union of the primitives' clipped bounds, which the plan named, can't tell a view coming into view: its clipped-away primitives were never recorded, so "nothing showed" before and "nothing of what was recorded shows" after would compare equal, and it would be replayed empty. With the unclipped extent, equal visible parts mean every primitive is clipped the same after the move. Nothing replayed shows outside the new mask, though each replayed primitive keeps its old mask, moved. A view cut by the clip's edge, or coming into or leaving view, renders again; one fully in view on both frames, or out of view on both, is replayed.
- **What a replay moves.** `Window::reuse_prepaint(range, offset)` moves the hitboxes' bounds and content masks. `Window::reuse_paint(range, offset)` moves the scene's primitives (`Scene::replay` with an offset: bounds, content masks and a shadow's shape bounds) and the test-only debug bounds. The view's stored key, extent and hitbox union move with it, so a replay of a replay works.
- **Limits.**
  - Listener closures keep the `Hitbox` they captured, so `DragMoveEvent.bounds` and a keyboard `ClickEvent`'s bounds from a moved view are where it was last rendered. Hover, clicks and cursor styles go by hitbox id and are current. No host listener inside a piece reads either bounds; the only drag-move listener is the root's (`crates/karui-host/src/drag.rs`).
  - Element state that recorded absolute positions in prepaint keeps them: a `TextLayout`'s bounds, and a `ScrollHandle`'s child bounds (relative uses still work). The host builds pieces holding a selection block or Markdown inline, so those never replay.
  - Hover styles follow GPUI's mouse-move listeners, as in stock GPUI. A card that scrolls under a still pointer shows its hover style once the pointer moves.
  - The host's `on_children_prepainted` recorders inside a replayed piece don't run. The host puts the piece's nodes at its new origin itself (`piece::Fixup`), and checks its lazy images' range there.
- **Tests:** `view::tests` (`cached_view_reused_after_origin_moves`, `cached_view_rerendered_when_clipping_changes`). Run them with `cargo test --release --manifest-path vendor/gpui/Cargo.toml --features test-support --lib view`.
  - The crate is in the root workspace's `exclude` list. As a member, its optional dependencies would join the lockfile, and Cargo would downgrade `windows-capture` for every build.
  - Its `svg_renderer` tests embed fonts from the Zed repository, which the vendored copy doesn't have, so they sit behind a `gpui_zed_fonts` cfg that is never set (`build.rs` declares it).
  - CI runs the `view` filter on Linux. `Window::painted_monochrome_sprites` (test support) joins `painted_quads` for primitive checks.
