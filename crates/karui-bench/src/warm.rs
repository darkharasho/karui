//! Warm and cold runs. A cold run starts with empty GPU, shader and code caches. A warm run starts
//! with the caches the engine itself wrote in earlier runs, and nothing else: the HTTP cache, the
//! profile and the stage are fresh every time, so both engines are warm in the same sense.
use crate::prepare::copy_dir;
use crate::Engine;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Condition {
    #[default]
    Cold,
    Warm,
}

impl Condition {
    pub fn name(self) -> &'static str {
        match self {
            Condition::Cold => "cold",
            Condition::Warm => "warm",
        }
    }
}

/// Chromium's GPU, shader and V8 code caches under Electron's userData. The HTTP `Cache` is left
/// out on purpose: covers come from the network for both engines.
pub const ELECTRON_WARM_DIRS: &[&str] =
    &["GPUCache", "Code Cache", "GrShaderCache", "ShaderCache", "DawnGraphiteCache", "DawnWebGPUCache"];

/// The top-level entries of a warm `xdg-cache` that survive a run (case-insensitive prefix match,
/// so `radv_builtin_shaders64` is kept). Everything else is deleted after each run.
pub const XDG_CACHE_KEEP: &[&str] = &["nvidia", "mesa_shader_cache", "mesa_shader_cache_db", "radv_builtin_shaders", "karui"];

/// Windows' `LOCALAPPDATA` is the same directory; its driver caches have other names.
#[cfg(windows)]
const PLATFORM_CACHE_KEEP: &[&str] = &["d3dscache", "amd", "intel"];
#[cfg(not(windows))]
const PLATFORM_CACHE_KEEP: &[&str] = &[];

fn engine_dir(engine: Engine) -> &'static str {
    match engine {
        Engine::Karui => "karui",
        Engine::Electron => "electron",
    }
}

/// What persists between warm runs, per engine, under one root.
pub struct WarmStore {
    root: PathBuf,
}

impl WarmStore {
    pub fn new(root: &Path) -> Result<WarmStore> {
        let store = WarmStore { root: root.to_path_buf() };
        for engine in [Engine::Karui, Engine::Electron] {
            std::fs::create_dir_all(store.xdg_cache(engine))?;
        }
        Ok(store)
    }

    /// The engine's persistent `XDG_CACHE_HOME`.
    pub fn xdg_cache(&self, engine: Engine) -> PathBuf {
        self.root.join(engine_dir(engine)).join("xdg-cache")
    }

    /// The stage copy's stable path: the same on every warm run, as for an installed app.
    pub fn stage(&self, engine: Engine) -> PathBuf {
        self.root.join(engine_dir(engine)).join("stage")
    }

    fn saved(&self, engine: Engine) -> PathBuf {
        self.root.join(engine_dir(engine)).join("user-data")
    }

    /// Puts the saved Electron caches into a fresh userData. KarUI keeps its caches in the XDG
    /// cache dir, so there is nothing to restore.
    pub fn restore_into(&self, engine: Engine, user_data: &Path) -> Result<()> {
        if engine == Engine::Karui {
            return Ok(());
        }
        copy_warm_dirs(&self.saved(engine), user_data)
    }

    /// Keeps this run's Electron caches for the next one, replacing the previous ones.
    pub fn save_from(&self, engine: Engine, user_data: &Path) -> Result<()> {
        if engine == Engine::Karui {
            return Ok(());
        }
        let saved = self.saved(engine);
        if saved.exists() {
            std::fs::remove_dir_all(&saved)?;
        }
        copy_warm_dirs(user_data, &saved)
    }

    /// Deletes everything in the engine's warm `xdg-cache` that is not a GPU or shader cache, and
    /// returns what it removed.
    pub fn prune(&self, engine: Engine) -> Result<Vec<String>> {
        let dir = self.xdg_cache(engine);
        let mut removed = Vec::new();
        for entry in std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            if XDG_CACHE_KEEP.iter().chain(PLATFORM_CACHE_KEEP).any(|k| lower.starts_with(k)) {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
            removed.push(name);
        }
        removed.sort();
        Ok(removed)
    }
}

fn copy_warm_dirs(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for dir in ELECTRON_WARM_DIRS {
        let src = from.join(dir);
        if src.is_dir() {
            copy_dir(&src, &to.join(dir)).with_context(|| format!("copying {}", src.display()))?;
        }
    }
    Ok(())
}

/// The environment of one run. The config and app-data dirs are always fresh under `run_root`; the
/// cache dir is fresh too when cold, and the engine's persistent one when warm. `LOCALAPPDATA` is
/// set on every OS (harmless on Linux); on Windows it holds the driver shader caches.
pub fn run_env(run_root: &Path, condition: Condition, warm: Option<(&WarmStore, Engine)>) -> Vec<(&'static str, PathBuf)> {
    let cache = match (condition, warm) {
        (Condition::Warm, Some((store, engine))) => store.xdg_cache(engine),
        _ => run_root.join("cache"),
    };
    env_with_cache(run_root, &cache)
}

/// [`run_env`] with the cache dir given.
pub fn env_with_cache(run_root: &Path, cache: &Path) -> Vec<(&'static str, PathBuf)> {
    let app_data = run_root.join("appdata");
    vec![
        ("XDG_CONFIG_HOME", app_data.clone()),
        ("APPDATA", app_data),
        ("XDG_CACHE_HOME", cache.to_path_buf()),
        ("LOCALAPPDATA", cache.to_path_buf()),
    ]
}
