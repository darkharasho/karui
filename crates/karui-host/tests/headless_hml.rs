//! HML's real main process and renderer on the headless host. They need the staged HML
//! (`node scripts/stage-hml.mjs`); without it they print `SKIPPED` (and fail under
//! `KARUI_REQUIRE_STAGE=1`).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use karui_electron::{UiCommand, UiEvent};
use karui_host::commands::{HostCore, WindowBackend, join_retired};
use serde_json::{json, Value};
use tokio::sync::mpsc::unbounded_channel;

const TIMEOUT: Duration = Duration::from_secs(120);

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The staged KarUI build of HML, or `None` after printing why not.
fn stage() -> Option<PathBuf> {
    let dir = repo().join("target/stage/karui");
    if dir.join("package.json").exists() {
        return Some(dir);
    }
    if std::env::var("KARUI_REQUIRE_STAGE").as_deref() == Ok("1") {
        panic!("no stage at {} (KARUI_REQUIRE_STAGE=1)", dir.display());
    }
    println!("SKIPPED: no stage");
    None
}

/// A fresh profile in its own directory.
fn fresh_profile(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("karui-headless-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let status = Command::new("node")
        .current_dir(repo())
        .args(["bench/prepare-profile.mjs", "bench/fixtures/hml-profile"])
        .arg(&dir)
        .status()
        .expect("running node");
    assert!(status.success(), "prepare-profile failed");
    dir
}

struct Run {
    lines: Vec<(Instant, String)>,
    exit: Option<i32>,
    finished_at: Instant,
}

fn run_karui(stage: &Path, profile: &Path, flag: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_karui"))
        .args(["--headless", flag, "--app-dir"])
        .arg(stage)
        .env("XDG_CONFIG_HOME", profile)
        // Windows keeps userData under %APPDATA%. Without this the parallel tests share the
        // runner's real one, and HML's single-instance lock makes the second one quit at once.
        .env("APPDATA", profile)
        .env("LOCALAPPDATA", profile)
        // HML notifies about mod updates: never through the desktop's session bus (Linux).
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/karui-test-bus")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starting karui");
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send((Instant::now(), line));
        }
    });
    let start = Instant::now();
    let mut lines = Vec::new();
    let exit = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            panic!("karui did not exit within {TIMEOUT:?}; output: {lines:?}");
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => lines.push(line),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
    };
    let finished_at = Instant::now();
    lines.extend(rx.try_iter());
    Run {
        lines,
        exit,
        finished_at,
    }
}

fn first_screen(run: &Run) -> (Instant, String) {
    run.lines
        .iter()
        .find(|(_, l)| l.starts_with("first-screen "))
        .cloned()
        .unwrap_or_else(|| panic!("no first-screen line in {:?}", run.lines))
}

