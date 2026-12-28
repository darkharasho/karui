//! An updated app is started while the old one is still closing, and both use one data folder.
//! The app is a copy of `karui` with `resources/app` beside it, run with `--headless`; the old
//! one is the same, or a stand-in for Electron. HOME and the XDG directories are temp ones.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::time::{Duration, Instant};

use karui_host::handoff::{Handoff, electron_holder, wait_for_old_app};

/// No wait is meant to last this long.
const TIMEOUT: Duration = Duration::from_secs(60);
/// How long an old app lives on, for a new one that does not wait to show itself.
const LINGER: Duration = Duration::from_millis(1500);
const STAND_IN: &str = "KARUI_TEST_STAND_IN";

/// Does what HML does: takes the lock or quits. With it, writes a line saying whether the
/// processes in `OLD_PIDS` still run.
const MAIN: &str = r#"
const { app } = require('electron');
const fs = require('fs');
const runs = (pid) => {
  try {
    return !/\) [ZX] /.test(fs.readFileSync(`/proc/${pid}/stat`, 'latin1'));
  } catch {
    return false;
  }
};
if (app.requestSingleInstanceLock()) {
  const old = fs.readFileSync(process.env.OLD_PIDS, 'utf8').split('\n').filter(Boolean).some(runs);
  fs.appendFileSync(process.env.RUNS, `old=${old} variable=${process.env.APPIMAGE_SILENT_INSTALL}\n`);
}
app.exit(0);
"#;
/// The line of an app that ran once the old one had ended.
const RAN_AFTER: &str = "old=false variable=undefined\n";

/// An old KarUI app that installs an update as electron-updater does, and then takes its time.
const UPDATING_MAIN: &str = r#"
const { app } = require('electron');
const { spawn } = require('child_process');
const fs = require('fs');
app.requestSingleInstanceLock();
fs.writeFileSync(process.env.OLD_PIDS, `${process.pid}\n`);
const env = { ...process.env, APPIMAGE_SILENT_INSTALL: 'true' };
spawn(process.env.NEW_APP, JSON.parse(process.env.NEW_ARGS), { stdio: 'ignore', env, detached: true }).unref();
setTimeout(() => app.quit(), Number(process.env.LINGER));
"#;

/// The same, but it does not quit before the program it started has ended.
const STUCK_MAIN: &str = r#"
const { app } = require('electron');
const { spawn } = require('child_process');
const fs = require('fs');
const env = { ...process.env, APPIMAGE_SILENT_INSTALL: 'true' };
const child = spawn(process.env.NEW_APP, [], { stdio: ['ignore', 'ignore', 'inherit'], env, detached: true });
child.on('exit', (code) => {
  fs.appendFileSync(process.env.RUNS, `ended with ${code}\n`);
  app.exit(0);
});
"#;

/// A temp folder with a home; removed when dropped.
struct Rig {
    root: PathBuf,
}

