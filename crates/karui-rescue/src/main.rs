//! `hml` on Linux, which starts `hml-host`, and `hml-rescue.exe` on Windows. Both offer the app's
//! Electron version when they are started as
//!
//! `--rescue <reason> [--after <process id>] [-- <the app's arguments>]`

// No console window on Windows; whoever starts it from one still gets its output.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::ffi::OsString;
use std::process::Command;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use karui_rescue::dialog::{self, Shown, Window};
use karui_rescue::install::{Progress, install_with};
use karui_rescue::old_app::{Process, is_in_use, wait_for_exit};
use karui_rescue::{App, Choice, EXIT_CANT_START, Reason, Target, Turn, default_user_data_dir, is_windowless, log, marker};

/// How long the app that is being replaced may take to exit.
const CLOSING: Duration = Duration::from_secs(30);

fn main() {
    let mut args = std::env::args_os();
    let _program = args.next();
    let args: Vec<OsString> = args.collect();
    let code = match args.first() {
        Some(first) if first == "--rescue" => rescue(&args[1..]),
        #[cfg(target_os = "linux")]
        _ => launcher::start(&args),
        #[cfg(not(target_os = "linux"))]
        _ => {
            log("usage: --rescue <reason> [--after <process id>] [-- <arguments>]");
            2
        }
    };
    std::process::exit(code);
}

/// `args`: what follows `--rescue`.
fn rescue(args: &[OsString]) -> i32 {
    let reason = args.first().and_then(|reason| Reason::from_arg(&reason.to_string_lossy()));
    let split = args.iter().position(|arg| arg == "--").unwrap_or(args.len());
    let app_args = args.get(split + 1..).unwrap_or_default();
    let mut own = args[..split].iter().skip_while(|arg| *arg != "--after");
    let after = own.nth(1).and_then(|pid| pid.to_str()?.parse().ok()).and_then(Process::running);
    let (Some(reason), Some(app)) = (reason, App::current()) else {
        log("--rescue needs a reason, and an app beside this program");
        return 2;
    };
    help(&app, &reason, app_args, after)
}

/// Asks the user what to do about an app that can't start, and does it. Returns the exit code when
/// this process has not become another. `after`: a process that is about to end.
fn help(app: &App, reason: &Reason, args: &[OsString], after: Option<Process>) -> i32 {
    if is_windowless(args) {
        dialog::report(reason);
        return EXIT_CANT_START;
    }
    let Some(turn) = Turn::take(&app.name()) else {
        dialog::report_busy(false);
        return EXIT_CANT_START;
    };
    // Before the question: an app that started this one is found through its parents, which are
    // forgotten when they end.
    let old = [after, starter(app)];
    match dialog::offer(reason) {
        Choice::Quit | Choice::NoDialog => return EXIT_CANT_START,
        Choice::TryAgain => {
            marker::forget(&app.name());
            drop(turn);
            // The same app in the same AppImage, which its environment tells it about.
            let mut launcher = Command::new(app.launcher());
            launcher.args(args).env_remove(dialog::ANSWER_ENV);
            return start(launcher, false);
        }
        Choice::InstallElectron => {}
    }
    let old: Vec<Process> = old.into_iter().flatten().collect();
    let target = match replace(app, old) {
        Ok(Some(target)) => target,
        // Cancelled.
        Ok(None) => return EXIT_CANT_START,
        Err(error) => {
            drop(turn);
            dialog::report_failure(&error);
            return EXIT_CANT_START;
        }
    };
    // So that a later KarUI version is given a chance.
    marker::forget(&app.name());
    drop(turn);
    match target {
        Target::AppImage(file) => {
            #[cfg(target_os = "linux")]
            let mut electron = dialog::outside(file);
            #[cfg(not(target_os = "linux"))]
            let mut electron = Command::new(file);
            electron.args(args);
            start(electron, true)
        }
        // The installer starts it.
        Target::Nsis => 0,
    }
}

/// Replaces the app with its Electron version, with a window that shows how far it is. `None` when
/// the user cancels.
fn replace(app: &App, old: Vec<Process>) -> Result<Option<Target>> {
    let target = Target::current().context("it can't be replaced")?;
    let mut window = Window::open();
    let progress = Progress::default();
    std::thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel();
        let (progress, target) = (&progress, &target);
        scope.spawn(move || {
            let _ = done.send(download(app, target, progress, old));
        });
        loop {
            let result = wait.recv_timeout(Duration::from_millis(100));
            match result {
                Ok(result) => return result,
                Err(RecvTimeoutError::Disconnected) => bail!("the installation ended unexpectedly"),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if window.show(progress.percent()) == Shown::Cancelled && progress.cancel() {
                // Not after the thread, which may be waiting for an answer that never comes.
                std::process::exit(EXIT_CANT_START);
            }
        }
    })?;
    Ok(Some(target))
}

fn download(app: &App, target: &Target, progress: &Progress, old: Vec<Process>) -> Result<()> {
    let config = std::fs::read_to_string(app.folder().with_file_name("app-update.yml")).context("reading app-update.yml")?;
    let release = karui_rescue::electron_release(&config)?;
    install_with(&release, target, progress, || wait_for_old_app(app, old))
}

/// The Electron version uses the same data folder, and the secrets in it can't be recovered: it must
/// not start beside another process of the app.
fn wait_for_old_app(app: &App, old: Vec<Process>) -> Result<()> {
    let running = old.into_iter().chain(holder(app));
    if wait_for_exit(running, CLOSING).is_some() || is_in_use(&default_user_data_dir(&app.folder())) {
        let name = app.display_name();
        bail!("{name} is still running. Close it and start {name} again");
    }
    Ok(())
}

