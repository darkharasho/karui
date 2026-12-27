//! The waiting half of `app.relaunch()`. The app starts its own executable again, with
//! [`PARENT_ENV`] naming the app's process and the command to run as arguments; that process
//! waits until the app has exited and then runs the command. Electron does the same.

use std::process::{exit, Command};

pub(crate) const PARENT_ENV: &str = "KARUI_RELAUNCH_AFTER";

/// If this process is such a waiting one, waits, runs the command and does not return. Call it
/// first thing in `main`.
pub fn run_if_waiting() {
    let Some(parent) = std::env::var(PARENT_ENV).ok().and_then(|pid| pid.parse().ok()) else {
        return;
    };
    wait_for_exit(parent);
    let mut args = std::env::args_os().skip(1);
    let program = args.next().unwrap_or_default();
    let mut command = Command::new(&program);
    command.args(args).env_remove(PARENT_ENV);
    let error = start(command);
    if let Some(error) = error {
        eprintln!("KarUI: could not start {}: {error}", program.display());
        exit(1);
    }
    exit(0);
}

/// Waits for `parent`, the process that started this one. Once it has exited this one has another
/// parent; its number alone could already be somebody else's.
#[cfg(unix)]
fn wait_for_exit(parent: u32) {
    while std::os::unix::process::parent_id() == parent {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Becomes the command.
#[cfg(unix)]
fn start(mut command: Command) -> Option<std::io::Error> {
    use std::os::unix::process::CommandExt;
    Some(command.exec())
}

#[cfg(windows)]
fn wait_for_exit(parent: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};
    // SAFETY: plain calls; the handle is checked, used and closed here.
    unsafe {
        // Null if it has exited already.
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, parent);
        if !process.is_null() {
            WaitForSingleObject(process, INFINITE);
            CloseHandle(process);
        }
    }
}

#[cfg(windows)]
fn start(mut command: Command) -> Option<std::io::Error> {
    command.spawn().err()
}
