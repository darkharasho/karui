//! Pinning the Vulkan driver GPUI chose, so the loader loads that one driver and not every ICD
//! (Mesa radeon and lavapipe, libLLVM, ...), which costs 5 MB or more resident.
//!
//! The vendored `gpui_renderer_wgpu` writes the adapter it picked to `GPUI_ADAPTER_HINT_FILE`.
//! The next launch reads that hint and sets `VK_LOADER_DRIVERS_SELECT` before any thread starts.
//! A stale pin (the GPU is gone) makes `exit_no_gpu` re-exec once without it.

use std::path::{Path, PathBuf};

pub use karui_js::{CHILD_ENV_SCRUB, child_env_scrub};

/// Environment names that mean the user (or a retry) already decided: no pin.
const NO_PIN_IF_SET: &[&str] = &[
    // The user's own Vulkan loader settings.
    "VK_LOADER_DRIVERS_SELECT",
    "VK_LOADER_DRIVERS_DISABLE",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    // The user's GPU choice; a pin from an older hint would silently override it.
    "GPUI_DEVICE_ID",
    "DRI_PRIME",
    "__NV_PRIME_RENDER_OFFLOAD",
    "MESA_VK_DEVICE_SELECT",
    // The retry after a stale pin.
    "KARUI_GPU_UNPINNED",
];

/// The Vulkan loader driver glob for the driver GPUI used, matching the ICD manifest names in
/// `/usr/share/vulkan/icd.d/` (`nvidia_icd.x86_64.json`, ...). It goes by the driver's reported
/// name, not the vendor: the vendor alone can't tell NVIDIA's driver from NVK (Mesa nouveau),
/// or RADV from AMDVLK, and a pin to the wrong one would fail or switch drivers. Only the three
/// drivers whose ICD name is known are pinned: NVIDIA proprietary, RADV and Mesa's Intel driver.
/// Software (`Cpu`) and anything else is not pinned.
pub fn driver_glob(vendor: u32, device_type: &str, driver: &str) -> Option<&'static str> {
    if device_type == "Cpu" {
        return None;
    }
    match (vendor, driver.trim()) {
        (0x10de, "NVIDIA") => Some("*nvidia*"),
        (0x1002, "radv") => Some("*radeon*"),
        (0x8086, d) if d.starts_with("Intel open-source Mesa driver") => Some("*intel*"),
        _ => None,
    }
}

/// Parses `<vendor hex> <device hex> <device type> <driver...>`; returns the vendor, the type and
/// the driver name (the rest of the line).
fn parse_hint(hint: &str) -> Option<(u32, &str, &str)> {
    let hint = hint.trim();
    let (vendor, rest) = hint.split_once(char::is_whitespace)?;
    let vendor = u32::from_str_radix(vendor.strip_prefix("0x")?, 16).ok()?;
    let (device, rest) = rest.trim_start().split_once(char::is_whitespace)?;
    u32::from_str_radix(device.strip_prefix("0x")?, 16).ok()?;
    let (device_type, driver) = rest.trim_start().split_once(char::is_whitespace)?;
    Some((vendor, device_type, driver.trim_start()))
}

/// The variable to set for a pinned launch, or `None` to leave the loader alone.
pub fn pin_env(
    hint: Option<&str>,
    get: &dyn Fn(&str) -> Option<String>,
) -> Option<(&'static str, String)> {
    if NO_PIN_IF_SET.iter().any(|name| get(name).is_some()) {
        return None;
    }
    let (vendor, device_type, driver) = parse_hint(hint?)?;
    let glob = driver_glob(vendor, device_type, driver)?;
    Some(("VK_LOADER_DRIVERS_SELECT", glob.to_owned()))
}

