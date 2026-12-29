//! An updated app is started while the old one is still closing, and both use one data folder.
//! The app is a copy of `karui` with `resources/app` beside it, run with `--headless`; the old
//! one is the same, or a stand-in for Electron. HOME and the XDG directories are temp ones.
#![cfg(target_os = "linux")]

mod program;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::symlink;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::time::{Duration, Instant};

use karui_host::handoff::{Handoff, electron_holder, wait_for_old_app};
use karui_rescue::old_app::KARUI_FOLDER_PREFIX;

/// No wait is meant to last this long.
const TIMEOUT: Duration = Duration::from_secs(60);
/// How long an old app lives on, for a new one that does not wait to show itself.
const LINGER: Duration = Duration::from_millis(1500);
const STAND_IN: &str = "KARUI_TEST_STAND_IN";
/// The stand-in's temp folder. KarUI's own start with `karui-singleton-`.
const SCOPED: &str = "KARUI_TEST_SCOPED";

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

/// An old KarUI app that installs an update as electron-updater does, and quits when it is told.
const UPDATING_MAIN: &str = r#"
const { app } = require('electron');
const { spawn } = require('child_process');
const fs = require('fs');
app.requestSingleInstanceLock();
app.on('second-instance', () => {});
fs.writeFileSync(process.env.OLD_PIDS, `${process.pid}\n`);
const env = { ...process.env, APPIMAGE_SILENT_INSTALL: 'true' };
spawn(process.env.NEW_APP, JSON.parse(process.env.NEW_ARGS), { stdio: 'ignore', env, detached: true }).unref();
setInterval(() => fs.existsSync(process.env.QUIT) && app.quit(), 20);
"#;

