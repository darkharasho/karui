//! `appInfo()`: what `app` needs to know about the app and the machine (paths, `package.json`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use karui_js::{OpError, OpRegistry, OpState, OpValue};
use serde_json::Value;

use crate::protocol::json_to_op;
use crate::AppSpec;

/// The app being run, kept in the op state.
pub(crate) struct AppInfo {
    pub(crate) spec: AppSpec,
    /// `package.json` when the app runs from a directory; `None` for a lone script.
    pub(crate) manifest: Option<Value>,
}

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("appInfo", app_info);
}

fn text(value: impl AsRef<Path>) -> OpValue {
    OpValue::String(value.as_ref().to_string_lossy().into_owned())
}

fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from).unwrap_or_default()
}

/// `$XDG_CONFIG_HOME` or `~/.config` on Linux; `%APPDATA%` on Windows; Library/Application Support
/// on macOS.
fn app_data() -> PathBuf {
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

/// What `app.getName()` is until the app sets it: `productName`, else `name`, else `Electron`,
/// from the `package.json` in `app_dir`.
pub fn app_name(app_dir: &Path) -> String {
    let manifest = std::fs::read_to_string(app_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let field = |key: &str| {
        manifest.as_ref().and_then(|m| m.get(key)).and_then(Value::as_str).map(str::to_owned)
    };
    field("productName").or_else(|| field("name")).unwrap_or_else(|| "Electron".into())
}

/// How long an updated app waits for the old one to exit, and the old one's shell before it gives
/// up starting the new one. Only a test build reads the variable.
pub fn update_wait_limit() -> Duration {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(ms) = std::env::var("KARUI_TEST_HANDOFF_MS").ok().and_then(|ms| ms.parse().ok()) {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(30)
}

/// What `app.getPath('userData')` is until the app sets it: the app data folder, then its name.
pub fn default_user_data_dir(app_dir: &Path) -> PathBuf {
    app_data().join(app_name(app_dir))
}

/// A user folder (`Desktop`, `Documents`, `Downloads`): from `user-dirs.dirs` on Linux, else under
/// the home folder.
fn user_dir(xdg_key: &str, fallback: &str) -> PathBuf {
    let home = home();
    if cfg!(target_os = "linux") {
        let config = match std::env::var_os("XDG_CONFIG_HOME") {
            Some(dir) if Path::new(&dir).is_absolute() => PathBuf::from(dir),
            _ => home.join(".config"),
        };
        if let Ok(file) = std::fs::read_to_string(config.join("user-dirs.dirs")) {
            for line in file.lines() {
                let Some(rest) = line.trim().strip_prefix(xdg_key) else {
                    continue;
                };
                let value = rest.trim_start_matches('=').trim().trim_matches('"');
                let value = value.replace("$HOME", &home.to_string_lossy());
                if Path::new(&value).is_absolute() {
                    return PathBuf::from(value);
                }
            }
        }
    }
    home.join(fallback)
}

/// The locale as a BCP 47 tag, from `LC_ALL`, `LC_MESSAGES` or `LANG` (`en_US.UTF-8` is `en-US`).
fn locale() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            let tag = value.split(['.', '@']).next().unwrap_or("");
            if !tag.is_empty() && tag != "C" && tag != "POSIX" {
                return tag.replace('_', "-");
            }
        }
    }
    "en-US".into()
}

/// The program that starts this app again, for `relaunch` and protocol commands. A packaged app
/// inside an AppImage runs from a mount that goes away with it, so there it is `$APPIMAGE`.
fn start_exe(spec: &AppSpec) -> PathBuf {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| cfg!(target_os = "linux") && spec.packaged && path.is_absolute() && path.is_file())
        .filter(|_| runs_from_appdir())
        .unwrap_or_else(|| spec.exec_path.clone())
}

/// Whether this executable is inside `$APPDIR`, the mounted AppImage. Whatever an AppImage starts
/// (a terminal, an editor) inherits its `APPIMAGE` and `APPDIR`, which then name another app.
fn runs_from_appdir() -> bool {
    let real = |path: PathBuf| path.canonicalize().ok();
    let exe = std::env::current_exe().ok().and_then(real);
    let appdir = std::env::var_os("APPDIR").map(PathBuf::from).and_then(real);
    // `Path::starts_with` compares whole components.
    matches!((exe, appdir), (Some(exe), Some(appdir)) if exe.starts_with(&appdir))
}

fn app_info(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(info) = state.extra::<AppInfo>() else {
        return Err(OpError::with_code(
            "ERR_KARUI_NO_APP",
            "no app is attached",
        ));
    };
    let field = |key: &str| {
        info.manifest
            .as_ref()
            .and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let name = field("productName")
        .or_else(|| field("name"))
        .unwrap_or_else(|| "Electron".into());
    let version = field("version").unwrap_or_else(|| crate::ELECTRON_VERSION.into());
    // Packaged, the app is `resources/app`; `exec_path` may be a launcher somewhere else.
    let resources = if info.spec.packaged {
        info.spec.app_dir.parent().map(Path::to_path_buf)
    } else {
        info.spec.exec_path.parent().map(|dir| dir.join("resources"))
    }
    .unwrap_or_default();
    let fields = vec![
        ("appDir", text(&info.spec.app_dir)),
        ("execPath", text(&info.spec.exec_path)),
        ("startExe", text(start_exe(&info.spec))),
        // What `relaunch` starts to wait for this process, and its own arguments.
        ("hostExe", text(std::env::current_exe().unwrap_or_default())),
        ("startArgs", OpValue::Array(std::env::args_os().skip(1).map(text).collect())),
        ("relaunchVariable", OpValue::String(crate::relaunch::PARENT_ENV.into())),
        ("resourcesPath", text(resources)),
        ("packaged", OpValue::Bool(info.spec.packaged)),
        ("isApp", OpValue::Bool(info.manifest.is_some())),
        (
            "manifest",
            info.manifest.as_ref().map_or(OpValue::Null, json_to_op),
        ),
        ("name", OpValue::String(name)),
        ("version", OpValue::String(version)),
        ("home", text(home())),
        ("appData", text(app_data())),
        ("temp", text(std::env::temp_dir())),
        ("desktop", text(user_dir("XDG_DESKTOP_DIR", "Desktop"))),
        (
            "documents",
            text(user_dir("XDG_DOCUMENTS_DIR", "Documents")),
        ),
        ("downloads", text(user_dir("XDG_DOWNLOAD_DIR", "Downloads"))),
        ("locale", OpValue::String(locale())),
        ("windows", OpValue::Bool(cfg!(windows))),
        ("updateWaitMs", OpValue::Number(update_wait_limit().as_millis() as f64)),
        (
            "karuiVersion",
            OpValue::String(env!("CARGO_PKG_VERSION").into()),
        ),
        (
            "electronVersion",
            OpValue::String(crate::ELECTRON_VERSION.into()),
        ),
    ];
    Ok(OpValue::Object(
        fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    ))
}
