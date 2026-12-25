//! KarUI: a persisted wgpu pipeline cache (see docs/notes/vendor-gpui-renderer-wgpu.md, hunk 3).
//!
//! Active only when `GPUI_PIPELINE_CACHE_DIR` is set and the device has
//! `Features::PIPELINE_CACHE`. The cache blob lives in `<dir>/<pipeline_cache_key>`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Reads the cache blob `<dir>/<key>`. `None` when it is missing or unreadable. The bytes are
/// not validated here: wgpu does that when the cache is created with `fallback: true`.
pub fn load_cache_bytes(dir: &Path, key: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(key)).ok()
}

/// Writes `<dir>/<key>` atomically (a temp file in the same directory, then a rename), creating
/// `dir` when needed. No temp file is left behind on failure.
pub fn store_cache_bytes(dir: &Path, key: &str, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(key);
    // A process that exited mid-write leaves its temp file behind; clear those first.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.len() > key.len() && name.starts_with(key) && name.ends_with(".tmp") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let tmp = dir.join(format!("{key}.{}.tmp", std::process::id()));
    let written = std::fs::File::create(&tmp).and_then(|mut file| file.write_all(data));
    let result = written.and_then(|()| std::fs::rename(&tmp, &target));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The device's pipeline cache plus where it is persisted.
pub(crate) struct PipelineCacheState {
    pub(crate) cache: wgpu::PipelineCache,
    dir: PathBuf,
    key: String,
    loaded_len: usize,
    saved: AtomicBool,
    /// KarUI: pipelines were created after the first save (the blur pipelines, made by the
    /// first frame with a blur), so the next presented frame saves again.
    resave: AtomicBool,
}

impl PipelineCacheState {
    /// `None` unless `GPUI_PIPELINE_CACHE_DIR` is set, the device has `PIPELINE_CACHE` and the
    /// backend has a cache key (Vulkan).
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
    ) -> Option<std::sync::Arc<Self>> {
        let dir = PathBuf::from(std::env::var_os("GPUI_PIPELINE_CACHE_DIR")?);
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        let key = wgpu::util::pipeline_cache_key(&adapter.get_info())?;
        let data = load_cache_bytes(&dir, &key);
        let loaded_len = data.as_ref().map_or(0, Vec::len);
        // SAFETY: `data` is either absent or a file this code wrote from `get_data`; anything
        // else (corrupt, another driver or wgpu version) is rejected by wgpu because
        // `fallback: true` makes it start an empty cache instead.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("karui_pipeline_cache"),
                data: data.as_deref(),
                fallback: true,
            })
        };
        Some(std::sync::Arc::new(Self { cache, dir, key, loaded_len, saved: AtomicBool::new(false), resave: AtomicBool::new(false) }))
    }

    /// Called after the first presented frame: writes the cache on a background thread, once,
    /// when it differs in size from what was loaded.
    pub(crate) fn save_once(self: &std::sync::Arc<Self>) {
        if self.saved.swap(true, Ordering::AcqRel) {
            if self.resave.swap(false, Ordering::AcqRel) {
                self.save();
            }
            return;
        }
        self.save();
    }

    /// KarUI: asks the next [`Self::save_once`] to save again, for pipelines created later.
    pub(crate) fn request_resave(&self) {
        self.resave.store(true, Ordering::Release);
    }

    fn save(self: &std::sync::Arc<Self>) {
        let state = std::sync::Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("karui-pipeline-cache".into())
            .spawn(move || {
                let Some(data) = state.cache.get_data() else { return };
                if data.len() != state.loaded_len {
                    let _ = store_cache_bytes(&state.dir, &state.key, &data);
                }
            });
    }
}
