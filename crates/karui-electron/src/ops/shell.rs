//! `shellOpen(target)` and `shellShow(path)`: hand a URL or path to the desktop.

use std::path::Path;
use std::process::{Command, Stdio};

use karui_js::{OpError, OpRegistry, OpState, OpValue};

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("shellOpen", shell_open);
    registry.sync("shellShow", shell_show);
}

fn argument(args: &[OpValue]) -> String {
    match args.first() {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// No stdio, and no GPU pin in the environment: browsers and file managers started from here
/// must not inherit the host's `VK_LOADER_DRIVERS_SELECT`.
fn prepare(command: &mut Command, get: &dyn Fn(&str) -> Option<String>) {
    karui_js::scrub_gpu_pin(command, get);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
}

/// Starts `command` detached from the app (its output is discarded, and it is reaped on its own
/// thread). `Ok` means it started, not that it succeeded.
fn launch(command: Command) -> Result<(), String> {
    // Tests set this so that nothing reaches the user's browser or file manager.
    #[cfg(any(test, feature = "test-support"))]
    if std::env::var_os(NO_OPENERS_ENV).is_some() {
        record(&command);
        return Ok(());
    }
    spawn(command)
}

/// With `test-support`, set: openers are printed and not started.
#[cfg(any(test, feature = "test-support"))]
pub const NO_OPENERS_ENV: &str = "KARUI_TEST_NO_OPENERS";

#[cfg(any(test, feature = "test-support"))]
static BLOCKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(any(test, feature = "test-support"))]
fn record(command: &Command) {
    let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
    let call = format!("{} {}", command.get_program().to_string_lossy(), args.join(" "));
    eprintln!("karui-test: blocked opener {call}");
    BLOCKED.lock().unwrap().push(call);
}

/// The openers kept from starting by [`NO_OPENERS_ENV`], as "program arguments", oldest first.
#[cfg(any(test, feature = "test-support"))]
pub fn blocked_openers() -> Vec<String> {
    BLOCKED.lock().unwrap().clone()
}

fn spawn(mut command: Command) -> Result<(), String> {
    prepare(&mut command, &|k| std::env::var(k).ok());
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(err) => Err(format!(
            "{}: {err}",
            command.get_program().to_string_lossy()
        )),
    }
}

fn opener(target: &str) -> Command {
    if cfg!(windows) {
        // What ShellExecute does for a URL or a path, with no shell to quote for.
        let mut command = Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", target]);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(target);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(target);
        command
    }
}

/// Whether a clicked link may be handed to the desktop: only `http:`, `https:` and `mailto:`
/// (the same allow-list as `shell.openExternal`).
pub fn is_openable(url: &str) -> bool {
    let Some((scheme, rest)) = url.trim().split_once(':') else { return false };
    let scheme = scheme.to_ascii_lowercase();
    !rest.is_empty() && matches!(scheme.as_str(), "http" | "https" | "mailto")
}

/// Opens `url` with the desktop's default application, as `shell.openExternal` does. Errors for a
/// scheme that is not http, https or mailto, or when the opener cannot start.
pub fn open_external(url: &str) -> Result<(), String> {
    if !is_openable(url) {
        return Err(format!("not an http, https or mailto link: {url}"));
    }
    launch(opener(url.trim()))
}

/// `shellOpen(target)`: opens a URL or a file with the default application. Returns `''` or the
/// reason it could not start.
fn shell_open(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let target = argument(&args);
    Ok(OpValue::String(
        launch(opener(&target)).err().unwrap_or_default(),
    ))
}

/// `shellShow(path)`: shows a file in its folder.
fn shell_show(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let path = argument(&args);
    let command = if cfg!(windows) {
        let mut command = Command::new("explorer");
        command.arg(format!("/select,{path}"));
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.args(["-R", &path]);
        command
    } else {
        let folder = Path::new(&path)
            .parent()
            .map_or_else(|| path.clone(), |p| p.to_string_lossy().into_owned());
        opener(&folder)
    };
    Ok(OpValue::String(launch(command).err().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_are_openable() {
        for url in ["https://a.test/x", "http://a.test", "mailto:a@b.test", " HTTPS://A.TEST "] {
            assert!(is_openable(url), "{url}");
        }
        for url in ["file:///etc/passwd", "javascript:alert(1)", "ftp://a.test", "/bin/sh", "https:", "-n", ""] {
            assert!(!is_openable(url), "{url}");
        }
        assert!(open_external("file:///etc/passwd").is_err());
    }

    #[test]
    fn with_the_test_switch_nothing_is_started() {
        // No other test here reads or sets the variable's value.
        let missing = || Command::new("/nonexistent/karui-opener");
        assert!(launch(missing()).is_err());
        unsafe { std::env::set_var(NO_OPENERS_ENV, "1") };
        let result = launch(missing());
        unsafe { std::env::remove_var(NO_OPENERS_ENV) };
        assert_eq!(result, Ok(()));
        assert!(blocked_openers().iter().any(|o| o.starts_with("/nonexistent/karui-opener")), "{:?}", blocked_openers());
    }

    #[test]
    fn opened_programs_do_not_get_the_gpu_pin() {
        let host = |k: &str| (k == "KARUI_GPU_PINNED").then(|| "1".to_owned());
        let mut command = Command::new("xdg-open");
        prepare(&mut command, &host);
        let removed: Vec<_> = command
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for name in ["VK_LOADER_DRIVERS_SELECT", "KARUI_GPU_PINNED", "GPUI_ADAPTER_HINT_FILE"] {
            assert!(removed.iter().any(|r| r == name), "{name} not removed: {removed:?}");
        }
    }
}