impl Rig {
    fn new(test: &str) -> Rig {
        let root = std::env::temp_dir().join(format!("karui-handoff-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["config/fixture", "data", "cache", "run", "bin"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("old-pids"), "").unwrap();
        std::fs::write(root.join("runs"), "").unwrap();
        Rig { root }
    }

    fn user_data(&self) -> PathBuf {
        self.root.join("config/fixture")
    }

    /// Installs the app in a folder of its own, as each AppImage is mounted in one.
    fn install(&self, folder: &str, main: &str) -> PathBuf {
        let app = self.root.join(folder).join("resources/app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("package.json"), r#"{"name":"fixture","version":"1.0.0","main":"main.js"}"#).unwrap();
        std::fs::write(app.join("main.js"), main).unwrap();
        let exe = self.root.join(folder).join("fixture");
        // By another process: one started by another test meanwhile would inherit the open file,
        // and running it would fail with "text file busy".
        assert!(Command::new("cp").arg(env!("CARGO_BIN_EXE_karui")).arg(&exe).status().unwrap().success());
        exe
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(&self.root)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            // Never the owner's session bus or display.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("OLD_PIDS", self.root.join("old-pids"))
            .env("RUNS", self.root.join("runs"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in ["DISPLAY", "WAYLAND_DISPLAY", "APPIMAGE", "APPDIR", "KARUI_LAUNCHER", "APPIMAGE_SILENT_INSTALL"] {
            command.env_remove(name);
        }
        command
    }

    fn updated(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = self.command(program, args);
        // A slow computer may take longer than the real limit to get through a test.
        command.env("APPIMAGE_SILENT_INSTALL", "true").env("KARUI_TEST_HANDOFF_MS", TIMEOUT.as_millis().to_string());
        command
    }

    fn runs(&self) -> String {
        std::fs::read_to_string(self.root.join("runs")).unwrap()
    }

    fn wait_for_a_run(&self) -> String {
        let deadline = Instant::now() + TIMEOUT;
        while !self.runs().ends_with('\n') {
            assert!(Instant::now() < deadline, "the new app never ran");
            std::thread::sleep(Duration::from_millis(20));
        }
        self.runs()
    }

    /// What the dialog program was told, one argument to a line, once it was started.
    fn stub_dialog(&self) -> PathBuf {
        let told = self.root.join("told");
        let stub = self.root.join("bin/kdialog");
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\n", told.display());
        std::fs::write(&stub, script).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        told
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn finish(mut child: Child) -> Output {
    let deadline = Instant::now() + TIMEOUT;
    // The output is a few lines, far less than a pipe holds.
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("still running after {TIMEOUT:?}: {:?}", child.wait_with_output());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// A process that holds the data folder as Electron does, until its input ends.
struct OldApp {
    child: Child,
    input: Option<ChildStdin>,
}

impl OldApp {
    fn start(rig: &Rig) -> OldApp {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["stand_in_for_electron", "--exact", "--nocapture"])
            .env(STAND_IN, &rig.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap().ends_with("holding")), "the stand-in did not start");
        std::fs::write(rig.root.join("old-pids"), format!("{}\n", child.id())).unwrap();
        let input = child.stdin.take();
        OldApp { child, input }
    }

    fn quit(&mut self) {
        self.input = None;
    }

    fn has_ended(&mut self) -> bool {
        self.child.try_wait().unwrap().is_some()
    }
}

impl Drop for OldApp {
    fn drop(&mut self) {
        self.quit();
        let _ = self.child.wait();
    }
}

fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap().trim().to_owned()
}

/// Not a test: what [`OldApp`] runs. Electron 44.8's three links are made in this order, and the
/// socket is in a temp folder with a random name.
#[test]
fn stand_in_for_electron() {
    let Some(root) = std::env::var_os(STAND_IN).map(PathBuf::from) else { return };
    let (user_data, scoped) = (root.join("config/fixture"), root.join("scoped dir"));
    std::fs::create_dir_all(&scoped).unwrap();
    symlink(format!("{}-{}", host_name(), std::process::id()), user_data.join("SingletonLock")).unwrap();
    symlink(scoped.join("SingletonSocket"), user_data.join("SingletonSocket")).unwrap();
    let _listener = UnixListener::bind(scoped.join("SingletonSocket")).unwrap();
    println!("holding");
    let _ = std::io::stdin().read_line(&mut String::new());
    // Before the test harness prints more: nobody reads it.
    std::process::exit(0);
}

#[test]
fn a_live_electron_lock_is_waited_for() {
    let rig = Rig::new("live");
    let mut old = OldApp::start(&rig);
    assert_eq!(electron_holder(&rig.user_data()), Some(old.child.id()));
    let mut input = old.input.take();
    let quitting = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        input.take();
    });
    assert_eq!(wait_for_old_app(&rig.user_data(), TIMEOUT), Handoff::Clear);
    // Its parent has not asked about it yet, so a zombie counts as ended.
    assert!(old.has_ended());
    quitting.join().unwrap();
}

/// A laptop's host name can change with the network.
#[test]
fn a_host_name_that_changed_does_not_hide_a_live_lock() {
    let rig = Rig::new("renamed");
    let old = OldApp::start(&rig);
    let lock = rig.user_data().join("SingletonLock");
    std::fs::remove_file(&lock).unwrap();
    symlink(format!("some-other-host-{}", old.child.id()), &lock).unwrap();
    assert_eq!(electron_holder(&rig.user_data()), Some(old.child.id()));
}

#[test]
fn a_stale_lock_does_not_wait() {
    let rig = Rig::new("stale");
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let (host, live) = (host_name(), std::process::id());
    // Left behind by an app that was killed: nothing listens there any more.
    let socket = rig.root.join("SingletonSocket");
    drop(UnixListener::bind(&socket).unwrap());
    symlink(&socket, rig.user_data().join("SingletonSocket")).unwrap();
    // Somebody else's, in the process whose number is in the lock.
    let _other = UnixListener::bind(rig.root.join("other")).unwrap();
    for (what, lock) in [
        ("no lock", None),
        ("a dead pid", Some(format!("{host}-{}", ended.id()))),
        ("another host", Some(format!("other-host-{live}"))),
        ("a reused pid", Some(format!("{host}-{live}"))),
        ("no pid", Some(host.clone())),
        ("nonsense", Some(format!("{host}-../self"))),
    ] {
        let link = rig.user_data().join("SingletonLock");
        let _ = std::fs::remove_file(&link);
        if let Some(lock) = lock {
            symlink(lock, &link).unwrap();
        }
        assert_eq!(electron_holder(&rig.user_data()), None, "{what}");
        // One quick try will do, as the computer may be busy.
        let quick = (0..20).any(|_| {
            let start = Instant::now();
            assert_eq!(wait_for_old_app(&rig.user_data(), TIMEOUT), Handoff::Clear, "{what}");
            start.elapsed() < Duration::from_millis(100)
        });
        assert!(quick, "{what}");
    }
}

#[test]
fn the_limit_ends_in_still_running() {
    let rig = Rig::new("limit");
    let old = OldApp::start(&rig);
    let pid = old.child.id();
    assert_eq!(wait_for_old_app(&rig.user_data(), Duration::from_millis(200)), Handoff::StillRunning { pid });

    // The app says so and does not run. A headless one shows no dialog.
    let app = rig.install("new", MAIN);
    // As karui-pack writes it. The data folder is still named after the manifest's name.
    std::fs::write(rig.root.join("new/resources/karui-app.json"), r#"{"name":"The Fixture"}"#).unwrap();
    let told = rig.stub_dialog();
    let path = format!("{}:{}", rig.root.join("bin").display(), std::env::var("PATH").unwrap());
    for headless in [true, false] {
        let args: &[&str] = if headless { &["--headless"] } else { &[] };
        let mut command = rig.updated(&app, args);
        // Before anything is drawn, so the display need not exist.
        command.env("DISPLAY", ":karui-none").env("PATH", &path).env("KARUI_TEST_HANDOFF_MS", "200");
        let out = finish(command.spawn().unwrap());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(4), "{stderr}");
        assert!(stderr.contains("The Fixture is still closing. Close it and start The Fixture again."), "{stderr}");
        assert_eq!(rig.runs(), "");
        if headless {
            assert!(!told.exists());
        }
    }
    let deadline = Instant::now() + TIMEOUT;
    while !told.exists() {
        assert!(Instant::now() < deadline, "no dialog was shown");
        std::thread::sleep(Duration::from_millis(20));
    }
    let told = std::fs::read_to_string(&told).unwrap();
    assert_eq!(told, "--title\nThe Fixture\n--error\nThe Fixture is still closing. Close it and start The Fixture again.\n");
}

#[test]
fn an_updated_launch_runs_no_app_code_before_the_old_app_exits() {
    let rig = Rig::new("updated");
    let app = rig.install("new", MAIN);
    let mut old = OldApp::start(&rig);
    let new = rig.updated(&app, &["--headless"]).spawn().unwrap();
    std::thread::sleep(LINGER);
    assert_eq!(rig.runs(), "");
    old.quit();
    let out = finish(new);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), RAN_AFTER);
}

/// Electron gives its lock up before it writes `Local State` for the last time. The process that
/// started the new app is then all there is to go by.
#[test]
fn an_updated_launch_waits_for_the_app_that_started_it_without_a_lock() {
    let rig = Rig::new("started-by");
    let app = rig.install("new", MAIN);
    let start = r#"echo $$ > "$OLD_PIDS"; APPIMAGE_SILENT_INSTALL=true "$0" --headless &"#;
    let linger = format!("sleep {}; exit 0", LINGER.as_secs_f32());
    let until_it_ran = r#"until [ -s "$RUNS" ]; do sleep 0.05; done"#;
    // Anything with the app's name, in a folder of its own, is the old app; a shell is not.
    std::fs::create_dir_all(rig.root.join("old")).unwrap();
    let old = rig.root.join("old/fixture");
    assert!(Command::new("cp").args(["-L", "/bin/sh"]).arg(&old).status().unwrap().success());
    for (starter, then, expected) in [
        (old.as_path(), linger.as_str(), RAN_AFTER),
        (Path::new("/bin/sh"), until_it_ran, "old=true variable=undefined\n"),
    ] {
        std::fs::write(rig.root.join("runs"), "").unwrap();
        let mut command = rig.command(starter, &["-c", &format!("{start} {then}")]);
        command.arg(&app).stdout(Stdio::null()).stderr(Stdio::null());
        assert!(finish(command.spawn().unwrap()).status.success());
        assert_eq!(rig.wait_for_a_run(), expected, "{starter:?}");
    }
}

#[test]
fn a_new_app_started_by_karui_waits_for_karui_to_exit() {
    let rig = Rig::new("from-karui");
    let old = rig.install("old", UPDATING_MAIN);
    let karui = rig.install("new", MAIN);
    // Electron does not wait by itself. Its path must reach the shell as it is.
    let electron = rig.root.join("new \"app's $(touch injected)\".AppImage");
    let script = "#!/bin/sh\nread -r old < \"$OLD_PIDS\"\nif kill -0 \"$old\" && ! grep -q '^State:.*Z' \"/proc/$old/status\"; then state=true; else state=false; fi\nprintf '%s\\n' \"old=$state $# $1\" >> \"$RUNS\"\n";
    std::fs::write(&electron, script).unwrap();
    std::fs::set_permissions(&electron, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (new, args, expected) in [(&electron, r#"["a b"]"#, "old=false 1 a b\n"), (&karui, r#"["--headless"]"#, RAN_AFTER)] {
        std::fs::write(rig.root.join("runs"), "").unwrap();
        let mut command = rig.command(&old, &["--headless"]);
        command.env("NEW_APP", new).env("NEW_ARGS", args).env("LINGER", LINGER.as_millis().to_string());
        command.env("KARUI_TEST_HANDOFF_MS", TIMEOUT.as_millis().to_string());
        // Until `finish` asks about it, the old app is a zombie, which must not count as running.
        let old = command.spawn().unwrap();
        assert_eq!(rig.wait_for_a_run(), expected, "{new:?}");
        let out = finish(old);
        assert!(out.status.success(), "{out:?}");
    }
    assert!(!rig.root.join("injected").exists());
}

/// A new Electron app would not wait, so it must not be started at all.
#[test]
fn a_new_app_is_not_started_while_karui_does_not_exit() {
    let rig = Rig::new("stuck");
    let old = rig.install("old", STUCK_MAIN);
    let new = rig.root.join("new.AppImage");
    std::fs::write(&new, "#!/bin/sh\necho started >> \"$RUNS\"\n").unwrap();
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = rig.command(&old, &["--headless"]);
    let out = finish(command.env("NEW_APP", &new).env("KARUI_TEST_HANDOFF_MS", "300").spawn().unwrap());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), "ended with 4\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr, format!("KarUI: the app is still running, so {} was not started\n", new.display()));
}

#[test]
fn a_link_or_cli_run_during_an_update_runs_no_second_app() {
    let rig = Rig::new("link");
    let app = rig.install("new", MAIN);
    let mut old = OldApp::start(&rig);
    let new = rig.updated(&app, &["--headless"]).spawn().unwrap();
    for args in [&["--headless", "nxm://game/mods/1"][..], &["--headless", "--cli", "games"]] {
        let out = finish(rig.command(&app, args).spawn().unwrap());
        assert!(out.status.success(), "{out:?}");
        assert_eq!(rig.runs(), "", "{args:?}");
    }
    old.quit();
    let out = finish(new);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), RAN_AFTER);
}
