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
    // The retry after a stale pin.
    "KARUI_GPU_UNPINNED",
];

/// The Vulkan loader driver glob for an adapter, matching the ICD manifest names in
/// `/usr/share/vulkan/icd.d/` (`nvidia_icd.x86_64.json`, ...). Software (`Cpu`) and unknown
/// vendors are not pinned.
pub fn driver_glob(vendor: u32, device_type: &str) -> Option<&'static str> {
    if device_type == "Cpu" {
        return None;
    }
    match vendor {
        0x10de => Some("*nvidia*"),
        0x1002 => Some("*radeon*"),
        0x8086 => Some("*intel*"),
        _ => None,
    }
}

/// Parses `<vendor hex> <device hex> <device type> <driver>`; returns the vendor and the type.
fn parse_hint(hint: &str) -> Option<(u32, &str)> {
    let mut fields = hint.split_whitespace();
    let vendor = fields.next()?.strip_prefix("0x")?;
    let vendor = u32::from_str_radix(vendor, 16).ok()?;
    fields.next()?.strip_prefix("0x")?;
    Some((vendor, fields.next()?))
}

/// The variable to set for a pinned launch, or `None` to leave the loader alone.
pub fn pin_env(
    hint: Option<&str>,
    get: &dyn Fn(&str) -> Option<String>,
) -> Option<(&'static str, String)> {
    if NO_PIN_IF_SET.iter().any(|name| get(name).is_some()) {
        return None;
    }
    let (vendor, device_type) = parse_hint(hint?)?;
    let glob = driver_glob(vendor, device_type)?;
    Some(("VK_LOADER_DRIVERS_SELECT", glob.to_owned()))
}

/// Where the chosen adapter is remembered.
pub fn hint_path(xdg_cache: &Path) -> PathBuf {
    xdg_cache.join("karui").join("gpu-adapter")
}

/// `$XDG_CACHE_HOME`, or `~/.cache` when unset or empty.
#[cfg(target_os = "linux")]
fn cache_root() -> Option<PathBuf> {
    match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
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
    let pin = pin_env(hint.as_deref(), &|k| std::env::var(k).ok());
    // SAFETY: the caller guarantees no other thread exists.
    unsafe {
        std::env::set_var("GPUI_ADAPTER_HINT_FILE", &path);
        if let Some((name, value)) = pin {
            std::env::set_var(name, value);
            std::env::set_var("KARUI_GPU_PINNED", "1");
        }
    }
}
