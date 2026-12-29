//! The way back to Electron for an app that KarUI can't start: whether earlier launches worked
//! ([`Marker`]), the offer ([`offer`]), and the download ([`electron_release`], [`install`]). The
//! `karui-rescue` binary runs them; the host uses the rest. Nothing here needs JavaScript, a GPU or
//! a system library.

pub mod dialog;
pub mod feed;
pub mod install;
pub mod marker;
pub mod old_app;
mod signer;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub use dialog::{Choice, Reason, offer};
pub use feed::{Release, electron_release};
pub use install::{Target, install};
pub use marker::{Marker, Turn};

/// Exit code when KarUI can't start the app and nothing else was started.
pub const EXIT_CANT_START: i32 = 3;

/// The switch in front of an app's own commands, which run without a window (`hml --cli games`).
/// It is HML's, and so has to be the switch of any other app with commands.
const COMMAND_SWITCH: &str = "--cli";

/// Whether a launch with these arguments opens no window. Such a launch says nothing about whether
/// the app can start, and nobody may be there to answer a dialog.
pub fn is_windowless<T: AsRef<OsStr>>(args: &[T]) -> bool {
    args.iter().any(|arg| arg.as_ref() == COMMAND_SWITCH || arg.as_ref() == "--headless")
}

/// Writes a line to stderr if that is possible. `eprintln!` panics when it is not, on a full disk
/// say, and the user would never be asked anything.
pub fn log(line: impl std::fmt::Display) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// An installed app. karui-pack puts these beside each other:
///
/// | | Linux | Windows |
/// |---|---|---|
/// | what the user starts | `hml`, this crate's binary | `hml.exe`, the host |
/// | the other one | `hml-host`, the host | `hml-rescue.exe`, this crate's binary |
/// | the app | `resources/app` | `resources\app` |
#[derive(Clone, Debug)]
pub struct App {
    folder: PathBuf,
    /// `hml`.
    program: String,
}

impl App {
    /// The app this process belongs to: it runs either of its programs.
    pub fn current() -> Option<App> {
        App::of(&std::env::current_exe().ok()?)
    }

    fn of(exe: &Path) -> Option<App> {
        let folder = exe.parent()?.to_path_buf();
        let name = exe.file_name()?.to_str()?;
        let name = name.strip_suffix(std::env::consts::EXE_SUFFIX).unwrap_or(name);
        let other = if cfg!(windows) { "-rescue" } else { "-host" };
        let app = App { folder, program: name.strip_suffix(other).unwrap_or(name).to_owned() };
        app.folder().join("package.json").is_file().then_some(app)
    }

    /// `resources/app`.
    pub fn folder(&self) -> PathBuf {
        self.folder.join("resources").join("app")
    }

    fn program(&self, suffix: &str) -> PathBuf {
        self.folder.join(format!("{}{suffix}{}", self.program, std::env::consts::EXE_SUFFIX))
    }

    /// What the user starts.
    pub fn launcher(&self) -> PathBuf {
        self.program("")
    }

    pub fn host(&self) -> PathBuf {
        self.program(if cfg!(windows) { "" } else { "-host" })
    }

    pub fn rescue(&self) -> PathBuf {
        self.program(if cfg!(windows) { "-rescue" } else { "" })
    }

    /// `app.getName()`, which also names the app's folders.
    pub fn name(&self) -> String {
        app_name(&self.folder())
    }

    pub fn display_name(&self) -> String {
        display_name(&self.folder())
    }

    /// What tells this build of the app from another: its version, and the host's size and time.
    pub(crate) fn build(&self) -> String {
        let version = json(&self.folder().join("package.json"));
        let version = version.as_ref().and_then(|json| json.get("version")?.as_str()).unwrap_or_default();
        let file = std::fs::metadata(self.host()).ok();
        let size = file.as_ref().map_or(0, |file| file.len());
        let time = file.and_then(|file| file.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok());
        format!("{version} {size} {}", time.unwrap_or_default().as_secs())
    }

    /// What the app's updates come from. electron-builder writes it.
    pub(crate) fn update_config(&self) -> std::io::Result<String> {
        std::fs::read_to_string(self.folder.join("resources").join("app-update.yml"))
    }

    /// Where the user can download the app.
    pub fn release_page(&self) -> Option<String> {
        feed::release_page(&self.update_config().ok()?)
    }
}

fn json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// What `app.getName()` is until the app sets it: `productName`, else `name`, else `Electron`,
/// from the `package.json` in `app_dir`.
pub fn app_name(app_dir: &Path) -> String {
    let manifest = json(&app_dir.join("package.json"));
    let field = |key: &str| manifest.as_ref()?.get(key)?.as_str().map(str::to_owned);
    field("productName").or_else(|| field("name")).unwrap_or_else(|| "Electron".into())
}

/// The name to call the packaged app in `app_dir` by in messages to the user: the one karui-pack
/// put in `resources/karui-app.json`, else `app.getName()`'s. The manifest alone won't do, as its
/// name is also the data folder's and may not be what users know the app as.
pub fn display_name(app_dir: &Path) -> String {
    let packed = || {
        let json = json(&app_dir.parent()?.join("karui-app.json"))?;
        json.get("name")?.as_str().filter(|name| !name.is_empty()).map(str::to_owned)
    };
    packed().unwrap_or_else(|| app_name(app_dir))
}

pub fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from).unwrap_or_default()
}

/// `$XDG_CONFIG_HOME` or `~/.config` on Linux; `%APPDATA%` on Windows; Library/Application Support
/// on macOS.
pub fn app_data() -> PathBuf {
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join("AppData").join("Roaming"));
    }
    if cfg!(target_os = "macos") {
        return home().join("Library").join("Application Support");
    }
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if Path::new(&dir).is_absolute() => PathBuf::from(dir),
        _ => home().join(".config"),
    }
}

/// What `app.getPath('userData')` is until the app sets it: the app data folder, then its name.
pub fn default_user_data_dir(app_dir: &Path) -> PathBuf {
    app_data().join(app_name(app_dir))
}

/// `$XDG_CACHE_HOME`, or `~/.cache` when unset, empty or relative (the spec says to ignore it);
/// `%LOCALAPPDATA%` on Windows.
pub fn cache_root() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|dir| dir.is_absolute());
    }
    match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) if Path::new(&dir).is_absolute() => Some(PathBuf::from(dir)),
        _ => std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commands_and_headless_runs_have_no_window() {
        assert!(is_windowless(&["--no-sandbox", "--cli", "games"]));
        assert!(is_windowless(&["--headless"]));
        assert!(!is_windowless(&["nxm://x?--cli", "--client"]));
        assert!(!is_windowless::<&str>(&[]));
    }

    #[test]
    fn either_program_finds_the_app() {
        let dir = std::env::temp_dir().join(format!("karui-rescue-app-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("resources/app")).unwrap();
        std::fs::write(dir.join("resources/app/package.json"), r#"{"name":"hml"}"#).unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let other = if cfg!(windows) { "hml-rescue" } else { "hml-host" };
        for exe in ["hml", other] {
            let app = App::of(&dir.join(format!("{exe}{suffix}"))).unwrap();
            assert_eq!(app.launcher(), dir.join(format!("hml{suffix}")));
            let (host, rescue) = if cfg!(windows) { ("hml", other) } else { (other, "hml") };
            assert_eq!(app.host(), dir.join(format!("{host}{suffix}")));
            assert_eq!(app.rescue(), dir.join(format!("{rescue}{suffix}")));
            assert_eq!(app.name(), "hml");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(App::of(&dir.join("hml")).is_none());
    }
}
