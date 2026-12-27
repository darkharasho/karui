//! Pinning the Vulkan driver GPUI chose: which hints pin, what stops a pin, what children keep.

use std::collections::HashMap;
use std::path::Path;

use karui_host::gpu_pin::{
    child_env_scrub, clear_stale_failed, driver_glob, failed_path, hint_path, is_known_bad, pin_env,
    pinned_launch_drew, uses_hint,
};

const GOOD_HINT: &str = "0x10de 0x2782 DiscreteGpu NVIDIA";

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> =
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |k| map.get(k).cloned()
}

#[test]
fn driver_glob_maps_known_drivers() {
    assert_eq!(driver_glob(0x10de, "DiscreteGpu", "NVIDIA"), Some("*nvidia*"));
    assert_eq!(driver_glob(0x1002, "IntegratedGpu", "radv"), Some("*radeon*"));
    assert_eq!(driver_glob(0x8086, "IntegratedGpu", "Intel open-source Mesa driver"), Some("*intel*"));
    assert_eq!(driver_glob(0x10005, "Cpu", "llvmpipe"), None);
    assert_eq!(driver_glob(0x10de, "Cpu", "NVIDIA"), None);
    assert_eq!(driver_glob(0x1234, "DiscreteGpu", "NVIDIA"), None);
}

#[test]
fn nvk_and_amdvlk_do_not_pin() {
    // Same vendors as the proprietary NVIDIA driver and RADV, but other ICDs.
    assert_eq!(driver_glob(0x10de, "DiscreteGpu", "NVK"), None);
    assert_eq!(driver_glob(0x1002, "DiscreteGpu", "AMD open-source driver"), None);
    assert_eq!(pin_env(Some("0x10de 0x2782 DiscreteGpu NVK\n"), &env(&[])), None);
    assert_eq!(pin_env(Some("0x1002 0x73bf DiscreteGpu AMD open-source driver"), &env(&[])), None);
}

#[test]
fn a_hint_a_pin_failed_with_is_not_pinned_again() {
    assert!(is_known_bad(GOOD_HINT, Some("0x10de 0x2782 DiscreteGpu NVIDIA\n")));
    assert!(!is_known_bad(GOOD_HINT, Some("0x1002 0x1 IntegratedGpu radv")));
    assert!(!is_known_bad(GOOD_HINT, None));
}

#[test]
fn pins_from_a_good_hint() {
    assert_eq!(
        pin_env(Some(GOOD_HINT), &env(&[])),
        Some(("VK_LOADER_DRIVERS_SELECT", "*nvidia*".to_owned()))
    );
    // A trailing newline (the file ends with one) and a multi-word driver are fine.
    assert_eq!(
        pin_env(Some("0x1002 0x73bf IntegratedGpu radv\n"), &env(&[])),
        Some(("VK_LOADER_DRIVERS_SELECT", "*radeon*".to_owned()))
    );
}

#[test]
fn garbage_hint_does_not_pin() {
    for hint in ["not a hint", "", "0x10de", "10de 2782 DiscreteGpu NVIDIA", "0xzz 0x1 DiscreteGpu NVIDIA", "0x10de 0x1 DiscreteGpu"] {
        assert_eq!(pin_env(Some(hint), &env(&[])), None, "{hint:?}");
    }
    assert_eq!(pin_env(None, &env(&[])), None);
}

#[test]
fn pin_respects_user_vulkan_env() {
    for name in
        ["VK_LOADER_DRIVERS_SELECT", "VK_LOADER_DRIVERS_DISABLE", "VK_DRIVER_FILES", "VK_ICD_FILENAMES"]
    {
        assert_eq!(pin_env(Some(GOOD_HINT), &env(&[(name, "x")])), None, "{name}");
    }
}

