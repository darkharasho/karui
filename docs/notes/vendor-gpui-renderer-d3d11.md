# Vendored gpui_renderer_d3d11

`vendor/gpui_renderer_d3d11` is a copy of gpui_renderer_d3d11 0.3.0 from crates.io (without `.cargo-ok` and `.cargo_vcs_info.json`), patched in the root `Cargo.toml` (`[patch.crates-io]`). It is GPUI's Windows renderer: `gpui_platform_windows` uses it (feature `d3d11`, on by default). Nothing changes on Linux; the crate is `#![cfg(target_os = "windows")]`. It is not a workspace member, so its behaviour is tested from `crates/karui-host/tests/blur.rs` (Windows CI step).

Why: KarUI draws `backdrop-filter: blur()` and `filter: blur()` (Task 24). The vendored gpui's scene has two new batch kinds (`PrimitiveBatch::BackdropBlurs`, `PrimitiveBatch::BlurLayers`), which the registry crate doesn't match, so it would not even compile against the vendored gpui.

The diff, marked `KarUI`:

1. `src/directx_renderer.rs`: the scene's batches are drawn in segments split at blurs, each segment with its own opaque-quad pass and a cleared depth buffer (everything after a blur is above everything before it). A backdrop blur copies the region under it out of the render target (`CopySubresourceRegion`), blurs it (optional box downsample, horizontal pass into a small texture) and draws the vertical pass back, mixed over the original inside the node's rounded box. A blur layer's scene is drawn into a target-sized transparent texture, blurred the same way and blended over the target (premultiplied). Textures are pooled and dropped after a frame without blur. `D3D11HeadlessRenderer` (new, `test-support`) renders scenes into an offscreen texture for pixel tests.
2. `src/shaders.hlsl`: the blur entry points (`blur_down`, `blur_line`, `blur_backdrop`, `blur_layer`), the same passes as `vendor/gpui_renderer_wgpu/src/shaders_blur.wgsl`. `build.rs` compiles them with the other modules.

Checking HLSL without Windows: `glslc -x hlsl -fshader-stage=frag -fentry-point=<module>_fragment src/shaders.hlsl -o /dev/null` (shaderc, Homebrew) parses and type-checks them; fxc on Windows CI is the real compiler. `cargo check -p gpui_renderer_d3d11 --target x86_64-pc-windows-msvc` (with the target installed) checks the Rust side on Linux.

Remove this copy when upstream GPUI draws blur (or exposes a way to), together with the gpui scene changes.