/// Runs until a second instance says how to end: `quit` waits for the file `QUIT` once the app has
/// nothing left to do but write, `exit` waits for it and is over at once, `hang` never returns.
const RUNNING_MAIN: &str = r#"
const { app } = require('electron');
const fs = require('fs');
const log = (line) => fs.appendFileSync(process.env.RUNS, `${line}\n`);
const sleep = () => require('child_process').spawnSync('sleep', ['0.05']);
if (!app.requestSingleInstanceLock()) app.exit(1);
app.on('second-instance', (event, argv, cwd) => {
  log(JSON.stringify([argv, cwd]));
  if (argv.includes('hang')) for (;;) sleep();
  if (argv.includes('exit')) {
    while (!fs.existsSync(process.env.QUIT)) sleep();
    app.exit(0);
  }
  if (argv.includes('quit')) app.quit();
});
app.on('quit', () => {
  log('quitting');
  while (!fs.existsSync(process.env.QUIT)) sleep();
  log('last write');
});
setInterval(() => {}, 1000);
log('running');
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
        for dir in ["config/fixture", "data", "cache", "run", "bin", "tmp"] {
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
        program::copy_karui(&exe);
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
            .env("QUIT", self.root.join("quit"))
            .env("TMPDIR", self.root.join("tmp"))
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
        self.wait_for("\n")
    }

    /// Waits until the apps' lines end with `end`.
    fn wait_for(&self, end: &str) -> String {
        wait_until(end, || self.runs().ends_with(end));
        self.runs()
    }

    /// What Chromium's lock in the data folder consists of.
    fn links(&self) -> Vec<Option<PathBuf>> {
        let names = ["SingletonLock", "SingletonSocket", "SingletonCookie"];
        names.iter().map(|name| std::fs::read_link(self.user_data().join(name)).ok()).collect()
    }

    /// Starts an app with [`RUNNING_MAIN`] whose executable is called `name`.
    fn start_running(&self, name: &str) -> Running {
        std::fs::write(self.root.join("runs"), "").unwrap();
        let _ = std::fs::remove_file(self.root.join("quit"));
        let app = self.install("running", RUNNING_MAIN);
        let exe = app.with_file_name(name);
        std::fs::rename(app, &exe).unwrap();
        let child = Running::from(self.command(&exe, &["--headless"]).spawn().unwrap());
        self.wait_for("running\n");
        child
    }

    /// What the dialog program was told, one argument to a line, once it was started.
    fn stub_dialog(&self) -> PathBuf {
        let told = self.root.join("told");
        let stub = self.root.join("bin/kdialog");
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.part'\n/bin/mv '{0}.part' '{0}'\n", told.display());
        program::write_script(&stub, &script);
        told
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !is_so() {
        assert!(Instant::now() < deadline, "waited in vain for {what:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What a second Electron does first (`ProcessSingleton::NotifyOtherProcessWithTimeout`): looks at
/// the cookies, connects and sends its arguments. `None` when it can't, which makes it take the
/// data folder at once.
fn notify_as_electron(user_data: &Path, argv: &[&str]) -> Option<UnixStream> {
    let socket = std::fs::read_link(user_data.join("SingletonSocket")).ok()?;
    let cookie = std::fs::read_link(user_data.join("SingletonCookie")).ok()?;
    let is_right = || std::fs::read_link(socket.with_file_name("SingletonCookie")).is_ok_and(|other| other == cookie);
    if !is_right() {
        return None;
    }
    let mut stream = UnixStream::connect(&socket).ok()?;
    assert!(is_right());
    let mut message = format!("START\0/some where\0{}", argv.len());
    for arg in argv {
        message.push('\0');
        message.push_str(arg);
    }
    stream.write_all(message.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    Some(stream)
}

/// Electron reads until the end. An end without an answer makes it kill the app.
fn answer(mut stream: UnixStream) -> String {
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// An app that is killed if the test ends before [`finish`] has it.
struct Running(Option<Child>);

impl From<Child> for Running {
    fn from(child: Child) -> Running {
        Running(Some(child))
    }
}

impl Running {
    fn child(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn finish(child: impl Into<Running>) -> Output {
    let mut child = child.into().0.take().unwrap();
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
        OldApp::with_folder(rig, "scoped dir")
    }

    fn with_folder(rig: &Rig, scoped: &str) -> OldApp {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["stand_in_for_electron", "--exact", "--nocapture"])
            .env(STAND_IN, &rig.root)
            .env(SCOPED, scoped)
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
    let (user_data, scoped) = (root.join("config/fixture"), root.join(std::env::var(SCOPED).unwrap()));
    std::fs::create_dir_all(&scoped).unwrap();
    symlink(format!("{}-{}", host_name(), std::process::id()), user_data.join("SingletonLock")).unwrap();
    symlink(scoped.join("SingletonSocket"), user_data.join("SingletonSocket")).unwrap();
    let _listener = UnixListener::bind(scoped.join("SingletonSocket")).unwrap();
    // No other process, not even this user's, may look at its open files then.
    if scoped.to_string_lossy().ends_with("unreadable") {
        // SAFETY: no pointers.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    }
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
fn a_lock_whose_process_can_t_be_looked_at_counts() {
    let rig = Rig::new("unreadable");
    let old = OldApp::with_folder(&rig, "unreadable");
    let pid = old.child.id();
    assert!(std::fs::read_dir(format!("/proc/{pid}/fd")).is_err(), "this test runs as root");
    assert_eq!(electron_holder(&rig.user_data()), Some(pid));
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
    let new = Running::from(rig.updated(&app, &["--headless"]).spawn().unwrap());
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

/// Whether a shell that `pid` started is there to start `new`.
fn is_waited_for(pid: u32, new: &Path) -> bool {
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    let others = std::fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten();
    let others = others.filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok());
    others.chain([children]).any(|children| {
        children.split_whitespace().any(|child| {
            let command = std::fs::read(format!("/proc/{child}/cmdline")).unwrap_or_default();
            let mut args = command.split(|&b| b == 0);
            args.next() == Some(b"/bin/sh") && args.any(|arg| arg == new.as_os_str().as_encoded_bytes())
        })
    })
}

#[test]
fn a_new_app_started_by_karui_waits_for_karui_to_exit() {
    let rig = Rig::new("from-karui");
    let old = rig.install("old", UPDATING_MAIN);
    let karui = rig.install("new", MAIN);
    // Electron does not wait by itself. Its path must reach the shell as it is.
    let electron = rig.root.join("new \"app's $(touch injected)\".AppImage");
    let script = "#!/bin/sh\nread -r old < \"$OLD_PIDS\"\nif kill -0 \"$old\" && ! grep -q '^State:.*Z' \"/proc/$old/status\"; then state=true; else state=false; fi\nprintf '%s\\n' \"old=$state $# $1\" >> \"$RUNS\"\n";
    program::write_script(&electron, script);
    for (new, args, expected) in [(&electron, r#"["a b"]"#, "old=false 1 a b\n"), (&karui, r#"["--headless"]"#, RAN_AFTER)] {
        std::fs::write(rig.root.join("runs"), "").unwrap();
        let _ = std::fs::remove_file(rig.root.join("quit"));
        let mut command = rig.command(&old, &["--headless"]);
        command.env("NEW_APP", new).env("NEW_ARGS", args);
        command.env("KARUI_TEST_HANDOFF_MS", TIMEOUT.as_millis().to_string());
        // Until `finish` asks about it, the old app is a zombie, which must not count as running.
        let mut old = Running::from(command.spawn().unwrap());
        let pid = old.child().id();
        wait_until("the shell that waits", || is_waited_for(pid, new));
        // The new AppImage is in place already, so a link or an icon starts it, without a shell.
        // Electron must find the old app.
        let stream = notify_as_electron(&rig.user_data(), &["hml", "nxm://game/mods/1"]).expect("a KarUI to talk to");
        assert_eq!(answer(stream), "ACK");
        assert_eq!(rig.runs(), "");
        std::fs::write(rig.root.join("quit"), "").unwrap();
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
    program::write_script(&new, "#!/bin/sh\necho started >> \"$RUNS\"\n");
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
    let links = rig.links();
    let new = Running::from(rig.updated(&app, &["--headless"]).spawn().unwrap());
    for args in [&["--headless", "nxm://game/mods/1"][..], &["--headless", "--cli", "games"]] {
        let out = finish(rig.command(&app, args).spawn().unwrap());
        assert!(out.status.success(), "{out:?}");
        assert_eq!(rig.runs(), "", "{args:?}");
        assert_eq!(rig.links(), links, "a live Electron's lock was touched");
    }
    old.quit();
    let out = finish(new);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), RAN_AFTER);
}

/// Task 9 puts the app behind a launcher, and calls it `hml-host`.
#[test]
fn electron_started_beside_karui_hands_its_arguments_over() {
    let rig = Rig::new("beside");
    for name in ["hml", "hml-host"] {
        let app = rig.start_running(name);
        let link = ["hml", "--no-sandbox", "--xdg-activation-token=x", "nxm://game/mods/1"];
        assert_eq!(answer(notify_as_electron(&rig.user_data(), &link).unwrap()), "ACK");
        rig.wait_for("[[\"hml\",\"--no-sandbox\",\"nxm://game/mods/1\"],\"/some where\"]\n");
        // Another KarUI still finds it by KarUI's own lock.
        let second = rig.root.join("running").join(name);
        let out = finish(rig.command(&second, &["--headless", "quit"]).spawn().unwrap());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        rig.wait_for("quitting\n");
        std::fs::write(rig.root.join("quit"), "").unwrap();
        assert!(finish(app).status.success());
        assert_eq!(rig.links(), [None, None, None]);
        assert_eq!(std::fs::read_dir(rig.root.join("tmp")).unwrap().count(), 0, "a socket's folder is left");
    }
}

#[test]
fn electron_gets_no_answer_before_a_quitting_karui_s_last_write() {
    let rig = Rig::new("quitting");
    let app = rig.start_running("hml");
    assert_eq!(answer(notify_as_electron(&rig.user_data(), &["hml", "quit"]).unwrap()), "ACK");
    rig.wait_for("quitting\n");
    // Two links: were they only cut off, each would kill the process in the lock.
    let waiting = [1, 2].map(|_| notify_as_electron(&rig.user_data(), &["hml", "nxm://game/mods/1"]).unwrap());
    let user_data = rig.user_data();
    let runs = rig.root.join("runs");
    let waiting = waiting.map(|stream| {
        let (lock, runs) = (user_data.join("SingletonLock"), runs.clone());
        std::thread::spawn(move || (answer(stream), lock.is_symlink(), std::fs::read_to_string(runs).unwrap()))
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(waiting.iter().all(|client| !client.is_finished()));
    std::fs::write(rig.root.join("quit"), "").unwrap();
    for client in waiting {
        let (answer, is_locked, runs) = client.join().unwrap();
        assert_eq!((answer.as_str(), is_locked), ("SHUTDOWN", false));
        assert!(runs.ends_with("last write\n"), "{runs}");
    }
    assert!(finish(app).status.success());
}

/// Electron kills an app that does not answer for 20 s.
#[test]
fn a_karui_that_hangs_does_not_answer() {
    let rig = Rig::new("hang");
    let mut app = rig.start_running("hml");
    assert_eq!(answer(notify_as_electron(&rig.user_data(), &["hml", "hang"]).unwrap()), "ACK");
    rig.wait_for("\"/some where\"]\n");
    let stream = notify_as_electron(&rig.user_data(), &["hml"]).expect("the socket is still there");
    stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    assert!((&stream).read(&mut [0]).is_err());
    app.child().kill().unwrap();
    finish(app);
}

#[test]
fn what_a_crashed_karui_left_blocks_nobody() {
    let rig = Rig::new("crashed");
    let mut app = rig.start_running("hml");
    let left = rig.links();
    app.child().kill().unwrap();
    finish(app);
    assert_eq!(rig.links(), left);
    assert!(left.iter().all(Option::is_some));
    assert!(notify_as_electron(&rig.user_data(), &["hml"]).is_none());
    let out = finish(rig.command(&rig.install("new", MAIN), &["--headless"]).spawn().unwrap());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), format!("running\n{RAN_AFTER}"));
    assert_eq!(rig.links(), [None, None, None]);
    assert_eq!(std::fs::read_dir(rig.root.join("tmp")).unwrap().count(), 0, "a socket's folder is left");
}

/// It has given KarUI's own lock up but still has Chromium's.
#[test]
fn an_ordinary_launch_waits_for_a_karui_that_is_quitting() {
    let rig = Rig::new("quitting-karui");
    let app = rig.install("new", MAIN);
    let mut old = OldApp::with_folder(&rig, "karui-singleton-1");
    assert_eq!(electron_holder(&rig.user_data()), None);
    let new = Running::from(rig.command(&app, &["--headless"]).spawn().unwrap());
    std::thread::sleep(LINGER);
    assert_eq!(rig.runs(), "");
    old.quit();
    let out = finish(new);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), RAN_AFTER);
}

/// Whether it still runs `quit` listeners, or ends without having read what the new one sent.
#[test]
fn a_launch_beside_a_karui_that_is_ending_becomes_the_app() {
    let rig = Rig::new("ending");
    let new = rig.install("new", MAIN);
    for (how, line) in [("quit", "quitting\n"), ("exit", "\"exit\"],\"/some where\"]\n")] {
        let mut old = rig.start_running("hml");
        std::fs::write(rig.root.join("old-pids"), format!("{}\n", old.child().id())).unwrap();
        assert_eq!(answer(notify_as_electron(&rig.user_data(), &["hml", how]).unwrap()), "ACK");
        let before = rig.wait_for(line);
        let mut launch = Running::from(rig.command(&new, &["--headless", "nxm://game/mods/1"]).spawn().unwrap());
        std::thread::sleep(LINGER);
        assert!(launch.child().try_wait().unwrap().is_none(), "{how}: it did not wait");
        assert_eq!(rig.runs(), before, "{how}");
        std::fs::write(rig.root.join("quit"), "").unwrap();
        let out = finish(launch);
        assert!(out.status.success(), "{how}: {out:?}");
        assert!(rig.runs().ends_with(RAN_AFTER), "{how}: {}, {out:?}", rig.runs());
        finish(old);
    }
}

/// As Chromium does with an app that hangs. Only a test build has another limit than 20 s.
#[test]
fn a_karui_that_never_finishes_quitting_is_ended() {
    let rig = Rig::new("never-quits");
    let app = rig.install("new", MAIN);
    let mut old = OldApp::with_folder(&rig, "karui-singleton-1");
    let out = finish(rig.command(&app, &["--headless"]).env("KARUI_TEST_QUIT_MS", "300").spawn().unwrap());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{out:?}");
    assert!(stderr.contains(&format!("process {} did not finish quitting and is ended", old.child.id())), "{stderr}");
    assert_eq!(rig.runs(), RAN_AFTER);
    let status = old.child.wait().unwrap();
    assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(libc::SIGKILL));
}

/// The number in the lock is another program's, which may not be looked at, while somebody else
/// has the socket. That program must live, and the data folder is not free.
#[test]
fn a_process_that_was_not_seen_with_the_socket_is_never_killed() {
    let (rig, others) = (Rig::new("not-seen"), Rig::new("not-seen-other"));
    let app = rig.install("new", MAIN);
    let mut holder = OldApp::with_folder(&rig, "karui-singleton-1");
    let mut unrelated = OldApp::with_folder(&others, "unreadable");
    let lock = rig.user_data().join("SingletonLock");
    std::fs::remove_file(&lock).unwrap();
    symlink(format!("{}-{}", host_name(), unrelated.child.id()), &lock).unwrap();
    let links = rig.links();
    let out = finish(rig.command(&app, &["--headless"]).env("KARUI_TEST_QUIT_MS", "300").spawn().unwrap());
    assert!(!unrelated.has_ended(), "an unrelated process was killed");
    assert!(!holder.has_ended());
    // It is told that it hasn't got the lock, as beside a running app, and quits.
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rig.runs(), "");
    assert_eq!(rig.links(), links);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let expected = format!("process {} may still use {}", unrelated.child.id(), rig.user_data().display());
    assert!(stderr.contains(&expected), "{stderr}");
}

/// Starts the app, called HML, with `args` and `path` as its `PATH`, beside a KarUI that never
/// finishes quitting and may not be ended, as it can't be looked at. The app hears that it hasn't
/// got the lock and ends as it wants to, with 0; stderr says why.
fn launch_refused(rig: &Rig, args: &[&str], path: &Path) {
    let app = rig.install("new", MAIN);
    std::fs::write(rig.root.join("new/resources/karui-app.json"), r#"{"name":"HML"}"#).unwrap();
    let scoped = format!("{KARUI_FOLDER_PREFIX}unreadable");
    let mut old = OldApp::with_folder(rig, &scoped);
    let out = finish(rig.command(&app, args).env("PATH", path).env("KARUI_TEST_QUIT_MS", "300").spawn().unwrap());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!old.has_ended(), "it was ended");
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(rig.runs(), "", "{args:?}");
    let (pid, folder) = (old.child.id(), rig.user_data());
    let line = format!("single-instance lock: process {pid} may still use {}, so this one doesn't\n", folder.display());
    assert_eq!(stderr.matches(&line).count(), 1, "{stderr}");
    // The next one makes them again.
    for link in ["SingletonLock", "SingletonSocket"] {
        std::fs::remove_file(folder.join(link)).unwrap();
    }
    std::fs::remove_dir_all(rig.root.join(scoped)).unwrap();
}

#[test]
fn a_refused_launch_says_so() {
    let rig = Rig::new("refused");
    let told = rig.stub_dialog();
    // Only the stand-in: never a dialog program of this computer's.
    launch_refused(&rig, &[], &rig.root.join("bin"));
    wait_until("the dialog", || told.exists());
    let told = std::fs::read_to_string(&told).unwrap();
    assert_eq!(told, "--title\nHML\n--error\nHML is still closing. Close it and start HML again.\n");
}

#[test]
fn a_refused_command_only_writes_to_stderr() {
    let rig = Rig::new("refused-command");
    let told = rig.stub_dialog();
    for args in [&["--cli", "games"][..], &["--headless"]] {
        launch_refused(&rig, args, &rig.root.join("bin"));
        // The launch would have waited for the stand-in to end.
        assert!(!told.exists(), "{args:?}");
    }
}

#[test]
fn a_refused_launch_without_a_dialog_program_still_ends() {
    let rig = Rig::new("refused-silent");
    launch_refused(&rig, &[], Path::new(""));
}