#[test]
fn pin_respects_user_gpu_choice() {
    for name in ["GPUI_DEVICE_ID", "DRI_PRIME", "__NV_PRIME_RENDER_OFFLOAD", "MESA_VK_DEVICE_SELECT"] {
        assert_eq!(pin_env(Some(GOOD_HINT), &env(&[(name, "1")])), None, "{name}");
    }
}

#[test]
fn stale_pin_retries_unpinned() {
    assert_eq!(pin_env(Some(GOOD_HINT), &env(&[("KARUI_GPU_UNPINNED", "1")])), None);
}

#[test]
fn children_lose_the_pin() {
    let pinned = child_env_scrub(&env(&[("KARUI_GPU_PINNED", "1")]));
    assert!(pinned.contains(&"VK_LOADER_DRIVERS_SELECT"));
    assert!(pinned.contains(&"KARUI_GPU_PINNED"));
    assert!(pinned.contains(&"GPUI_ADAPTER_HINT_FILE"));
    // Not pinned by us: a VK_LOADER_DRIVERS_SELECT is the user's own and passes through.
    let unpinned = child_env_scrub(&env(&[("VK_LOADER_DRIVERS_SELECT", "*radeon*")]));
    assert!(!unpinned.contains(&"VK_LOADER_DRIVERS_SELECT"));
    assert!(unpinned.contains(&"KARUI_GPU_PINNED"));
    assert!(unpinned.contains(&"KARUI_GPU_UNPINNED"));
}

#[test]
fn hint_lives_under_the_karui_cache_dir() {
    assert_eq!(hint_path(Path::new("/c")), Path::new("/c/karui/gpu-adapter"));
}

#[test]
fn a_user_gpu_choice_neither_reads_nor_records_the_hint() {
    assert!(uses_hint(&env(&[])));
    for name in [
        "GPUI_DEVICE_ID",
        "DRI_PRIME",
        "__NV_PRIME_RENDER_OFFLOAD",
        "MESA_VK_DEVICE_SELECT",
        "VK_LOADER_DRIVERS_SELECT",
        "VK_LOADER_DRIVERS_DISABLE",
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
    ] {
        assert!(!uses_hint(&env(&[(name, "1")])), "{name}");
    }
    // The retry after a stale pin is not the user's choice: it records the adapter it found.
    assert!(uses_hint(&env(&[("KARUI_GPU_UNPINNED", "1")])));
}

/// A temp cache dir holding the failed marker; returns the dir and the hint path.
fn with_marker(name: &str, failed: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("karui-gpu-pin-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hint = hint_path(&dir);
    std::fs::create_dir_all(hint.parent().unwrap()).unwrap();
    std::fs::write(failed_path(&hint), failed).unwrap();
    (dir, hint)
}

#[test]
fn failed_marker_is_removed_when_the_hint_changes() {
    let (dir, hint) = with_marker("changed", GOOD_HINT);
    clear_stale_failed(&hint, Some("0x1002 0x73bf IntegratedGpu radv\n"));
    assert!(!failed_path(&hint).exists());
    // No marker is fine.
    clear_stale_failed(&hint, Some(GOOD_HINT));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_marker_kept_while_the_hint_matches() {
    let (dir, hint) = with_marker("kept", &format!("{GOOD_HINT}\n"));
    clear_stale_failed(&hint, Some(GOOD_HINT));
    assert!(failed_path(&hint).exists());
    // No hint says nothing changed: the retry after a stale pin starts without one.
    clear_stale_failed(&hint, None);
    assert!(failed_path(&hint).exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_marker_is_removed_after_a_pinned_launch_draws() {
    let (dir, hint) = with_marker("drew", GOOD_HINT);
    std::fs::write(&hint, GOOD_HINT).unwrap();
    pinned_launch_drew(&hint);
    assert!(!failed_path(&hint).exists());
    assert!(hint.exists(), "only the marker goes");
    // No marker is fine.
    pinned_launch_drew(&hint);
    let _ = std::fs::remove_dir_all(dir);
}
