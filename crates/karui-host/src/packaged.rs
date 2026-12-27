//! A packaged launch: the host, renamed to the app's name, with the app in `resources/app` beside
//! it, run the way packaged Electron runs one.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use karui_electron::AppSpec;

/// The variable a launcher in front of the host sets to its own path.
const LAUNCHER_ENV: &str = "KARUI_LAUNCHER";
static LAUNCHER: OnceLock<OsString> = OnceLock::new();

/// Takes `KARUI_LAUNCHER` out of the environment, so that no child process inherits it.
///
/// # Safety
/// Calls `std::env::remove_var`: no other thread may exist yet, so call it first thing in `main`.
pub unsafe fn take_launcher() -> Option<&'static OsStr> {
    let value = std::env::var_os(LAUNCHER_ENV)?;
    // SAFETY: the caller guarantees no other thread exists.
    unsafe { std::env::remove_var(LAUNCHER_ENV) };
    Some(LAUNCHER.get_or_init(|| value))
}

/// Gives a process that starts the host over the launcher it was started by.
pub(crate) fn pass_launcher(command: &mut std::process::Command) {
    if let Some(launcher) = LAUNCHER.get() {
        command.env(LAUNCHER_ENV, launcher);
    }
}

pub struct Packaged {
    /// `resources/app`, beside the real executable.
    pub app_dir: PathBuf,
    /// `process.execPath`.
    pub exec_path: PathBuf,
}

/// The app installed with `exe`, if there is one. `launcher` is `$KARUI_LAUNCHER`.
pub fn find(exe: &Path, launcher: Option<&OsStr>) -> Option<Packaged> {
    // Linux's `current_exe` has no symlinks left; Windows' can name one.
    let exe = match exe.canonicalize() {
        Ok(real) if exe.is_symlink() => karui_js::without_verbatim_prefix(&real),
        _ => exe.to_path_buf(),
    };
    let app_dir = exe.parent()?.join("resources").join("app");
    if !app_dir.join("package.json").is_file() {
        return None;
    }
    let exec_path = launcher.filter(|l| !l.is_empty()).map_or(exe, PathBuf::from);
    Some(Packaged { app_dir, exec_path })
}

/// A packaged launch's arguments without the switches Chromium would have consumed
/// (electron-builder's AppImage desktop entry passes `--no-sandbox`).
pub fn app_args(args: &[String]) -> Vec<String> {
    let is_switch = |arg: &str| {
        matches!(arg, "--no-sandbox" | "--disable-gpu-sandbox")
            || arg.starts_with("--ozone-platform")
            || arg.starts_with("--enable-features=")
    };
    args.iter().filter(|arg| !is_switch(arg)).cloned().collect()
}

/// What the main process is told about the app in `app_dir`. `packaged_exec` is
/// [`Packaged::exec_path`] on a packaged launch, `None` for `--app-dir`.
pub(crate) fn app_spec(app_dir: &Path, argv: &[String], packaged_exec: Option<&Path>) -> anyhow::Result<AppSpec> {
    let (app_dir, exec_path) = match packaged_exec {
        // Taken as it is: its parent is the `resources` folder.
        Some(exec) => (app_dir.to_path_buf(), exec.to_path_buf()),
        None => (app_dir.canonicalize()?, std::env::current_exe()?),
    };
    Ok(AppSpec {
        app_dir,
        argv: argv.to_vec(),
        exec_path,
        cwd: std::env::current_dir()?,
        packaged: packaged_exec.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    /// An empty folder for one test, with `resources/app/package.json` in it if `app`.
    fn folder(test: &str, app: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("karui-packaged-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if app {
            std::fs::create_dir_all(dir.join("resources/app")).unwrap();
            std::fs::write(dir.join("resources/app/package.json"), "{}").unwrap();
        }
        dir
    }

    #[test]
    fn finds_the_app_beside_the_executable() {
        let dir = folder("found", true);
        let found = find(&dir.join("hml"), None).expect("packaged");
        assert_eq!(found.app_dir, dir.join("resources").join("app"));
        assert_eq!(found.exec_path, dir.join("hml"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_app_folder_means_not_packaged() {
        let dir = folder("none", false);
        assert!(find(&dir.join("karui"), None).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_launcher_path_becomes_exec_path() {
        let dir = folder("launcher", true);
        let exe = dir.join("hml-host");
        let found = find(&exe, Some(OsStr::new("/opt/hml/hml"))).expect("packaged");
        assert_eq!(found.exec_path, Path::new("/opt/hml/hml"));
        assert_eq!(found.app_dir, dir.join("resources").join("app"));
        assert_eq!(find(&exe, Some(OsStr::new(""))).expect("packaged").exec_path, exe);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_executable_finds_the_app_beside_the_real_one() {
        let dir = folder("symlink", true);
        std::fs::write(dir.join("hml"), "").unwrap();
        let elsewhere = folder("symlink-bin", false);
        std::os::unix::fs::symlink(dir.join("hml"), elsewhere.join("hml")).unwrap();
        let found = find(&elsewhere.join("hml"), None).expect("packaged");
        let real = dir.canonicalize().unwrap();
        assert_eq!(found.app_dir, real.join("resources").join("app"));
        assert_eq!(found.exec_path, real.join("hml"));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&elsewhere).unwrap();
    }

    #[test]
    fn chromium_switches_are_dropped_and_the_rest_kept() {
        assert_eq!(app_args(&s(&["--no-sandbox", "nxm://a/b?c=1"])), s(&["nxm://a/b?c=1"]));
        assert_eq!(app_args(&s(&["--cli", "games", "--json"])), s(&["--cli", "games", "--json"]));
        let switches = s(&["--disable-gpu-sandbox", "--ozone-platform=x11", "--ozone-platform-hint=auto", "--enable-features=A,B"]);
        assert!(app_args(&switches).is_empty());
        let near = s(&["--no-sandbox-please", "--enable-features", "--disable-gpu"]);
        assert_eq!(app_args(&near), near);
    }
}
