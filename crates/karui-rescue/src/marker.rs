//! What earlier launches came to, in `<cache>/karui/<app>/launch.json`, and whose turn it is when
//! the user is asked about it. All of it only helps an app that can't start, so whatever goes wrong
//! here reads as "nothing known" and stops nothing.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::App;
use crate::old_app::Process;

/// Others have the file for less than a millisecond.
const PATIENCE: Duration = Duration::from_secs(1);
/// More launches at once than anyone makes.
const MAX_RUNNING: usize = 16;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Launches {
    /// The build that `failed` and `running` are about; another one starts afresh.
    build: String,
    /// Launches in a row that ended without drawing a frame or leaving cleanly.
    failed: u32,
    /// Launches that have done neither yet. One whose process is gone has failed.
    running: Vec<Process>,
    /// The build and system on which the host is known to load ([`record_loads`]).
    loads: String,
}

/// The state folder of one app.
struct Store(PathBuf);

impl Store {
    fn of(app: &str) -> Option<Store> {
        // A scoped name (`@scope/pkg`) is one folder, and none leads elsewhere.
        let folder: String = app.chars().map(|c| if c == '/' || c == '\\' || c == ':' { '-' } else { c }).collect();
        if folder.is_empty() || folder.chars().all(|c| c == '.') {
            return None;
        }
        Some(Store(crate::cache_root()?.join("karui").join(folder)))
    }

    fn turn(&self) -> PathBuf {
        self.0.join("rescue.lock")
    }

    fn read(&self) -> Launches {
        let text = std::fs::read_to_string(self.0.join("launch.json")).ok();
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// Changes the file, with no other process doing so meanwhile. `None`, and `change` may not have
    /// been called, when that is impossible.
    fn update<T>(&self, change: impl FnOnce(&mut Launches) -> T) -> Option<T> {
        std::fs::create_dir_all(&self.0).ok()?;
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(self.0.join("launch.lock")).ok()?;
        try_until(PATIENCE, || lock.try_lock()).ok()?;
        let mut launches = self.read();
        let result = change(&mut launches);
        // Readers see the old file or the new one. A full disk leaves the old one, whose count could
        // then never go back to 0, so that goes.
        let (file, new) = (self.0.join("launch.json"), self.0.join("launch.json.new"));
        let text = serde_json::to_string(&launches).ok()?;
        if std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &file)).is_err() {
            let _ = std::fs::remove_file(&new);
            let _ = std::fs::remove_file(&file);
        }
        Some(result)
    }
}

/// Calls `lock` until it succeeds. `WouldBlock` if somebody still has the lock at the end of
/// `patience`; any other error means there is no locking here.
fn try_until(patience: Duration, lock: impl Fn() -> Result<(), TryLockError>) -> Result<(), TryLockError> {
    let deadline = Instant::now() + patience;
    loop {
        match lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            result => return result,
        }
    }
}

/// This launch, on record until it has drawn or left. If its process ends without either, crashed
/// or killed, it has failed.
pub struct Marker {
    store: Option<Store>,
    launch: Option<Process>,
}

impl Marker {
    /// Records this launch of the app called `app` (`app.getName()`). Returns how many launches of
    /// the same build, just before this one, failed.
    pub fn begin(app: &str) -> (Marker, u32) {
        let build = App::current().map(|app| app.build()).unwrap_or_default();
        Marker::begin_as(Store::of(app), &build, Process::running(std::process::id()))
    }

    fn begin_as(store: Option<Store>, build: &str, launch: Option<Process>) -> (Marker, u32) {
        let marker = Marker { store, launch };
        let count = |launches: &mut Launches| {
            if launches.build != build {
                *launches = Launches { build: build.to_owned(), loads: std::mem::take(&mut launches.loads), ..Default::default() };
            }
            let known = launches.running.len();
            // A process that started over with `exec` is still the same launch.
            launches.running.retain(|process| Some(*process) == launch || process.is_running());
            launches.failed = launches.failed.saturating_add((known - launches.running.len()) as u32);
            launches.running.extend(launch.filter(|launch| !launches.running.contains(launch)));
            let extra = launches.running.len().saturating_sub(MAX_RUNNING);
            launches.running.drain(..extra);
            launches.failed
        };
        let failed = marker.store.as_ref().and_then(|store| store.update(count)).unwrap_or(0);
        (marker, failed)
    }

    fn end(&self, change: impl FnOnce(&mut Launches)) {
        let Some(store) = &self.store else { return };
        store.update(|launches| {
            launches.running.retain(|process| Some(*process) != self.launch);
            change(launches);
        });
    }

    /// The app has drawn a frame, so it works.
    pub fn drew(&self) {
        self.end(|launches| launches.failed = 0);
    }

