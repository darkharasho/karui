//! The app id windows carry, which desktops match taskbar pins, icons and window rules by, and
//! their titles: read from the Wayland requests of real launches in headless cage; skipped when
//! cage is absent.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

use karui_bench::headless::Headless;

/// The strings `program` sent with the Wayland request `request`, without repeats in a row.
fn sent(request: &str, session: &Headless, home: &Path, program: &Path, args: &[&str]) -> Vec<String> {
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
    let call = format!("{request}(\"");
    let mut values: Vec<String> =
        stderr.lines().filter_map(|l| Some(l.split_once(&call)?.1.split_once('"')?.0.to_owned())).collect();
    values.dedup();
    assert!(!values.is_empty(), "{}: no {request} in {stderr}", out.status);
    values
}

/// Whether the machine can run these tests.
fn can_run() -> bool {
    let has = |program: &str| Command::new(program).arg("-v").output().is_ok();
    let can = has("cage") && karui_secret_fakes::PrivateBus::is_installed();
    if !can {
        println!("SKIPPED: cage or dbus-daemon is not installed");
    }
    can
}

#[test]
fn a_packaged_launch_has_the_apps_identity() {
    if !can_run() {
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
    let packaged = sent("set_app_id", &session, &root, &installed, &[]);
    let unpackaged = sent("set_app_id", &session, &root, karui, &["--app-dir", app.to_str().unwrap()]);
    session.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(packaged, ["identity-fixture"]);
    assert_eq!(unpackaged, ["karui"]);
}

/// The titles are the ones Electron 44.8 sends for the same app.
#[test]
fn a_window_has_the_apps_name_until_its_page_has_a_title() {
    if !can_run() {
        return;
    }
    let root = std::env::temp_dir().join(format!("karui-title-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("package.json"), r#"{"name":"title-fixture","version":"1.0.0","main":"main.js"}"#).unwrap();
    std::fs::write(
        root.join("main.js"),
        "const { app, BrowserWindow } = require('electron');\n\
         app.whenReady().then(() => {\n\
           const [page, title] = process.argv.at(-1).split(',');\n\
           const win = new BrowserWindow({ width: 300, height: 200, ...(title ? { title } : {}) });\n\
           win.loadFile(`${__dirname}/${page}`);\n\
           setTimeout(() => app.exit(), 2500);\n\
         });\n",
    )
    .unwrap();
    std::fs::write(
        root.join("titled.html"),
        "<title> The\n page &amp; more </title><script>setTimeout(() => { document.title = 'Later' }, 1000)</script>",
    )
    .unwrap();
    std::fs::write(root.join("untitled.html"), "<p>none</p>").unwrap();

    let mut session = Headless::start().expect("a headless session");
    let titles = |arg: &str| {
        let karui = Path::new(env!("CARGO_BIN_EXE_karui"));
        sent("set_title", &session, &root, karui, &["--app-dir", root.to_str().unwrap(), arg])
    };
    let (titled, untitled, option) = (titles("titled.html"), titles("untitled.html"), titles("untitled.html,Option"));
    session.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    // The page can be read before the window opens, which then opens with the page's title.
    let titled: Vec<&str> = titled.iter().map(String::as_str).filter(|t| *t != "title-fixture").collect();
    assert_eq!(titled, ["The page & more", "Later"]);
    assert_eq!(untitled, ["title-fixture"]);
    assert_eq!(option, ["Option"]);
}
