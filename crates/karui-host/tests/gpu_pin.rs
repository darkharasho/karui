//! Pinning the Vulkan driver GPUI chose: which hints pin, what stops a pin, what children keep.

use std::collections::HashMap;
use std::path::Path;

use karui_host::gpu_pin::{child_env_scrub, driver_glob, hint_path, pin_env};

const GOOD_HINT: &str = "0x10de 0x2782 DiscreteGpu NVIDIA";

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> =
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |k| map.get(k).cloned()
}

#[test]
fn driver_glob_maps_known_vendors() {
    assert_eq!(driver_glob(0x10de, "DiscreteGpu"), Some("*nvidia*"));
    assert_eq!(driver_glob(0x1002, "IntegratedGpu"), Some("*radeon*"));
    assert_eq!(driver_glob(0x8086, "IntegratedGpu"), Some("*intel*"));
    assert_eq!(driver_glob(0x10005, "Cpu"), None);
    assert_eq!(driver_glob(0x10de, "Cpu"), None);
    assert_eq!(driver_glob(0x1234, "DiscreteGpu"), None);
}

#[test]
fn pins_from_a_good_hint() {
    assert_eq!(
        pin_env(Some(GOOD_HINT), &env(&[])),
        Some(("VK_LOADER_DRIVERS_SELECT", "*nvidia*".to_owned()))
    );
    // A trailing newline (the file ends with one) and a multi-word driver are fine.
    assert_eq!(
        pin_env(Some("0x1002 0x73bf IntegratedGpu radv Mesa 26\n"), &env(&[])),
        Some(("VK_LOADER_DRIVERS_SELECT", "*radeon*".to_owned()))
    );
}

#[test]
fn garbage_hint_does_not_pin() {
    for hint in ["not a hint", "", "0x10de", "10de 2782 DiscreteGpu x", "0xzz 0x1 DiscreteGpu x"] {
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
    for name in ["GPUI_DEVICE_ID", "DRI_PRIME", "__NV_PRIME_RENDER_OFFLOAD"] {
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
