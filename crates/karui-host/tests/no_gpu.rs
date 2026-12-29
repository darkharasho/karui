//! With no usable GPU the process prints the GPU message and exits with code 3, never crashes
//! (a crash in SpiderMonkey's static destructors gave 139). Forced by hiding the Vulkan drivers,
//! inside headless cage (nothing shows on a desktop); skipped when cage is absent. An installed app
//! then starts its rescue program, as it does after launches that crashed.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use karui_bench::headless::Headless;
use karui_secret_fakes::PrivateBus;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn have_cage() -> bool {
    Command::new("cage").arg("-v").output().is_ok() && PrivateBus::is_installed()
}

/// Runs karui on `app_dir` under headless cage with no Vulkan driver; returns (status text, stderr).
fn run(test: &str, app_dir: &Path, extra: &[&str]) -> (String, String) {
    let tmp = std::env::temp_dir().join(format!("karui-nogpu-{test}-{}", std::process::id()));
    let runtime = tmp.join("run");
    std::fs::create_dir_all(&runtime).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    // `sh` reports karui's own status: cage's status is not trusted.
    let script = format!("\"$0\" --app-dir \"$1\" {}; echo karui-status=$?", extra.join(" "));
    // A private D-Bus that starts no services, never the owner's.
    let bus = PrivateBus::start(&runtime).expect("a private bus");
    let out = Command::new("cage")
        .arg("--")
        .arg("sh")
        .arg("-c")
        .arg(&script)
        .arg(env!("CARGO_BIN_EXE_karui"))
        .arg(app_dir)
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .env("HOME", tmp.join("home"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", tmp.join("config"))
        .env("XDG_CACHE_HOME", tmp.join("cache"))
        .env("XDG_DATA_HOME", tmp.join("data"))
        .env("XDG_STATE_HOME", tmp.join("state"))
        .env("APPDATA", tmp.join("appdata"))
        .env("WLR_BACKENDS", "headless")
        .env("WLR_LIBINPUT_NO_DEVICES", "1")
        .env("WLR_HEADLESS_OUTPUTS", "1")
        .env("KARUI_TRACE", "1")
        .env("VK_ICD_FILENAMES", "/nonexistent.json")
        .env("VK_DRIVER_FILES", "/nonexistent.json")
        .output()
        .expect("running cage");
    drop(bus);
    let _ = std::fs::remove_dir_all(&tmp);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Returns whether the page's renderer was started (by the prestarter) before the GPU gave up.
fn assert_exit_3(test: &str, app_dir: &Path) -> bool {
    let (stdout, stderr) = run(test, app_dir, &[]);
    assert!(stdout.contains("karui-status=3"), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("KarUI needs a working GPU"), "{stderr}");
    stderr.contains("prestart: wc=")
}

/// A main process that opens a window (so the GPU is needed) and never loads a page.
#[test]
fn no_gpu_exits_3_without_a_page() {
    if !have_cage() {
        println!("SKIPPED: cage is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("karui-nogpu-app-without-page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), r#"{"name":"nogpu","main":"main.js"}"#).unwrap();
    std::fs::write(
        dir.join("main.js"),
        "const { app, BrowserWindow } = require('electron');\napp.whenReady().then(() => { new BrowserWindow({ show: false, width: 300, height: 200 }); });\n",
    )
    .unwrap();
    assert!(!assert_exit_3("without-page", &dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page is loaded as soon as the window is created, so a prestarted renderer is mostly running
/// when the GPU failure comes. On a busy machine the failure can come first, so it is tried again.
#[test]
fn no_gpu_exits_3_with_a_prestart_in_flight() {
    if !have_cage() {
        println!("SKIPPED: cage is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("karui-nogpu-app-prestart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), r#"{"name":"nogpu","main":"main.js"}"#).unwrap();
    let page = repo().join("crates/karui-host/tests/fixtures/prestart/a.html");
    std::fs::write(
        dir.join("main.js"),
        format!(
            "const {{ app, BrowserWindow }} = require('electron');\napp.whenReady().then(() => {{ const w = new BrowserWindow({{ show: false, width: 300, height: 200 }}); w.loadFile({:?}); }});\n",
            page.display().to_string()
        ),
    )
    .unwrap();
    assert!((0..10).any(|_| assert_exit_3("prestart", &dir)), "no renderer was started before the GPU gave up");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An installed app: a copy of karui as `app-host`, and a stand-in for the rescue as `app`, which
/// writes down how it was started.
struct Installed {
    session: Headless,
    root: PathBuf,
}

/// Leaves a line for each run, and lets a script end as a crash does.
const RECORD_RUN: &str = "const { app } = require('electron');\nrequire('fs').appendFileSync(process.env.RUNS, 'ran\\n');\n\
    const crash = () => require('child_process').spawnSync('/bin/sh', ['-c', 'kill -KILL $PPID']);\n";

impl Installed {
    fn new(test: &str) -> Option<Installed> {
        if !have_cage() {
            println!("SKIPPED: cage is not installed");
            return None;
        }
        let root = std::env::temp_dir().join(format!("karui-rescued-{test}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("app/resources/app")).unwrap();
        std::fs::write(root.join("app/resources/app/package.json"), r#"{"name":"rescued","version":"1.0.0","main":"main.js"}"#).unwrap();
        let script = "#!/bin/sh\nprintf '%s|' \"$@\" \"$VK_LOADER_DRIVERS_SELECT$GPUI_ADAPTER_HINT_FILE\" >> \"$OFFERED\"\nexit 3\n";
        std::fs::write(root.join("rescue"), script).unwrap();
        // By another process: one started by another test meanwhile would inherit the open file, and
        // running it would fail with "text file busy".
        for (from, to) in [(Path::new(env!("CARGO_BIN_EXE_karui")), "app/app-host"), (&root.join("rescue"), "app/app")] {
            assert!(Command::new("install").args(["-m", "755"]).arg(from).arg(root.join(to)).status().unwrap().success());
        }
        Some(Installed { session: Headless::start().expect("a headless session"), root })
    }

    fn main(&self, script: &str) {
        std::fs::write(self.root.join("app/resources/app/main.js"), format!("{RECORD_RUN}{script}")).unwrap();
    }

    fn launch(&self, args: &[&str]) -> Command {
        let mut command = Command::new("timeout");
        command
            .args(["-k", "5", "60"])
            .arg(self.root.join("app/app-host"))
            .args(args)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .envs(self.session.env())
            .env("RUNS", self.root.join("runs"))
            .env("OFFERED", self.root.join("offered"))
            .env_remove("KARUI_RESCUE_ANSWER");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.launch(args).output().unwrap()
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.root.join(file)).unwrap_or_default()
    }

    /// `(failed, whether any launch is still on record)`.
    fn record(&self) -> (u64, bool) {
        let json: serde_json::Value = serde_json::from_str(&self.read("cache/karui/rescued/launch.json")).unwrap();
        (json["failed"].as_u64().unwrap(), json["running"] != serde_json::json!([]))
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        self.session.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_packaged_app_without_a_gpu_offers_the_rescue() {
    let Some(app) = Installed::new("no-gpu") else { return };
    app.main("app.whenReady().then(() => new (require('electron').BrowserWindow)({}));");
    for args in [&["nxm://a b"][..], &["--cli", "games"]] {
        let _ = std::fs::remove_file(app.root.join("offered"));
        let out = app.launch(args).env("VK_DRIVER_FILES", "/nonexistent.json").env("VK_ICD_FILENAMES", "/nonexistent.json").output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
        let offered = app.read("offered");
        assert!(offered.starts_with("--rescue|no-gpu:"), "{offered}");
        // Without the pin, which is this process's own.
        assert!(offered.ends_with(&format!("|--|{}||", args.join("|"))), "{offered}");
    }
    // A log that can't be written to changes nothing.
    let full = std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    std::fs::remove_file(app.root.join("offered")).unwrap();
    app.launch(&[]).env("VK_DRIVER_FILES", "/nonexistent.json").env("VK_ICD_FILENAMES", "/nonexistent.json").stderr(full).status().unwrap();
    assert!(app.read("offered").starts_with("--rescue|no-gpu:"), "{}", app.read("offered"));
    // The user was told, so it is no launch that failed for no known reason.
    assert_eq!(app.record(), (0, false));
}

#[test]
fn the_third_launch_after_two_crashes_asks_first() {
    let Some(app) = Installed::new("crashes") else { return };
    // Ways to end that say nothing about whether the app can start, crashes of a command among them.
    app.main("if (process.argv.includes('--cli')) crash(); else app.whenReady().then(() => app.quit());");
    for args in [&["--cli"][..], &["--cli"], &["--cli"], &[], &[]] {
        app.run(args);
    }
    assert_eq!(app.record(), (0, false));

    app.main("crash();");
    app.run(&[]);
    app.main("app.exit(1);");
    app.run(&[]);
    assert_eq!(app.read("offered"), "");
    std::fs::remove_file(app.root.join("runs")).unwrap();
    let out = app.run(&["nxm://x"]);
    assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(app.read("offered"), "--rescue|keeps-failing|--|nxm://x||");
    assert_eq!(app.read("runs"), "", "none of the app's code ran");
    // A command still runs.
    app.run(&["--cli"]);
    assert_eq!(app.read("runs"), "ran\n");

    // Without the rescue program the app is started all the same.
    std::fs::remove_file(app.root.join("app/app")).unwrap();
    app.run(&[]);
    assert_eq!(app.read("runs"), "ran\nran\n");
}

/// It never got as far as showing whether it can start. As HML, the app quits without the lock.
#[test]
fn launches_beside_an_app_that_hangs_are_not_counted() {
    let Some(app) = Installed::new("hangs") else { return };
    app.main("if (app.requestSingleInstanceLock()) app.whenReady().then(() => app.quit()); else app.quit();");
    let data = app.root.join("config/rescued");
    std::fs::create_dir_all(&data).unwrap();
    let hanging = std::os::unix::net::UnixListener::bind(data.join("KaruiSingleton")).unwrap();
    for _ in 0..2 {
        let out = app.run(&["nxm://x"]);
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(app.record(), (0, false));
    }
    // Both left their message, for when the app goes on.
    for _ in 0..2 {
        let mut message = String::new();
        std::io::Read::read_to_string(&mut hanging.accept().unwrap().0, &mut message).unwrap();
        assert!(message.contains("nxm://x"), "{message}");
    }
    drop(hanging);
    app.run(&[]);
    assert_eq!(app.read("offered"), "");
    assert_eq!(app.read("runs"), "ran\nran\nran\n");
}

#[test]
fn a_drawn_window_clears_the_record_while_the_app_runs() {
    let Some(app) = Installed::new("drawn") else { return };
    app.main("crash();");
    app.run(&[]);
    app.main(
        "app.whenReady().then(() => new (require('electron').BrowserWindow)({ width: 300, height: 200 }));\n\
         const stop = process.env.RUNS + '.stop';\nsetInterval(() => require('fs').existsSync(stop) && crash(), 20);",
    );
    let mut child = app.launch(&[]).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(50);
    while app.record() != (0, false) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let record = app.record();
    std::fs::write(app.root.join("runs.stop"), "").unwrap();
    child.wait().unwrap();
    assert_eq!(record, (0, false));
}

/// What the launcher asks before it starts the host.
#[test]
fn the_probe_answers_before_anything_else() {
    let out = Command::new(env!("CARGO_BIN_EXE_karui")).arg("--probe").env_clear().output().unwrap();
    assert_eq!((out.status.code(), out.stdout.as_slice(), out.stderr.as_slice()), (Some(0), &b"ok\n"[..], &b""[..]));
}
