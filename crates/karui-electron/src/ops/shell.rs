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

/// Starts `command` detached from the app (its output is discarded, and it is reaped on its own
/// thread). `Ok` means it started, not that it succeeded.
fn launch(mut command: Command) -> Result<(), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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
