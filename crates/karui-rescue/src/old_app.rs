//! The app that is still running, or still closing, while another one is about to start in its data
//! folder. Everything here only looks: nothing is ended or removed.

use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub use linux::{Holder, KARUI_FOLDER_PREFIX, LOCK, SOCKET, holder, is_karuis, lock_pid, starter};

const POLL: Duration = Duration::from_millis(20);

/// A process, and not a later one with the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Process {
    pub pid: u32,
    /// When it started, in the system's own units.
    started: u64,
}

impl Process {
    /// `None` when it has exited, or is one this user can't ask about.
    pub fn running(pid: u32) -> Option<Process> {
        Some(Process { pid, started: started(pid)? })
    }

    pub fn is_running(&self) -> bool {
        started(self.pid) == Some(self.started)
    }

    #[cfg(test)]
    pub(crate) fn ended(pid: u32) -> Process {
        // Every process started later than the computer.
        Process { pid, started: 0 }
    }
}

/// Waits, `limit` at most, until all of `processes` have exited. Returns one that has not.
pub fn wait_for_exit(processes: impl IntoIterator<Item = Process>, limit: Duration) -> Option<Process> {
    let deadline = Instant::now() + limit;
    for process in processes {
        while process.is_running() {
            if Instant::now() >= deadline {
                return Some(process);
            }
            std::thread::sleep(POLL);
        }
    }
    None
}

/// Whether the app runs in the data folder `user_data`, on either engine.
pub fn is_in_use(user_data: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    return holder(user_data).is_some();
    #[cfg(windows)]
    return karui_holder(user_data).is_some() || electron_has(user_data);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = user_data;
        false
    }
}

/// The KarUI that has its single-instance lock in `user_data`, if it runs. The file, which
/// karui-electron's `single_instance.rs` writes, ends with its process id and when it started.
#[cfg(windows)]
pub fn karui_holder(user_data: &std::path::Path) -> Option<Process> {
    let text = std::fs::read_to_string(user_data.join("KaruiSingleton")).ok()?;
    let [_port, _token, pid, started] = text.split_whitespace().collect::<Vec<_>>()[..] else { return None };
    let holder = Process { pid: pid.parse().ok()?, started: started.parse().ok()? };
    holder.is_running().then_some(holder)
}

/// Whether the app runs on Electron in `user_data`. Chromium keeps `lockfile` there open and
/// lets nobody else write to it; Windows closes it with the process, however that ends.
#[cfg(windows)]
pub fn electron_has(user_data: &std::path::Path) -> bool {
    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    let opened = std::fs::OpenOptions::new().write(true).open(user_data.join("lockfile"));
    opened.is_err_and(|err| err.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32))
}

#[cfg(target_os = "linux")]
fn started(pid: u32) -> Option<u64> {
    linux::stat(pid).map(|stat| stat.started)
}

