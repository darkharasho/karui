//! The vendored renderer's pipeline-cache file helpers. wgpu validates the contents (the
//! device-level half is a hand check); these cover the file handling.
#![cfg(target_os = "linux")]

use gpui_renderer_wgpu::pipeline_cache::{load_cache_bytes, store_cache_bytes};

const KEY: &str = "wgpu_pipeline_cache_vulkan_4318_9999";

fn dir() -> tempfile_dir::Dir {
    tempfile_dir::Dir::new()
}

/// A tiny temp dir, so the test needs no new dependency.
mod tempfile_dir {
    use std::path::{Path, PathBuf};

    pub struct Dir(PathBuf);

    impl Dir {
        pub fn new() -> Self {
            let unique = format!(
                "karui-pipeline-cache-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            );
            let path = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(&path).unwrap();
            Dir(path)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn pipeline_cache_round_trips_bytes() {
    let d = dir();
    let nested = d.path().join("karui").join("wgpu");
    let data: Vec<u8> = (0..=255u8).cycle().take(10_000).collect();
    store_cache_bytes(&nested, KEY, &data).unwrap();
    assert_eq!(load_cache_bytes(&nested, KEY), Some(data));
}

#[test]
fn missing_pipeline_cache_is_none() {
    let d = dir();
    assert_eq!(load_cache_bytes(d.path(), KEY), None);
    assert_eq!(load_cache_bytes(&d.path().join("no-such-dir"), KEY), None);
}

#[test]
fn corrupt_pipeline_cache_is_ignored() {
    let d = dir();
    let junk: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    std::fs::write(d.path().join(KEY), &junk).unwrap();
    // Loading does not judge the bytes; wgpu rejects them (`fallback: true`).
    assert_eq!(load_cache_bytes(d.path(), KEY), Some(junk));
    // A later store replaces them.
    store_cache_bytes(d.path(), KEY, b"fresh").unwrap();
    assert_eq!(load_cache_bytes(d.path(), KEY), Some(b"fresh".to_vec()));
}

#[test]
fn store_is_atomic() {
    let d = dir();
    store_cache_bytes(d.path(), KEY, b"one").unwrap();
    store_cache_bytes(d.path(), KEY, b"two two").unwrap();
    let names: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![KEY.to_string()], "no .tmp file is left behind");
    // A failing store (the target is a directory) leaves nothing behind either.
    let blocked = d.path().join("blocked");
    std::fs::create_dir_all(blocked.join(KEY)).unwrap();
    assert!(store_cache_bytes(&blocked, KEY, b"x").is_err());
    let left: Vec<String> = std::fs::read_dir(&blocked)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, vec![KEY.to_string()]);
}

#[test]
fn store_clears_stale_temp_files_a_dead_process_left() {
    let d = dir();
    let stale = d.path().join(format!("{KEY}.4242.0.tmp"));
    std::fs::write(&stale, b"half").unwrap();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options().write(true).open(&stale).unwrap().set_modified(hour_ago).unwrap();
    store_cache_bytes(d.path(), KEY, b"whole").unwrap();
    let names: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![KEY.to_string()]);
}

#[test]
fn store_keeps_a_temp_file_another_writer_is_still_writing() {
    // Another live KarUI process (or thread) mid-write: its fresh temp file is not deleted.
    let d = dir();
    let busy = d.path().join(format!("{KEY}.4242.7.tmp"));
    std::fs::write(&busy, b"half").unwrap();
    store_cache_bytes(d.path(), KEY, b"whole").unwrap();
    assert!(busy.exists(), "a fresh temp file was removed");
    assert_eq!(load_cache_bytes(d.path(), KEY), Some(b"whole".to_vec()));
}

#[test]
fn concurrent_stores_in_one_process_never_publish_a_partial_file() {
    let d = dir();
    let blobs: Vec<Vec<u8>> = (0..6u8).map(|i| vec![i; 64 * 1024 * (usize::from(i) + 1)]).collect();
    std::thread::scope(|scope| {
        for blob in &blobs {
            let path = d.path();
            scope.spawn(move || {
                for _ in 0..20 {
                    store_cache_bytes(path, KEY, blob).unwrap();
                }
            });
        }
    });
    let stored = load_cache_bytes(d.path(), KEY).unwrap();
    assert!(blobs.contains(&stored), "the cache file is a mix of writes ({} bytes)", stored.len());
    let tmp_left = std::fs::read_dir(d.path())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(tmp_left, 0);
}
