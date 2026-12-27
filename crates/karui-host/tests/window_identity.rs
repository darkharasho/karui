//! The app id windows carry, which desktops match taskbar pins, icons and window rules by: read
//! from the Wayland requests of real launches in headless cage; skipped when cage is absent.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

use karui_bench::headless::Headless;

/// The app ids `program` gave its windows, once each.
fn app_ids(session: &Headless, home: &Path, program: &Path, args: &[&str]) -> Vec<String> {
    let out = Command::new("timeout")
        .args(["-k", "5", "60"])
        .arg(program)
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .envs(session.env())
        .env_remove("DISPLAY")
        .env("WAYLAND_DEBUG", "1")
        .output()
        .expect("running timeout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut ids: Vec<String> =
        stderr.lines().filter_map(|l| Some(l.split_once("set_app_id(\"")?.1.split_once('"')?.0.to_owned())).collect();
    ids.dedup();
    assert!(!ids.is_empty(), "{}: no window in {stderr}", out.status);
    ids
}

#[test]
fn a_packaged_launch_has_the_apps_identity() {
    let has = |program: &str| Command::new(program).arg("-v").output().is_ok();
    if !has("cage") || !karui_secret_fakes::PrivateBus::is_installed() {
        println!("SKIPPED: cage or dbus-daemon is not installed");
        return;
    }
    let root = std::env::temp_dir().join(format!("karui-identity-{}", std::process::id()));
    let app = root.join("install/resources/app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("package.json"), r#"{"name":"identity-fixture","version":"1.0.0","main":"main.js"}"#).unwrap();
    std::fs::write(
        app.join("main.js"),
        "const { app, BrowserWindow } = require('electron');\n\
         app.whenReady().then(() => { new BrowserWindow({ width: 300, height: 200 }); setTimeout(() => app.exit(), 1500); });\n",
    )
    .unwrap();
    let karui = Path::new(env!("CARGO_BIN_EXE_karui"));
    let installed = root.join("install/some-exe");
    std::fs::copy(karui, &installed).unwrap();

    let mut session = Headless::start().expect("a headless session");
    let packaged = app_ids(&session, &root, &installed, &[]);
    let unpackaged = app_ids(&session, &root, karui, &["--app-dir", app.to_str().unwrap()]);
    session.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(packaged, ["identity-fixture"]);
    assert_eq!(unpackaged, ["karui"]);
}
