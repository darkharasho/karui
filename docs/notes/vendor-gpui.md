# Vendored gpui

`vendor/gpui` is a copy of gpui 0.3.0 from crates.io, patched in the root `Cargo.toml` (`[patch.crates-io]`).

Why: `mozjs_sys 153.6.0-2` pins `icu_capi =2.1.2` (ICU4X 2.1), while gpui 0.3.0 requires `icu_segmenter ^2.3.0` (ICU4X 2.3). Cargo can't resolve both `icu_collections ~2.1` and `~2.3`, so GPUI and SpiderMonkey couldn't link into one binary.

The one change: in `vendor/gpui/Cargo.toml`, `[dependencies.icu_segmenter]` `version = "2.3.0"` became `"2.1.2"`. gpui's only ICU use is `LineSegmenter::new_for_non_complex_scripts(..).segment_str(..)` (`src/text_system/line_wrapper.rs`), which has the same API in icu_segmenter 2.1.2.

Remove when mozjs_sys depends on icu_capi >= 2.3.

## Blur (Task 24)

A second change, marked `KarUI`: `src/scene.rs` has two primitives, `BackdropBlur` (`backdrop-filter: blur()`) and `BlurLayer` (`filter: blur()`), with batches `PrimitiveBatch::BackdropBlurs` / `BlurLayers`. A blur sorts first in its draw order and only shares one with another blur; a backdrop blur is ordered by the pixels it reads (its bounds plus 3 sigma). `Scene::push_blur_layer` / `pop_blur_layer` route what is painted in between into the layer's own scene (`Scene::layer_scenes`); replay re-creates the layer from the recorded start/end operations. Layers (`push_layer`) are split around blurs as around native views. A sprite animated inside a blur layer is drawn still. `Window::paint_backdrop_blur` and `Window::with_blur_layer` paint them; `Style::backdrop_blur` / `Style::blur` are painted by `Style::paint` (before the shadows) and div's `Interactivity::paint` (around the element). Renderers: `vendor/gpui_renderer_wgpu` (Linux) and `vendor/gpui_renderer_d3d11` (Windows).
