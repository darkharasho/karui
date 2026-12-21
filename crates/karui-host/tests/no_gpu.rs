//! With no usable GPU the process prints the GPU message and exits with code 3, never crashes
//! (a crash in SpiderMonkey's static destructors gave 139). Forced by hiding the Vulkan drivers,
//! inside headless cage (nothing shows on a desktop); skipped when cage is absent.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `dbus-run-session`: on PATH, or Homebrew's on the dev machine.
fn dbus_run_session() -> Option<String> {
    ["dbus-run-session", "/home/linuxbrew/.linuxbrew/bin/dbus-run-session"]
        .into_iter()
        .find(|c| Command::new(c).arg("--version").output().is_ok())
        .map(str::to_owned)
}

fn have_cage() -> bool {
    Command::new("cage").arg("-v").output().is_ok() && dbus_run_session().is_some()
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
    // cage runs inside a private D-Bus session, never the owner's.
    let out = Command::new(dbus_run_session().expect("dbus-run-session"))
        .arg("--")
        .arg("cage")
        .arg("--")
        .arg("sh")
        .arg("-c")
        .arg(&script)
        .arg(env!("CARGO_BIN_EXE_karui"))
        .arg(app_dir)
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", tmp.join("config"))
        .env("XDG_CACHE_HOME", tmp.join("cache"))
        .env("APPDATA", tmp.join("appdata"))
        .env("WLR_BACKENDS", "headless")
        .env("WLR_LIBINPUT_NO_DEVICES", "1")
        .env("WLR_HEADLESS_OUTPUTS", "1")
        .env("KARUI_TRACE", "1")
        .env("VK_ICD_FILENAMES", "/nonexistent.json")
        .env("VK_DRIVER_FILES", "/nonexistent.json")
        .output()
        .expect("running cage");
    let _ = std::fs::remove_dir_all(&tmp);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn assert_exit_3(test: &str, app_dir: &Path, prestart_expected: bool) {
    if !have_cage() {
        println!("SKIPPED: cage is not installed");
        return;
    }
    let (stdout, stderr) = run(test, app_dir, &[]);
    assert!(stdout.contains("karui-status=3"), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("KarUI needs a working GPU"), "{stderr}");
    // The page's renderer was started (by the prestarter) before the GPU gave up.
    assert_eq!(stderr.contains("prestart: wc="), prestart_expected, "{stderr}");
}

/// A main process that opens a window (so the GPU is needed) and never loads a page.
#[test]
fn no_gpu_exits_3_without_a_page() {
    let dir = std::env::temp_dir().join(format!("karui-nogpu-app-without-page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), r#"{"name":"nogpu","main":"main.js"}"#).unwrap();
    std::fs::write(
        dir.join("main.js"),
        "const { app, BrowserWindow } = require('electron');\napp.whenReady().then(() => { new BrowserWindow({ show: false, width: 300, height: 200 }); });\n",
    )
    .unwrap();
    assert_exit_3("without-page", &dir, false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page is loaded as soon as the window is created, so a prestarted renderer is running when
/// the GPU failure comes.
#[test]
fn no_gpu_exits_3_with_a_prestart_in_flight() {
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
    assert_exit_3("prestart", &dir, true);
    let _ = std::fs::remove_dir_all(&dir);
}
