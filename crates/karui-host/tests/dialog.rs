//! A file dialog end to end: a main process asks, the `Host` shows it through its
//! `DialogBackend` (a `FakePicker`, so no dialog is ever opened), and the answer reaches the
//! main process. Each test runs the app in a child process with its own empty home.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::HeadlessAppContext;
use karui_host::dialog::{DialogRequest, FAKE_PICKER_MISUSE, FakeAnswer, FakePicker};
use karui_host::launch::{AppOptions, Host};

const CHILD_ENV: &str = "KARUI_DIALOG_CHILD";
const DATA_ENV: &str = "KARUI_DIALOG_DATA";
const TIMEOUT: Duration = Duration::from_secs(30);

/// What the child printed, on both streams.
struct Output {
    stdout: String,
    stderr: String,
}

impl Output {
    /// The dialog's answer, as the main process got it.
    fn answer(&self) -> serde_json::Value {
        // Not at the start of its line: libtest prints the test's name there first.
        let line = self.stdout.lines().find_map(|l| Some(l.split_once("answer: ")?.1));
        let line = line.unwrap_or_else(|| panic!("no answer:\n{}\n{}", self.stdout, self.stderr));
        serde_json::from_str(line).unwrap()
    }
}

fn run_child(name: &str) -> Output {
    let data = std::env::temp_dir().join(format!("karui-dialog-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    for dir in ["home", "run"] {
        std::fs::create_dir_all(data.join(dir)).unwrap();
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["scenario_child", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, name)
        .env(DATA_ENV, &data)
        .env("XDG_CONFIG_HOME", &data)
        .env("APPDATA", &data)
        .env("LOCALAPPDATA", &data)
        .env("HOME", data.join("home"))
        .env("USERPROFILE", data.join("home"))
        .env("XDG_DATA_HOME", data.join("xdg-data"))
        .env("XDG_CACHE_HOME", data.join("xdg-cache"))
        // Nothing can reach the desktop: no display and no session bus (the portal).
        .env("XDG_RUNTIME_DIR", data.join("run"))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/karui-test-bus")
        .stdin(Stdio::null())
        .output()
        .expect("starting the child process");
    let _ = std::fs::remove_dir_all(&data);
    let output = Output {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    };
    assert!(out.status.success(), "{name} failed:\n{}\n{}", output.stdout, output.stderr);
    output
}

#[test]
fn open_dialog_answer_reaches_main_as_file_paths() {
    let out = run_child("open");
    assert_eq!(out.answer(), serde_json::json!({"canceled": false, "filePaths": ["/picked/a.zip", "/picked/b.zip"]}));
}

#[test]
fn canceled_dialog_resolves_canceled_true() {
    let out = run_child("cancel");
    assert_eq!(out.answer(), serde_json::json!({"canceled": true, "filePaths": []}));
    assert!(!out.stderr.contains("the file picker failed"), "a cancel is not a failure:\n{}", out.stderr);
}

#[test]
fn failed_dialog_resolves_canceled_and_logs() {
    let out = run_child("fail");
    assert_eq!(out.answer(), serde_json::json!({"canceled": true, "filePaths": []}));
    assert!(out.stderr.contains("karui: the file picker failed: no portal here"), "{}", out.stderr);
}

#[test]
fn save_dialog_passes_folder_and_name() {
    let out = run_child("save");
    assert_eq!(out.answer(), serde_json::json!({"canceled": false, "filePath": "/picked/out.zip"}));
}

#[test]
fn unanswered_dialog_fails_instead_of_waiting() {
    let out = run_child("unanswered");
    assert_eq!(out.answer(), serde_json::json!({"canceled": true, "filePaths": []}));
    assert!(out.stderr.contains(FAKE_PICKER_MISUSE), "{}", out.stderr);
}

/// Runs the app of the scenario named by `KARUI_DIALOG_CHILD`; does nothing in a normal run.
#[test]
fn scenario_child() {
    let Ok(name) = std::env::var(CHILD_ENV) else { return };
    let folder = PathBuf::from(std::env::var_os(DATA_ENV).expect("the data dir"));
    let picker = Arc::new(FakePicker::default());
    match name.as_str() {
        "open" => picker.answer(FakeAnswer::Paths(vec!["/picked/a.zip".into(), "/picked/b.zip".into()])),
        "cancel" => picker.answer(FakeAnswer::Cancel),
        "fail" => picker.answer(FakeAnswer::Fail("no portal here".into())),
        "save" => picker.answer(FakeAnswer::Path("/picked/out.zip".into())),
        "unanswered" => {}
        other => panic!("no scenario {other}"),
    }
    let kind = if name == "save" { "save" } else { "open" };
    let host = Host::start(AppOptions {
        app_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dialog"),
        argv: vec![kind.into(), folder.to_str().unwrap().into()],
        no_renderer: true,
        dialogs: Some(picker.clone()),
        ..Default::default()
    })
    .expect("starting the host");
    let mut cx = HeadlessAppContext::new(gpui_platform::current_platform(true).text_system());
    cx.update(|app| host.attach(app));
    let start = Instant::now();
    while host.exited().is_none() {
        assert!(start.elapsed() < TIMEOUT, "the dialog was never answered");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(host.finish(), 0);

    let seen = picker.seen();
    match (kind, seen.as_slice()) {
        ("save", [DialogRequest::Save { directory, suggested_name, .. }]) => {
            assert_eq!(directory, &folder);
            assert_eq!(suggested_name.as_deref(), Some("export.zip"));
        }
        ("open", [DialogRequest::Open { options, .. }]) => {
            assert!(options.files && options.multiple && !options.directories, "{options:?}");
        }
        _ => panic!("one {kind} dialog: {seen:?}"),
    }
}