/// Whether this launch may read and record the adapter hint. A launch where the user chose the GPU
/// (`__NV_PRIME_RENDER_OFFLOAD`, `GPUI_DEVICE_ID`, their own Vulkan loader settings, ...) must
/// neither read nor write it: one `prime-run` launch must not pin later plain launches to the
/// dGPU. The retry after a stale pin (`KARUI_GPU_UNPINNED`) is not a user choice and still
/// records, so the hint heals.
pub fn uses_hint(get: &dyn Fn(&str) -> Option<String>) -> bool {
    !NO_PIN_IF_SET.iter().any(|name| *name != "KARUI_GPU_UNPINNED" && get(name).is_some())
}

/// A hint a pinned launch already failed with (recorded by the retry): don't pin from it again,
/// or every launch would fail once and retry. A different hint, written by a later launch, pins.
pub fn is_known_bad(hint: &str, failed: Option<&str>) -> bool {
    failed.is_some_and(|f| f.trim() == hint.trim())
}

/// Where the hint a pin failed with is kept.
pub fn failed_path(hint: &Path) -> PathBuf {
    hint.with_file_name("gpu-adapter.failed")
}

/// Removes the failed marker once the hint names another adapter, so a swapped-back GPU pins
/// again. No hint says nothing changed (the retry after a stale pin starts without one, and
/// removing the marker there would make the next launch pin and fail again), so it stays.
pub fn clear_stale_failed(hint_path: &Path, hint: Option<&str>) {
    let Some(hint) = hint else { return };
    let path = failed_path(hint_path);
    let Ok(failed) = std::fs::read_to_string(&path) else { return };
    if !is_known_bad(hint, Some(&failed)) {
        let _ = std::fs::remove_file(path);
    }
}

/// Removes the failed marker once a pinned launch has drawn: the pin works.
pub fn pinned_launch_drew(hint_path: &Path) {
    let _ = std::fs::remove_file(failed_path(hint_path));
}

/// Where the chosen adapter is remembered.
pub fn hint_path(xdg_cache: &Path) -> PathBuf {
    xdg_cache.join("karui").join("gpu-adapter")
}

/// `$XDG_CACHE_HOME`, or `~/.cache` when unset, empty or relative (the spec says to ignore it).
#[cfg(target_os = "linux")]
fn cache_root() -> Option<PathBuf> {
    match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) if Path::new(&dir).is_absolute() => Some(PathBuf::from(dir)),
        _ => std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")),
    }
}

/// Path of the hint file for this user, if a cache root is known.
#[cfg(target_os = "linux")]
pub fn current_hint_path() -> Option<PathBuf> {
    cache_root().map(|root| hint_path(&root))
}

/// Linux GUI modes: ask the renderer to record its adapter and pin the one recorded last time.
///
/// # Safety
/// Calls `std::env::set_var`: no other thread may exist yet, so call it first thing in `main`.
#[cfg(target_os = "linux")]
pub unsafe fn apply_at_startup() {
    let Some(path) = current_hint_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let hint = std::fs::read_to_string(&path).ok();
    clear_stale_failed(&path, hint.as_deref());
    let failed = std::fs::read_to_string(failed_path(&path)).ok();
    let hint = hint.filter(|h| !is_known_bad(h, failed.as_deref()));
    let get = |k: &str| std::env::var(k).ok();
    let pin = pin_env(hint.as_deref(), &get);
    // SAFETY: the caller guarantees no other thread exists.
    unsafe {
        if uses_hint(&get) {
            std::env::set_var("GPUI_ADAPTER_HINT_FILE", &path);
        }
        // The renderer's persisted pipeline cache lives next to the hint (`<cache>/karui/wgpu`).
        if std::env::var_os("GPUI_PIPELINE_CACHE_DIR").is_none() {
            if let Some(dir) = path.parent() {
                std::env::set_var("GPUI_PIPELINE_CACHE_DIR", dir.join("wgpu"));
            }
        }
        if let Some((name, value)) = pin {
            std::env::set_var(name, value);
            std::env::set_var("KARUI_GPU_PINNED", "1");
        }
    }
}