    /// The app ended as it wanted to, or for a reason the user was told. This launch says nothing
    /// about the next one.
    pub fn left_cleanly(&self) {
        self.end(|_| {});
    }
}

/// Forgets the failed launches of the app called `app`.
pub fn forget(app: &str) {
    if let Some(store) = Store::of(app) {
        store.update(|launches| (launches.failed, launches.running) = (0, Vec::new()));
    }
}

/// Whether the host of `app` is known to load on this system.
pub fn loads(app: &App) -> bool {
    Store::of(&app.name()).is_some_and(|store| store.read().loads == build_and_system(app, Path::new("/etc")))
}

pub fn record_loads(app: &App) {
    if let Some(store) = Store::of(&app.name()) {
        store.update(|launches| launches.loads = build_and_system(app, Path::new("/etc")));
    }
}

/// With the system's release in it, as the home folder may be used on another one next time, and the
/// time of the loader's cache, which changes with the libraries.
fn build_and_system(app: &App, etc: &Path) -> String {
    let release = std::fs::read_to_string(etc.join("os-release")).unwrap_or_default();
    let id = |line: &&str| ["ID=", "VERSION_ID=", "BUILD_ID=", "OSTREE_VERSION="].iter().any(|key| line.starts_with(key));
    let system: Vec<&str> = release.lines().filter(id).collect();
    let changed = std::fs::metadata(etc.join("ld.so.cache")).and_then(|file| file.modified()).ok();
    let changed = changed.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    let changed = changed.map(|time| format!(" libraries={}", time.as_nanos())).unwrap_or_default();
    format!("{} {}{changed}", app.build(), system.join(" "))
}