fn field(line: &str, name: &str) -> String {
    line.split(' ')
        .find_map(|p| p.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no {name} in {line}"))
        .to_owned()
}

#[test]
fn hml_grid_renders_headless() {
    let Some(stage) = stage() else { return };
    let profile = fresh_profile("grid");
    let run = run_karui(&stage, &profile, "--exit-after-first-screen");
    let (_, line) = first_screen(&run);
    assert_eq!(run.exit, Some(0), "{line}");
    let imgs: usize = field(&line, "imgs").parse().unwrap();
    assert!(imgs >= 10, "{line}");
    assert_eq!(field(&line, "errors"), "0", "{line}");
    let channels = field(&line, "channels");
    for want in [
        "hml:getSettings",
        "hml:getUpdateSummary",
        "hml:searchGames",
        "hml:window:isMaximized",
        "hml:update:getState",
    ] {
        assert!(channels.split(',').any(|c| c == want), "{want} not in {channels}");
    }
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn window_close_quits_app() {
    let Some(stage) = stage() else { return };
    let profile = fresh_profile("close");
    let run = run_karui(&stage, &profile, "--close-after-first-screen");
    let (shown, _) = first_screen(&run);
    assert_eq!(run.exit, Some(0));
    assert!(
        run.lines.iter().any(|(_, l)| l == "main-exited code=0"),
        "no main-exited marker in {:?}",
        run.lines
    );
    let took = run.finished_at.duration_since(shown);
    assert!(took < Duration::from_secs(5), "took {took:?} to exit after the window closed");
    let _ = std::fs::remove_dir_all(&profile);
}

#[derive(Default)]
struct NoWindows;

impl WindowBackend for NoWindows {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: karui_electron::WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
}

#[test]
fn protocol_answer_reaches_asking_renderer() {
    let dir = std::env::temp_dir().join(format!("karui-protocol-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("index.html");
    std::fs::write(
        &page,
        "<html><body><script>\
         fetch('karui-test://page').then((r) => r.text()).then((t) => console.log('answer:' + t));\
         </script></body></html>",
    )
    .unwrap();

    let (events_tx, mut events) = unbounded_channel();
    let (out_tx, outputs) = channel();
    let out_tx = std::sync::Mutex::new(out_tx);
    let mut core = HostCore::new(
        events_tx,
        std::sync::Arc::new(move |key, out| {
            let _ = out_tx.lock().unwrap().send((key, out));
        }),
    );
    let mut ui = NoWindows;
    core.handle(
        UiCommand::CreateWindow {
            id: 1,
            web_contents_id: 5,
            options: json!({ "width": 800, "height": 600 }),
            preload: None,
        },
        &mut ui,
    );
    core.handle(
        UiCommand::LoadUrl {
            web_contents_id: 5,
            url: format!("file://{}", page.display()),
        },
        &mut ui,
    );
    let image_id = core.next_protocol_request("karui-test://image".into());

    // Pump until the page's own request shows up on the main side.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut requests: Vec<(u32, String)> = Vec::new();
    let mut answers: Vec<String> = Vec::new();
    let mut page_id = None;
    while Instant::now() < deadline && (page_id.is_none() || answers.is_empty()) {
        core.finish_loads(&mut ui);
        if let Ok((key, out)) = outputs.recv_timeout(Duration::from_millis(20)) {
            core.on_renderer_output(key, out, &mut ui);
        }
        while let Ok(event) = events.try_recv() {
            match event {
                UiEvent::ProtocolRequest { request_id, url, .. } => {
                    requests.push((request_id, url));
                    if url_is_page(&requests) && page_id.is_none() {
                        page_id = requests
                            .iter()
                            .find(|(_, u)| u == "karui-test://page")
                            .map(|(id, _)| *id);
                        // Answer the image first: the page must not see it.
                        core.handle(
                            UiCommand::ProtocolResponse {
                                request_id: image_id,
                                status: 200,
                                headers: Vec::new(),
                                body: b"IMAGE".to_vec(),
                            },
                            &mut ui,
                        );
                        core.handle(
                            UiCommand::ProtocolResponse {
                                request_id: page_id.unwrap(),
                                status: 200,
                                headers: Vec::new(),
                                body: b"PAGE".to_vec(),
                            },
                            &mut ui,
                        );
                    }
                }
                UiEvent::ConsoleMessage { message, .. } if message.starts_with("answer:") => {
                    answers.push(message);
                }
                _ => {}
            }
        }
    }
    let page_id = page_id.expect("the page's request reached main");
    assert_ne!(page_id, image_id, "the two requests share an id");
    assert!(requests.iter().any(|(id, u)| *id == image_id && u == "karui-test://image"));
    assert_eq!(answers, vec!["answer:PAGE".to_owned()]);
    let images = core.take_image_responses();
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].request_id, images[0].body.as_slice()), (image_id, &b"IMAGE"[..]));
    drop(core);
    assert!(join_retired(Duration::from_secs(10)), "a renderer thread did not finish");
    let _ = std::fs::remove_dir_all(&dir);
}

fn url_is_page(requests: &[(u32, String)]) -> bool {
    requests.iter().any(|(_, u)| u == "karui-test://page")
}


#[test]
fn closing_a_window_does_not_wait_for_its_renderer() {
    let dir = std::env::temp_dir().join(format!("karui-stuck-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("index.html");
    // A renderer stuck in synchronous JS for 2.5 s.
    std::fs::write(
        &page,
        "<html><body><script>const end = Date.now() + 2500; while (Date.now() < end) {}</script></body></html>",
    )
    .unwrap();
    let (events_tx, _events) = unbounded_channel();
    let mut core = HostCore::new(events_tx, std::sync::Arc::new(|_, _| {}));
    let mut ui = NoWindows;
    core.handle(
        UiCommand::CreateWindow {
            id: 1,
            web_contents_id: 5,
            options: json!({}),
            preload: None,
        },
        &mut ui,
    );
    core.handle(
        UiCommand::LoadUrl {
            web_contents_id: 5,
            url: format!("file://{}", page.display()),
        },
        &mut ui,
    );
    core.finish_loads(&mut ui);
    std::thread::sleep(Duration::from_millis(800));
    let start = Instant::now();
    core.handle(
        UiCommand::WindowOp {
            id: 1,
            op: karui_electron::WindowOp::Close,
        },
        &mut ui,
    );
    let took = start.elapsed();
    assert!(took < Duration::from_millis(50), "closing took {took:?}");
    drop(core);
    assert!(join_retired(Duration::from_secs(20)), "the renderer thread never finished");
    let _ = std::fs::remove_dir_all(&dir);
}

/// As in Electron: a page that can't be read fails its load (`did-fail-load`, a rejection); a
/// page whose script can't be read still loads (the load resolves) and its console logs the
/// error.
#[test]
fn load_file_of_unreadable_html_rejects() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/load-missing");
    let profile = std::env::temp_dir().join(format!("karui-load-missing-{}", std::process::id()));
    std::fs::create_dir_all(&profile).unwrap();
    // The app quits by itself: it never has a first screen.
    let run = run_karui(&app, &profile, "--exit-after-first-screen");
    let lines: Vec<&str> = run.lines.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(
        lines,
        [
            "did-fail-load -6 ERR_FILE_NOT_FOUND missing.html true",
            "rejected true loading=false",
            "resolved broken.html",
            "console error: Failed to load resource: net::ERR_FILE_NOT_FOUND (gone.js)",
            "main-exited code=0",
        ]
    );
    assert_eq!(run.exit, Some(0));
    let _ = std::fs::remove_dir_all(&profile);
}
