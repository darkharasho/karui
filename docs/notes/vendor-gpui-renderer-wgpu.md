# Vendored gpui_renderer_wgpu

`vendor/gpui_renderer_wgpu` is a copy of gpui_renderer_wgpu 0.3.0 from crates.io (without `.cargo-ok` and `.cargo_vcs_info.json`), patched in the root `Cargo.toml` (`[patch.crates-io]`). Linux only: `gpui_platform` uses this crate only on `target_os = "linux"` (Windows uses Direct3D 11), so nothing changes on Windows. The crate is not a workspace member, so its behaviour is tested from `crates/karui-host/tests/gpu_pin.rs` and by hand runs.

Why: the crate asks wgpu for `Backends::VULKAN | Backends::GL` and enumerates every Vulkan driver, so the process loads EGL and GL (Mesa and NVIDIA), Mesa's radeon and lavapipe Vulkan drivers and libLLVM, none of which KarUI uses. Measured here (headless cage, warm PSS): about 12 MB for Vulkan only, and about 12 MB more for loading only the chosen Vulkan driver (see `docs/notes/m1-optimisation-log.md`, row 20).

The diff, two hunks, all in `src/wgpu_context.rs` and marked `KarUI`:

1. `WgpuContext::instance()` (lines 492-496): `backends: wgpu::Backends::VULKAN | wgpu::Backends::GL` became `wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN)`. wgpu's standard `WGPU_BACKEND` stays the escape hatch (`WGPU_BACKEND=vulkan,gl` gives the old behaviour).
2. `select_adapter_and_device()` (about line 587), after the adapter passed the surface configuration test: `write_adapter_hint(&info)`, a new function at the end of the file. When `GPUI_ADAPTER_HINT_FILE` is set it writes `<vendor hex> <device hex> <device_type:?> <driver>` (one line, from `AdapterInfo`) to a temp file next to it and renames it over the hint. Errors are ignored. Unset, it does nothing.

How the host uses hunk 2 (`crates/karui-host/src/gpu_pin.rs`, wired in `main.rs`): at startup (Linux, GUI modes, before any thread) it sets `GPUI_ADAPTER_HINT_FILE=<xdg cache>/karui/gpu-adapter`, and when a hint from the previous launch maps to a driver it sets `VK_LOADER_DRIVERS_SELECT` (`*nvidia*`, `*radeon*`, `*intel*`) and `KARUI_GPU_PINNED=1`. The Vulkan loader then loads that one ICD. No pin when the user set their own Vulkan loader variables (`VK_LOADER_DRIVERS_SELECT`, `VK_LOADER_DRIVERS_DISABLE`, `VK_DRIVER_FILES`, `VK_ICD_FILENAMES`) or their GPU choice (`GPUI_DEVICE_ID`, `DRI_PRIME`, `__NV_PRIME_RENDER_OFFLOAD`), or for software/unknown vendors. The first launch (and every cold launch) has no hint, so it only gets hunk 1.

A stale pin (the remembered GPU is gone): `exit_no_gpu` sees `KARUI_GPU_PINNED=1`, deletes the hint and replaces the process with `exec` of itself (same args, `KARUI_GPU_UNPINNED=1`, no pin variables), once. It is `exec` and not a spawned child because HML takes its single-instance lock before opening its window, and a waiting parent would still hold it. With no GPU at all the retry also fails and the process still prints the GPU message and exits 3. `VK_ICD_FILENAMES` / `VK_DRIVER_FILES` set by the user (as `tests/no_gpu.rs` does to hide every driver) turn the pin off, so that path is unchanged.

Children (HML launches games and tools) never inherit the pin: `karui-js` `ops/child.rs` removes `CHILD_ENV_SCRUB` from every child's environment (`VK_LOADER_DRIVERS_SELECT` only when `KARUI_GPU_PINNED=1`, otherwise it is the user's own).

Remove this copy when upstream gpui_renderer_wgpu exposes the backend choice and the chosen adapter (or the Vulkan-only default), and a way to restrict the Vulkan loader to one adapter. Then drop hunk 2 and the `[patch.crates-io]` line, and keep `gpu_pin.rs` only if the pin still helps.
