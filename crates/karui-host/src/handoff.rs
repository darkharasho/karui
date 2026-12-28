//! Linux: an updated app waits for the old one to exit. electron-updater starts the new AppImage
//! before the old app has quit. An old Electron gives its single-instance lock up before its last
//! writes, so without this both would use the data folder, and the keys in it, at once; and while
//! it still has the lock, the new app would only quit.

use std::path::Path;
use std::time::Duration;

use karui_rescue::old_app::{self, Process};

pub use karui_electron::electron_holder;

/// Exit code when the old app did not exit.
pub const EXIT_STILL_CLOSING: i32 = 4;

/// Set by electron-updater for the app it starts.
const UPDATED_ENV: &str = "APPIMAGE_SILENT_INSTALL";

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
    if let Handoff::StillRunning { .. } = wait_for_old_app(&user_data, karui_electron::update_wait_limit()) {
        let name = crate::packaged::display_name(app_dir);
        let message = format!("{name} is still closing. Close it and start {name} again.");
        karui_rescue::log(&message);
        if !headless {
            karui_rescue::dialog::tell(&name, &message);
        }
        crate::launch::exit_now(EXIT_STILL_CLOSING);
    }
}

/// Waits, `limit` at most, until the old app's process has exited: the one that has Electron's
/// lock in `user_data`, and the one that started this. Not until the lock is gone, as Electron
/// writes `Local State` once more after that; which is also why the lock alone won't do.
pub fn wait_for_old_app(user_data: &Path, limit: Duration) -> Handoff {
    let old = [electron_holder(user_data).and_then(Process::running), starter()];
    match old_app::wait_for_exit(old.into_iter().flatten(), limit) {
        Some(Process { pid, .. }) => Handoff::StillRunning { pid },
        None => Handoff::Clear,
    }
}

fn starter() -> Option<Process> {
    let own = std::env::current_exe().ok()?;
    let names: Vec<_> = [own.file_name(), crate::packaged::launcher().and_then(Path::file_name)].into_iter().flatten().collect();
    old_app::starter(&names)
}
