# Vendored gpui

`vendor/gpui` is a copy of gpui 0.3.0 from crates.io, patched in the root `Cargo.toml` (`[patch.crates-io]`).

Why: `mozjs_sys 153.6.0-2` pins `icu_capi =2.1.2` (ICU4X 2.1), while gpui 0.3.0 requires `icu_segmenter ^2.3.0` (ICU4X 2.3). Cargo can't resolve both `icu_collections ~2.1` and `~2.3`, so GPUI and SpiderMonkey couldn't link into one binary.

The one change: in `vendor/gpui/Cargo.toml`, `[dependencies.icu_segmenter]` `version = "2.3.0"` became `"2.1.2"`. gpui's only ICU use is `LineSegmenter::new_for_non_complex_scripts(..).segment_str(..)` (`src/text_system/line_wrapper.rs`), which has the same API in icu_segmenter 2.1.2.

Remove when mozjs_sys depends on icu_capi >= 2.3.
