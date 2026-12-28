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

/// The launcher this process was started by, if any.
#[cfg(target_os = "linux")]
pub(crate) fn launcher() -> Option<&'static Path> {
    LAUNCHER.get().map(Path::new)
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

/// The name to call the packaged app in `app_dir` by in messages to the user: the one karui-pack
/// put in `resources/karui-app.json`, else `app.getName()`'s. The manifest alone won't do, as its
/// name is also the data folder's and may not be what users know the app as.
pub fn display_name(app_dir: &Path) -> String {
    let packed = || {
        let text = std::fs::read_to_string(app_dir.parent()?.join("karui-app.json")).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        json.get("name")?.as_str().filter(|name| !name.is_empty()).map(str::to_owned)
    };
    packed().unwrap_or_else(|| karui_electron::app_name(app_dir))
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

/// The Wayland app id and X11 `WM_CLASS` of a packaged app's windows: Electron 44.8's, so that an
/// app's taskbar pins, icon and window rules still match after it moves to KarUI. That is the
/// manifest's `desktopName`, or its name as a slug, or `exec_path`'s name if nothing is left of it.
pub(crate) fn window_app_id(app_dir: &Path, exec_path: &Path) -> String {
    let manifest = std::fs::read_to_string(app_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let field = |key: &str| manifest.as_ref()?.get(key)?.as_str().filter(|value| !value.is_empty());
    if let Some(desktop) = field("desktopName") {
        return desktop.strip_suffix(".desktop").unwrap_or(desktop).to_owned();
    }
    let slug = slug(field("productName").or_else(|| field("name")).unwrap_or("Electron"));
    if slug.is_empty() { exec_path.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { slug }
}

/// `text` in lower case, without accents, and with one `-` for each run of anything but ASCII
/// letters and digits.
fn slug(text: &str) -> String {
    let decomposed = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    let mut slug = String::new();
    for c in decomposed.chars().filter(|c| !matches!(c, '\u{300}'..='\u{36f}')) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(slug.trim_end_matches('-').len());
    slug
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

    /// Each expected value was read from Electron 44.8.0 running that manifest as `Exe-Name`.
    #[test]
    fn windows_have_the_app_id_electron_gives_them() {
        let dir = folder("app-id", true);
        for (manifest, expected) in [
            (r#"{"name":"hml"}"#, "hml"),
            (r#"{"name":"Pkg-Name"}"#, "pkg-name"),
            (r#"{"name":"@scope/pkg"}"#, "scope-pkg"),
            (r#"{"name":"pkg-name","productName":"My App"}"#, "my-app"),
            (r#"{"name":"x","productName":"My_App.v2 (Bèta)!"}"#, "my-app-v2-beta"),
            (r#"{"name":"x","productName":"-A  b--c"}"#, "a-b-c"),
            (r#"{"name":"x","productName":"日本"}"#, "Exe-Name"),
            (r#"{"name":"pkg-name","desktopName":"Some.Desk.desktop"}"#, "Some.Desk"),
            (r#"{"name":"x","productName":"","desktopName":"plain"}"#, "plain"),
            ("{}", "electron"),
        ] {
            std::fs::write(dir.join("resources/app/package.json"), manifest).unwrap();
            assert_eq!(window_app_id(&dir.join("resources/app"), Path::new("/opt/Exe-Name")), expected, "{manifest}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_shown_name_is_the_packagers_or_the_manifests() {
        let dir = folder("shown-name", true);
        let app = dir.join("resources/app");
        let ours = dir.join("resources/karui-app.json");
        std::fs::write(app.join("package.json"), r#"{"name":"hml"}"#).unwrap();
        assert_eq!(display_name(&app), "hml");
        for (text, expected) in [
            (r#"{"name":"HML"}"#, "HML"),
            (r#"{"name":""}"#, "hml"),
            (r#"{"name":1}"#, "hml"),
            ("{}", "hml"),
            (r#"{"name":"HM"#, "hml"),
        ] {
            std::fs::write(&ours, text).unwrap();
            assert_eq!(display_name(&app), expected, "{text}");
        }
        std::fs::remove_file(&ours).unwrap();
        std::fs::create_dir(&ours).unwrap();
        assert_eq!(display_name(&app), "hml", "unreadable");
        std::fs::write(app.join("package.json"), r#"{"name":"hml","productName":"Manifest"}"#).unwrap();
        assert_eq!(display_name(&app), "Manifest");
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