/// The right to ask about an app and to replace it, which one process at a time has. It ends with
/// the process, or when dropped.
pub struct Turn(#[allow(dead_code, reason = "holds the lock")] Option<File>);

impl Turn {
    /// `None` if another process has it.
    pub fn take(app: &str) -> Option<Turn> {
        let Some(store) = Store::of(app) else { return Some(Turn(None)) };
        let _ = std::fs::create_dir_all(&store.0);
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(store.turn());
        let Ok(file) = file else { return Some(Turn(None)) };
        Turn::lock(file, PATIENCE)
    }

    fn lock(file: File, patience: Duration) -> Option<Turn> {
        // `is_taken` has it for a moment too.
        match try_until(patience, || file.try_lock()) {
            Ok(()) => Some(Turn(Some(file))),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Error(_)) => Some(Turn(None)),
        }
    }

    /// Whether a process has it now.
    pub fn is_taken(app: &str) -> bool {
        let file = Store::of(app).and_then(|store| File::open(store.turn()).ok());
        file.is_some_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("karui-marker-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        /// A launch whose process `launch` is.
        fn begin(&self, launch: Process) -> (Marker, u32) {
            self.begin_build("1", launch)
        }

        fn begin_build(&self, build: &str, launch: Process) -> (Marker, u32) {
            Marker::begin_as(Some(Store(self.0.clone())), build, Some(launch))
        }

        fn write(&self, text: &str) {
            std::fs::write(self.0.join("launch.json"), text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn own() -> Process {
        Process::running(std::process::id()).unwrap()
    }

    #[test]
    fn two_launches_that_never_draw_offer_on_the_third() {
        let folder = Folder::new("third");
        for (pid, failed) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
            assert_eq!(folder.begin(Process::ended(pid)).1, failed);
        }
    }

    #[test]
    fn a_drawn_frame_resets_the_count() {
        let folder = Folder::new("drawn");
        folder.begin(Process::ended(1));
        folder.begin(Process::ended(2)).0.drew();
        assert_eq!(folder.begin(Process::ended(3)).1, 0);
        assert_eq!(folder.begin(Process::ended(4)).1, 1);
    }

    #[test]
    fn a_second_instance_or_cli_run_changes_nothing() {
        let folder = Folder::new("clean");
        folder.begin(Process::ended(1));
        for pid in 2..5 {
            let (marker, failed) = folder.begin(Process::ended(pid));
            assert_eq!(failed, 1);
            marker.left_cleanly();
        }
        assert_eq!(folder.begin(Process::ended(5)).1, 1);
    }

    #[test]
    fn an_unreadable_marker_counts_as_zero() {
        let folder = Folder::new("unreadable");
        for text in ["", "{", r#"{"build":"1","failed":2"#, r#"{"build":"1","failed":-1}"#, "[]", "\0\0\0"] {
            folder.write(text);
            let (marker, failed) = folder.begin(Process::ended(1));
            assert_eq!(failed, 0, "{text:?}");
            marker.left_cleanly();
        }
        // It was mended.
        folder.begin(Process::ended(1));
        assert_eq!(folder.begin(Process::ended(2)).1, 1);
        // One that can't be is no reason not to start.
        std::fs::remove_file(folder.0.join("launch.json")).unwrap();
        std::fs::create_dir(folder.0.join("launch.json")).unwrap();
        assert_eq!(folder.begin(Process::ended(3)).1, 0);
        assert_eq!(Marker::begin_as(None, "1", None).1, 0);
    }

    #[test]
    fn a_launch_that_still_runs_has_not_failed() {
        let folder = Folder::new("runs");
        let (first, _) = folder.begin(own());
        for pid in 1..4 {
            let (second, failed) = folder.begin(Process::ended(pid));
            assert_eq!(failed, 0);
            second.left_cleanly();
        }
        // Its number is not enough: this is a later process with it.
        let (_, failed) = folder.begin(Process::ended(own().pid));
        assert_eq!(failed, 0);
        assert_eq!(folder.begin(Process::ended(9)).1, 1);
        first.drew();
        assert_eq!(folder.begin(own()).1, 1, "only the one that began after the frame");
    }

    #[test]
    fn a_process_that_starts_over_is_one_launch() {
        let folder = Folder::new("exec");
        for _ in 0..4 {
            assert_eq!(folder.begin(own()).1, 0);
        }
        folder.begin(own()).0.left_cleanly();
        assert_eq!(folder.begin(Process::ended(1)).1, 0);
    }

    #[test]
    fn another_build_starts_afresh() {
        let folder = Folder::new("build");
        folder.begin(Process::ended(1));
        folder.begin(Process::ended(2));
        assert_eq!(folder.begin_build("2", Process::ended(3)).1, 0);
        assert_eq!(folder.begin_build("2", Process::ended(4)).1, 1);
    }

    #[test]
    fn launches_at_the_same_time_are_all_counted() {
        let folder = Folder::new("together");
        std::thread::scope(|scope| {
            for pid in 1..=8 {
                let folder = &folder;
                scope.spawn(move || folder.begin(Process::ended(pid)));
            }
        });
        assert_eq!(folder.begin(Process::ended(9)).1, 8);
    }

    #[test]
    fn the_file_does_not_grow() {
        let folder = Folder::new("grow");
        let mut running = Vec::new();
        for pid in 0..200 {
            running.push(folder.begin(Process::ended(pid)));
        }
        let size = std::fs::metadata(folder.0.join("launch.json")).unwrap().len();
        assert!(size < 400, "{size}");
        let store = Store(folder.0.clone());
        store.update(|launches| launches.running = vec![own(); 100]).unwrap();
        folder.begin(Process::ended(1));
        assert!(store.read().running.len() <= MAX_RUNNING);
    }

    /// Whoever lets the lock go at the last moment must not leave two with a turn.
    #[test]
    fn a_turn_always_has_the_lock() {
        let folder = Folder::new("turn");
        let path = folder.0.join("rescue.lock");
        let open = || OpenOptions::new().create(true).truncate(false).write(true).open(&path).unwrap();
        let is_over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let other = open();
                while !is_over.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = other.lock();
                    let _ = other.unlock();
                }
            });
            let unlocked = (0..20_000).filter(|_| matches!(Turn::lock(open(), Duration::ZERO), Some(Turn(None)))).count();
            is_over.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(unlocked, 0);
        });
    }

    /// The loader's cache changes with every library that is installed or removed.
    #[test]
    fn a_change_to_the_systems_libraries_asks_the_host_again() {
        let folder = Folder::new("system");
        let app = App { folder: folder.0.clone(), program: "hml".into() };
        let system = || build_and_system(&app, &folder.0);
        std::fs::write(folder.0.join("os-release"), "NAME=x\nID=y\n").unwrap();
        let without_cache = system();
        assert_eq!(without_cache, system());
        let cache = File::create(folder.0.join("ld.so.cache")).unwrap();
        cache.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1000)).unwrap();
        let before = system();
        assert_eq!(before, system());
        assert_ne!(before, without_cache);
        // Less than a second later.
        cache.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(1_000_500)).unwrap();
        assert_ne!(before, system());
    }

    #[test]
    fn an_apps_folder_is_one_below_the_cache() {
        let name = |app: &str| Store::of(app).map(|store| store.0.file_name().unwrap().to_str().unwrap().to_owned());
        assert_eq!(name("hml").as_deref(), Some("hml"));
        assert_eq!(name("@scope/pkg").as_deref(), Some("@scope-pkg"));
        assert_eq!(name("../..").as_deref(), Some("..-.."));
        assert_eq!(name(".."), None);
        assert_eq!(name(""), None);
    }
}
