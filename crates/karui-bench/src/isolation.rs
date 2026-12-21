//! Isolation guards. Every directory a run writes to must be an absolute path outside the owner's
//! real config, cache and data dirs. A relative `XDG_CACHE_HOME` is ignored by apps (per the XDG
//! spec), which then fall back to the real `~/.cache`, so relative values are refused, and the
//! real `karui` cache dir is fingerprinted before and after a run.
use anyhow::{bail, Result};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Makes `p` absolute and normal: relative to the current dir, `.`/`..` resolved, and symlinks
/// resolved for the part that exists (the rest may not exist yet).
pub fn absolutize(p: &Path) -> Result<PathBuf> {
    let abs = std::path::absolute(p)?;
    let mut norm = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }
    // Resolve symlinks for the longest existing prefix.
    let mut existing = norm.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(n) => rest.push(n.to_owned()),
            None => return Ok(norm),
        }
        existing.pop();
    }
    let mut out = existing.canonicalize()?;
    out.extend(rest.iter().rev());
    Ok(out)
}

/// The owner's real directories a run must never use: home config/cache/data, plus whatever the
/// bench's own environment names for them.
pub fn forbidden_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    // The temp dir may legitimately sit under a real dir (Windows: `%LOCALAPPDATA%\Temp`), where
    // every run's scratch root lives, so a real dir that contains it is not forbidden as a whole.
    let temp = absolutize(&std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
    let mut add = |p: PathBuf| {
        if p.is_absolute() {
            let p = absolutize(&p).unwrap_or(p);
            if !temp.starts_with(&p) {
                roots.push(p);
            }
        }
    };
    for var in ["HOME", "USERPROFILE"] {
        if let Some(h) = std::env::var_os(var) {
            let h = PathBuf::from(h);
            for sub in [".cache", ".config", ".local/share", ".local/state", "AppData"] {
                add(h.join(sub));
            }
        }
    }
    for var in ["XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "APPDATA", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(var) {
            add(PathBuf::from(v));
        }
    }
    roots
}

/// Fails loudly unless every isolation variable is absolute and outside `forbidden`.
pub fn check_env_against<'a, I, P>(vars: I, forbidden: &[PathBuf]) -> Result<()>
where
    I: IntoIterator<Item = (&'a str, P)>,
    P: AsRef<Path>,
{
    for (name, value) in vars {
        let value = value.as_ref();
        if !value.is_absolute() {
            bail!("isolation: {name}={} is not absolute; the app would ignore it and use the owner's real dirs", value.display());
        }
        let value = absolutize(value)?;
        if let Some(root) = forbidden.iter().find(|r| value.starts_with(r) || r.starts_with(&value)) {
            bail!("isolation: {name}={} overlaps the owner's real dir {}", value.display(), root.display());
        }
    }
    Ok(())
}

/// [`check_env_against`] with the owner's real dirs.
pub fn check_env<'a, I, P>(vars: I) -> Result<()>
where
    I: IntoIterator<Item = (&'a str, P)>,
    P: AsRef<Path>,
{
    check_env_against(vars, &forbidden_roots())
}

/// A cheap fingerprint of a directory tree: existence, entry count, total size, newest mtime.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Fingerprint {
    exists: bool,
    entries: u64,
    bytes: u64,
    newest: Option<SystemTime>,
}

pub fn fingerprint(p: &Path) -> Fingerprint {
    let mut f = Fingerprint { exists: p.exists(), entries: 0, bytes: 0, newest: None };
    fn walk(p: &Path, f: &mut Fingerprint) {
        let Ok(md) = std::fs::symlink_metadata(p) else { return };
        f.entries += 1;
        f.bytes += md.len();
        if let Ok(m) = md.modified() {
            f.newest = Some(f.newest.map_or(m, |n| n.max(m)));
        }
        if md.is_dir() {
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    walk(&e.path(), f);
                }
            }
        }
    }
    if f.exists {
        walk(p, &mut f);
    }
    f
}

/// The owner's real KarUI cache dir, watched for the length of a bench: it must not be created
/// or modified.
pub struct RealCacheWatch {
    dir: PathBuf,
    before: Fingerprint,
}

impl RealCacheWatch {
    pub fn start() -> Option<RealCacheWatch> {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
        Some(Self::watching(base.join("karui")))
    }

    pub fn watching(dir: PathBuf) -> RealCacheWatch {
        let before = fingerprint(&dir);
        RealCacheWatch { dir, before }
    }

    pub fn verify(&self) -> Result<()> {
        if fingerprint(&self.dir) != self.before {
            bail!("isolation: the owner's real cache dir {} was created or modified during the run", self.dir.display());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolutize_makes_relative_paths_absolute_and_normal() {
        let p = absolutize(Path::new("results/../results/x/./y")).unwrap();
        assert!(p.is_absolute());
        assert!(!p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)));
        assert!(p.ends_with("results/x/y"));
    }

    #[test]
    fn relative_value_is_rejected() {
        let err = check_env_against([("XDG_CACHE_HOME", PathBuf::from("rel/cache"))], &[]).unwrap_err();
        assert!(err.to_string().contains("XDG_CACHE_HOME"), "{err}");
    }

    #[test]
    fn value_inside_or_above_a_real_dir_is_rejected() {
        let real = tempfile::tempdir().unwrap();
        let roots = vec![absolutize(&real.path().join(".cache")).unwrap()];
        assert!(check_env_against([("XDG_CACHE_HOME", real.path().join(".cache/karui"))], &roots).is_err());
        assert!(check_env_against([("XDG_CACHE_HOME", real.path().to_path_buf())], &roots).is_err());
        assert!(check_env_against([("XDG_CACHE_HOME", real.path().join("elsewhere"))], &roots).is_ok());
    }

    #[test]
    fn watch_flags_creation_and_modification() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("karui");
        let w = RealCacheWatch::watching(dir.clone());
        w.verify().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        assert!(w.verify().is_err());
        let w = RealCacheWatch::watching(dir.clone());
        w.verify().unwrap();
        std::fs::write(dir.join("hint"), "x").unwrap();
        assert!(w.verify().is_err());
    }
}