/// The process that uses the app's data folder.
#[cfg(target_os = "linux")]
fn holder(app: &App) -> Option<Process> {
    let holder = karui_rescue::old_app::holder(&default_user_data_dir(&app.folder()))?;
    Process::running(holder.pid)
}

/// The app that started this one to update itself, if it still runs.
#[cfg(target_os = "linux")]
fn starter(app: &App) -> Option<Process> {
    let (launcher, host) = (app.launcher(), app.host());
    karui_rescue::old_app::starter(&[launcher.file_name()?, host.file_name()?])
}

#[cfg(windows)]
fn holder(app: &App) -> Option<Process> {
    karui_rescue::old_app::karui_holder(&default_user_data_dir(&app.folder()))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn holder(_: &App) -> Option<Process> {
    None
}

/// An installer, not the app, starts the new version there.
#[cfg(not(target_os = "linux"))]
fn starter(_: &App) -> Option<Process> {
    None
}

/// Becomes `program`, or, on Windows, starts it. Returns the exit code if there is still one to give.
/// `installed`: it is the Electron version, just put in place.
fn start(mut program: Command, installed: bool) -> i32 {
    #[cfg(unix)]
    let error = std::os::unix::process::CommandExt::exec(&mut program);
    #[cfg(not(unix))]
    let error = match program.spawn() {
        Ok(_) => return 0,
        Err(error) => error,
    };
    dialog::report_not_started(installed, &error);
    EXIT_CANT_START
}

#[cfg(target_os = "linux")]
mod launcher {
    use std::ffi::{CString, OsString};
    use std::io::{ErrorKind, Read};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::ExitStatusExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use karui_rescue::{App, Reason, Turn, dialog, is_windowless, log, marker};

    use super::EXIT_CANT_START;

    /// The host answers as soon as it is loaded.
    const LOADING: Duration = Duration::from_secs(5);

    /// Becomes the host. A host that can start is started whatever goes wrong before.
    pub fn start(args: &[OsString]) -> i32 {
        let Ok(exe) = std::env::current_exe() else {
            log("this program's own path can't be read");
            return EXIT_CANT_START;
        };
        let mut host = exe.clone().into_os_string();
        host.push("-host");
        let host = Path::new(&host);
        let found = std::panic::catch_unwind(|| {
            let app = App::current()?;
            if Turn::is_taken(&app.name()) {
                return Some(Err(Busy));
            }
            if marker::loads(&app) {
                return None;
            }
            match probe(host) {
                Probe::Loads => marker::record_loads(&app),
                Probe::Unknown => {}
                Probe::CannotLoad(detail) => return Some(Ok(detail)),
            }
            None
        });
        let detail = match found.unwrap_or(None) {
            Some(Err(Busy)) => {
                dialog::report_busy(is_windowless(args));
                return EXIT_CANT_START;
            }
            Some(Ok(detail)) => detail,
            None => become_host(host, &exe).to_string(),
        };
        let Some(app) = App::current() else {
            log(format_args!("{} can't be started: {detail}", host.display()));
            return EXIT_CANT_START;
        };
        super::help(&app, &Reason::CannotLoad(detail), args, None)
    }

    struct Busy;

    enum Probe {
        Loads,
        /// Why, as the system says it.
        CannotLoad(String),
        /// The question went wrong, not the host as far as is known.
        Unknown,
    }

    /// Whether the host can be loaded: the system's libraries may be older than it needs, and then
    /// none of its own code runs.
    fn probe(host: &Path) -> Probe {
        let mut command = Command::new(host);
        command.arg("--probe").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            // The file is there, so what is missing is the loader it names: another libc's.
            Err(err) if err.kind() == ErrorKind::NotFound && host.is_file() => {
                return Probe::CannotLoad("this system has no glibc".to_owned());
            }
            Err(_) => return Probe::Unknown,
        };
        let deadline = Instant::now() + LOADING;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Probe::Unknown;
                }
            }
        };
        let Ok(output) = child.wait_with_output() else { return Probe::Unknown };
        if status.success() {
            return if output.stdout.trim_ascii() == b"ok" { Probe::Loads } else { Probe::Unknown };
        }
        match status.signal() {
            // Somebody ended it.
            Some(libc::SIGKILL | libc::SIGTERM | libc::SIGINT | libc::SIGHUP) => Probe::Unknown,
            Some(signal) => Probe::CannotLoad(format!("signal {signal}")),
            None => {
                let mut text = String::new();
                let _ = output.stderr.as_slice().take(4096).read_to_string(&mut text);
                // `<program>: <library>: <problem>`: the path is a mount's, and says nothing.
                let line = text.lines().next().unwrap_or_default();
                let problem = line.strip_prefix(&format!("{}: ", host.display())).unwrap_or(line);
                Probe::CannotLoad(problem.to_owned())
            }
        }
    }

    /// Only returns if it fails. The process id, which Chromium's lock and an updating app rely on,
    /// stays the same, as do the arguments, open files and signal settings: `Command` would change
    /// the last.
    fn become_host(host: &Path, launcher: &Path) -> std::io::Error {
        // SAFETY: there is no other thread.
        unsafe { std::env::set_var("KARUI_LAUNCHER", launcher) };
        let c_string = |text: &std::ffi::OsStr| CString::new(text.as_bytes()).ok();
        let args: Option<Vec<CString>> = std::env::args_os().map(|arg| c_string(&arg)).collect();
        let (Some(host), Some(args)) = (c_string(host.as_os_str()), args) else {
            return ErrorKind::InvalidInput.into();
        };
        let mut argv: Vec<*const libc::c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        argv.push(std::ptr::null());
        // SAFETY: strings that end with a NUL, in a list that ends with a null pointer.
        unsafe { libc::execv(host.as_ptr(), argv.as_ptr()) };
        std::io::Error::last_os_error()
    }
}
