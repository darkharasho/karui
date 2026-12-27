//! Warm and cold runs. A cold run starts with everything fresh. A warm run is the installed app's
//! second launch: the engine's whole cache dir (`XDG_CACHE_HOME`) and whole userData persist from
//! the earlier runs, and only HML's data files are re-seeded, so both engines are warm in the same
//! sense.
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

/// What a warm run re-seeds from the fixture on top of the restored userData: HML's own data
/// files, so every run starts from the same settings and ecosystem cache (with a fresh `fetchedAt`).
pub const RESEED_FILES: &[&str] = &["settings.json", "cache/ecosystem.json"];

/// Process-lock files a killed app leaves in userData; they are never carried to the next run.
/// `KaruiSingleton` is KarUI's single-instance endpoint: on Windows a stale one makes the next launch
/// wait ~2 s for the TCP connect to a dead loopback port to fail, and a clean exit removes it.
const LOCK_FILES: &[&str] = &["SingletonLock", "SingletonCookie", "SingletonSocket", "lockfile", "KaruiSingleton"];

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

    /// Puts the userData the previous warm run left into a freshly seeded one. HML's data files
    /// (`RESEED_FILES`) keep the fresh seed; everything else the engine wrote is restored.
    pub fn restore_into(&self, engine: Engine, user_data: &Path) -> Result<()> {
        let saved = self.saved(engine);
        if !saved.is_dir() {
            return Ok(());
        }
        copy_tree(&saved, user_data, Path::new(""), &|rel| {
            // Compared as `/`-joined text, so a Windows `\` path matches too, and ignoring case
            // on Windows, where `cache` and `Cache` are one directory.
            let rel_text = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            RESEED_FILES.iter().any(|f| if cfg!(windows) { rel_text.eq_ignore_ascii_case(f) } else { rel_text == *f })
                || rel.file_name().is_some_and(|n| LOCK_FILES.iter().any(|l| n == *l))
        })
    }

    /// Keeps this run's whole userData for the next one, replacing the previous copy.
    pub fn save_from(&self, engine: Engine, user_data: &Path) -> Result<()> {
        let saved = self.saved(engine);
        if saved.exists() {
            std::fs::remove_dir_all(&saved)?;
        }
        copy_tree(user_data, &saved, Path::new(""), &|_| false)
    }
}

/// Copies `from` into `to`, recreating symlinks, leaving out every path (relative to the root of
/// the copy) that `skip` names.
fn copy_tree(from: &Path, to: &Path, rel: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let rel = rel.join(entry.file_name());
        if skip(&rel) {
            continue;
        }
        let dest = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            #[cfg(unix)]
            {
                let _ = std::fs::remove_file(&dest);
                std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &dest)?;
            }
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &dest, &rel, skip)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &dest)?;
        }
        // Sockets and fifos are live-process state, not cache: never carried over.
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
    env_with_dirs(&run_root.join("appdata"), cache)
}

/// The variables for a given config/app-data dir and cache dir. On Linux the home, data and state
/// dirs are in the app-data dir too (HML's profile is its `hml` subfolder).
pub fn env_with_dirs(app_data: &Path, cache: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut env = vec![
        ("XDG_CONFIG_HOME", app_data.to_path_buf()),
        ("APPDATA", app_data.to_path_buf()),
        ("XDG_CACHE_HOME", cache.to_path_buf()),
        ("LOCALAPPDATA", cache.to_path_buf()),
    ];
    if cfg!(target_os = "linux") {
        env.push(("HOME", app_data.join("home")));
        env.push(("XDG_DATA_HOME", app_data.join("xdg-data")));
        env.push(("XDG_STATE_HOME", app_data.join("xdg-state")));
    }
    env
}