#[cfg(windows)]
fn started(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: plain calls; the handle is checked, used and closed here, and the four times are
    // valid to write to.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        let known = GetProcessTimes(process, created, exited, kernel, user) != 0;
        // An exited process can still be opened while somebody has a handle to it.
        let runs = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        (known && runs).then_some((u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime))
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn started(_pid: u32) -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::OsStr;
    use std::io::ErrorKind;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use super::Process;

    /// Chromium's single-instance lock, which KarUI has too (karui-electron's `chromium.rs`).
    pub const LOCK: &str = "SingletonLock";
    pub const SOCKET: &str = "SingletonSocket";
    /// Starts the name of KarUI's temp folder. Chromium's have other names, which tells the two apart.
    pub const KARUI_FOLDER_PREFIX: &str = "karui-singleton-";

    /// The process that has Chromium's lock in a folder.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Holder {
        pub pid: u32,
        pub is_karui: bool,
        /// It was seen with the socket. Otherwise its open files may not be looked at, and it may be
        /// another program: good enough to wait for, never to end.
        pub is_seen: bool,
    }

    /// The process that has Chromium's lock in `user_data`, if it runs.
    ///
    /// `SingletonLock` stays behind when the app is killed; by then the number may be another
    /// process's. Chromium asks whether it can connect. This asks whether that process has the socket
    /// that `SingletonSocket`, made and removed with the lock, points to: that path is random, so no
    /// other process can have it, and unlike the host name it does not change while the app runs.
    pub fn holder(user_data: &Path) -> Option<Holder> {
        let pid = lock_pid(&std::fs::read_link(user_data.join(LOCK)).ok()?)?;
        let socket = std::fs::read_link(user_data.join(SOCKET)).ok()?;
        // `<address>: <count> <protocol> <flags> <type> <state> <inode> <path>`. Reading it, unlike
        // connecting, can't block on an app that hangs.
        let sockets = std::fs::read("/proc/net/unix").ok()?;
        let sockets = String::from_utf8_lossy(&sockets);
        let suffix = format!(" {}", socket.to_string_lossy());
        let inodes: Vec<String> = sockets
            .lines()
            .filter_map(|line| line.strip_suffix(&suffix)?.split_whitespace().nth(6))
            .map(|inode| format!("socket:[{inode}]"))
            .collect();
        let is_seen = match std::fs::read_dir(format!("/proc/{pid}/fd")) {
            Ok(open) => {
                let mut targets = open.flatten().filter_map(|file| std::fs::read_link(file.path()).ok());
                if !targets.any(|to| inodes.iter().any(|inode| to.as_os_str() == inode.as_str())) {
                    return None;
                }
                true
            }
            // It runs but may not be looked at. Somebody has the socket, so assume it does.
            Err(err) if err.kind() == ErrorKind::PermissionDenied && !inodes.is_empty() => false,
            Err(_) => return None,
        };
        let is_karui = socket.parent().is_some_and(is_karuis);
        Some(Holder { pid, is_karui, is_seen })
    }

    pub fn is_karuis(folder: &Path) -> bool {
        folder.file_name().is_some_and(|name| name.as_bytes().starts_with(KARUI_FOLDER_PREFIX.as_bytes()))
    }

    pub fn lock_pid(target: &Path) -> Option<u32> {
        target.to_str()?.rsplit_once('-')?.1.parse().ok()
    }

    /// The old app, if it started this process and has not exited. electron-updater starts the
    /// AppImage itself, and its runtime and `AppRun` become this process or stay as its parents, so
    /// the old app is an ancestor. It is told by its executable's name, one of `names`, as Chromium
    /// does, since the folder is another mount each time. This app's own launcher may be an ancestor
    /// with that name too, but is in this app's folder.
    pub fn starter(names: &[&OsStr]) -> Option<Process> {
        let own = std::env::current_exe().ok()?;
        let mut pid = std::process::id();
        loop {
            pid = stat(pid)?.parent;
            let exe = executable(pid)?;
            if exe.parent() != own.parent() && exe.file_name().is_some_and(|name| names.contains(&name)) {
                return Process::running(pid);
            }
        }
    }

    /// `None` for a process that is gone or another user's, as the topmost ones are.
    fn executable(pid: u32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    pub struct Stat {
        pub parent: u32,
        /// In clock ticks since the computer started.
        pub started: u64,
    }

    /// `None` once the process has exited, though its parent may not have asked about it yet.
    pub fn stat(pid: u32) -> Option<Stat> {
        let text = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
        let text = String::from_utf8_lossy(&text);
        // `<pid> (<name>) <state> <parent> …`: the name can have spaces and brackets in it.
        let fields: Vec<&str> = text.rsplit_once(')')?.1.split_whitespace().collect();
        if matches!(*fields.first()?, "Z" | "X") {
            return None;
        }
        Some(Stat { parent: fields.get(1)?.parse().ok()?, started: fields.get(19)?.parse().ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_not_a_later_one_with_its_number() {
        let own = Process::running(std::process::id()).unwrap();
        assert!(own.is_running());
        assert!(!Process::ended(own.pid).is_running());
        let limit = Duration::from_millis(50);
        assert_eq!(wait_for_exit([Process::ended(own.pid)], limit), None);
        assert_eq!(wait_for_exit([own], limit), Some(own));
    }

    #[test]
    fn a_wait_ends_with_the_process() {
        // Ends when its input does.
        let program = if cfg!(windows) { "sort" } else { "cat" };
        let mut child = std::process::Command::new(program)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let process = Process::running(child.id()).unwrap();
        assert!(process.is_running());
        drop(child.stdin.take());
        assert_eq!(wait_for_exit([process], Duration::from_secs(60)), None);
        child.wait().unwrap();
    }
}
