//! Linux: an updated app waits for the old one to exit. electron-updater starts the new AppImage
//! before the old app has quit, and Electron and KarUI have different single-instance locks, so
//! without this both would use the data folder, and the keys in it, at once.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub use karui_electron::electron_holder;

/// Exit code when the old app did not exit.
pub const EXIT_STILL_CLOSING: i32 = 4;

/// Set by electron-updater for the app it starts.
const UPDATED_ENV: &str = "APPIMAGE_SILENT_INSTALL";
const LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff {
    /// No old app is left.
    Clear,
    StillRunning { pid: u32 },
}

/// If electron-updater started this process, waits for the old app to exit. If it does not, says
/// so and ends this process. `app_dir` is the packaged app's.
///
/// # Safety
/// Calls `std::env::remove_var`: no other thread may exist yet, so call it early in `main`.
pub unsafe fn after_update(app_dir: &Path, headless: bool) {
    if std::env::var_os(UPDATED_ENV).is_none_or(|value| value != "true") {
        return;
    }
    // Else a KarUI started much later, from something this one started, would wait too.
    // SAFETY: the caller guarantees no other thread exists.
    unsafe { std::env::remove_var(UPDATED_ENV) };
    let user_data = karui_electron::default_user_data_dir(app_dir);
    if let Handoff::StillRunning { .. } = wait_for_old_app(&user_data, limit()) {
        let name = crate::packaged::display_name(app_dir);
        let message = format!("{name} is still closing. Close it and start {name} again.");
        eprintln!("{message}");
        if !headless {
            show_dialog(&name, &message);
        }
        crate::launch::exit_now(EXIT_STILL_CLOSING);
    }
}

fn limit() -> Duration {
    #[cfg(feature = "test-support")]
    if let Some(ms) = std::env::var("KARUI_TEST_HANDOFF_MS").ok().and_then(|ms| ms.parse().ok()) {
        return Duration::from_millis(ms);
    }
    LIMIT
}

/// Waits, `limit` at most, until the old app's process has exited: the one that has Electron's
/// lock in `user_data`, and the one that started this. Not until the lock is gone, as Electron
/// writes `Local State` once more after that; which is also why the lock alone won't do.
pub fn wait_for_old_app(user_data: &Path, limit: Duration) -> Handoff {
    let deadline = Instant::now() + limit;
    let old = [electron_holder(user_data), starter()];
    for process in old.into_iter().flatten().filter_map(Process::running) {
        while process.is_running() {
            if Instant::now() >= deadline {
                return Handoff::StillRunning { pid: process.pid };
            }
            std::thread::sleep(POLL);
        }
    }
    Handoff::Clear
}

/// The old app, if it started this process and has not exited. electron-updater starts the
/// AppImage itself, and its runtime and `AppRun` become this process or stay as its parents, so the
/// old app is an ancestor. It is told by its executable's name, as Chromium does, since the folder
/// is another mount each time. This app's own launcher may be an ancestor with that name too, but
/// is in this app's folder.
fn starter() -> Option<u32> {
    let own = std::env::current_exe().ok()?;
    let names = [own.file_name(), crate::packaged::launcher().and_then(Path::file_name)];
    let mut pid = std::process::id();
    loop {
        pid = stat(pid)?.parent;
        let exe = executable(pid)?;
        if exe.parent() != own.parent() && exe.file_name().is_some_and(|name| names.contains(&Some(name))) {
            return Some(pid);
        }
    }
}

/// `None` for a process that is gone or another user's, as the topmost ones are.
fn executable(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// A process, and not a later one with the same number.
struct Process {
    pid: u32,
    started: u64,
}

impl Process {
    fn running(pid: u32) -> Option<Process> {
        Some(Process { pid, started: stat(pid)?.started })
    }

    fn is_running(&self) -> bool {
        stat(self.pid).is_some_and(|now| now.started == self.started)
    }
}

struct Stat {
    parent: u32,
    /// In clock ticks since the computer started.
    started: u64,
}

/// `None` once the process has exited, though its parent may not have asked about it yet.
fn stat(pid: u32) -> Option<Stat> {
    let text = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let text = String::from_utf8_lossy(&text);
    // `<pid> (<name>) <state> <parent> …`: the name can have spaces and brackets in it.
    let fields: Vec<&str> = text.rsplit_once(')')?.1.split_whitespace().collect();
    if matches!(*fields.first()?, "Z" | "X") {
        return None;
    }
    Some(Stat { parent: fields.get(1)?.parse().ok()?, started: fields.get(19)?.parse().ok()? })
}

/// Shows `message` with whichever dialog program the desktop has, and does not wait for it: this
/// app has nothing left to do.
fn show_dialog(title: &str, message: &str) {
    let programs: [(&str, &[&str]); 3] = [
        ("kdialog", &["--title", title, "--error", message]),
        ("zenity", &["--error", "--no-markup", "--title", title, "--text", message]),
        ("xmessage", &["-center", message]),
    ];
    for (program, args) in programs {
        let mut command = Command::new(program);
        // `AppRun` points it into the AppImage, whose libraries are not meant for other programs.
        command.args(args).env_remove("LD_LIBRARY_PATH");
        if command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok() {
            return;
        }
    }
}
