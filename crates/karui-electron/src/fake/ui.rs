use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::renderer::{self, Boot, Delivery, Renderer};
use crate::port::UiHandle;
use crate::protocol::{Bounds, DialogKind, UiCommand, UiEvent, WindowOp};
use crate::{renderer_user_script, RendererConfig};

/// The fake UI, running on its own thread until `quit` or until the JS side drops its port.
pub struct FakeUi;

/// One web contents: its preload, its page (when it has one) and what waits for it.
struct Contents {
    preload: Option<String>,
    renderer: Option<Renderer>,
    /// `ipcSend` payloads that arrived before the page's runtime existed, oldest first.
    queue: Vec<String>,
}

#[derive(Clone)]
struct Window {
    web_contents_id: u32,
    bounds: Bounds,
    visible: bool,
    focused: bool,
    maximized: bool,
    minimized: bool,
    full_screen: bool,
}

impl FakeUi {
    pub fn spawn(handle: UiHandle) -> JoinHandle<()> {
        std::thread::Builder::new()
            .name("fake-ui".into())
            .spawn(move || run(handle))
            .expect("spawning the fake UI thread")
    }
}

fn run(handle: UiHandle) {
    let mut windows: HashMap<u32, Window> = HashMap::new();
    let mut contents: HashMap<u32, Contents> = HashMap::new();
    while let Ok(command) = handle.commands.recv() {
        let events = match command {
            UiCommand::Start {} => vec![UiEvent::Ready {}],
            UiCommand::CreateWindow {
                id,
                web_contents_id,
                options,
                preload,
            } => {
                contents.insert(
                    web_contents_id,
                    Contents {
                        preload,
                        renderer: None,
                        queue: Vec::new(),
                    },
                );
                let number = |key: &str, default: i64| {
                    options.get(key).and_then(Value::as_i64).unwrap_or(default) as i32
                };
                let window = Window {
                    web_contents_id,
                    bounds: Bounds {
                        x: number("x", 0),
                        y: number("y", 0),
                        width: number("width", 800),
                        height: number("height", 600),
                    },
                    visible: options.get("show").and_then(Value::as_bool) != Some(false),
                    focused: false,
                    maximized: false,
                    minimized: false,
                    full_screen: false,
                };
                let state = state_of(id, &window);
                windows.insert(id, window);
                vec![state]
            }
            UiCommand::LoadUrl {
                web_contents_id,
                url,
            } => {
                let mut events = vec![UiEvent::DidStartLoading { web_contents_id }];
                let page = data_url_html(&url);
                match (contents.get_mut(&web_contents_id), page) {
                    (Some(c), Some(html)) => {
                        // A new page replaces the old one.
                        if let Some(old) = c.renderer.take() {
                            finish(old);
                        }
                        let preload = c.preload.as_deref().and_then(read_preload);
                        let nonce = nonce();
                        let boot = Boot {
                            web_contents_id,
                            user_script: renderer_user_script(&RendererConfig {
                                nonce: nonce.clone(),
                                web_contents_id,
                                preload,
                                platform: platform(),
                                frameless: false,
                            }),
                            nonce,
                            page_scripts: scripts_of(&html),
                            title: title_of(&html),
                        };
                        let page = renderer::spawn(boot, handle.events.clone());
                        // What was sent before the runtime existed is delivered first, in order.
                        for payload in c.queue.drain(..) {
                            let _ = page.deliveries.send(Delivery::Ipc(payload));
                        }
                        c.renderer = Some(page);
                        // The page itself sends DomReady, DidFinishLoad and FirstFrame.
                    }
                    _ => events.extend([
                        UiEvent::DomReady { web_contents_id },
                        UiEvent::DidFinishLoad { web_contents_id },
                        UiEvent::FirstFrame { web_contents_id },
                    ]),
                }
                events
            }
            UiCommand::IpcSend {
                web_contents_id,
                payload,
            } => {
                if let Some(c) = contents.get_mut(&web_contents_id) {
                    match &c.renderer {
                        Some(page) => {
                            let _ = page.deliveries.send(Delivery::Ipc(payload));
                        }
                        None => c.queue.push(payload),
                    }
                }
                Vec::new()
            }
            UiCommand::WindowOp {
                id,
                op: WindowOp::Destroy | WindowOp::Close,
            } => {
                if let Some(window) = windows.remove(&id) {
                    if let Some(c) = contents.remove(&window.web_contents_id) {
                        if let Some(page) = c.renderer {
                            finish(page);
                        }
                    }
                }
                vec![UiEvent::Closed { id }]
            }
            UiCommand::WindowOp { id, op } => match windows.get_mut(&id) {
                Some(window) => {
                    match op {
                        WindowOp::Show => {
                            window.visible = true;
                            window.focused = true;
                        }
                        WindowOp::Hide => {
                            window.visible = false;
                            window.focused = false;
                        }
                        WindowOp::Focus => window.focused = true,
                        WindowOp::Blur => window.focused = false,
                        WindowOp::Minimize => window.minimized = true,
                        WindowOp::Maximize => window.maximized = true,
                        WindowOp::Unmaximize => window.maximized = false,
                        WindowOp::Restore => {
                            if window.minimized {
                                window.minimized = false;
                            } else {
                                window.maximized = false;
                            }
                        }
                        WindowOp::Close | WindowOp::Destroy => {}
                    }
                    vec![state_of(id, window)]
                }
                None => Vec::new(),
            },
            UiCommand::SetFullScreen { id, on } => match windows.get_mut(&id) {
                Some(window) => {
                    window.full_screen = on;
                    vec![state_of(id, window)]
                }
                None => Vec::new(),
            },
            UiCommand::SetBounds { id, bounds } => match windows.get_mut(&id) {
                Some(window) => {
                    window.bounds = bounds;
                    vec![state_of(id, window)]
                }
                None => Vec::new(),
            },
            UiCommand::ProtocolResponse {
                request_id,
                status,
                headers,
                body,
            } => {
                renderer::answer_protocol(request_id, status, headers, body);
                Vec::new()
            }
            UiCommand::ShowDialog {
                request_id, kind, ..
            } => vec![fake_dialog(request_id, kind)],
            UiCommand::Quit { .. } => break,
            _ => Vec::new(),
        };
        for event in events {
            if handle.events.send(event).is_err() {
                return;
            }
        }
    }
    for c in contents.into_values() {
        if let Some(page) = c.renderer {
            finish(page);
        }
    }
    // Dropping `handle` closes the event channel: the JS pump ends.
}

/// Ends a page: closes its delivery channel and waits (briefly) for its thread.
fn finish(page: Renderer) {
    drop(page.deliveries);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !page.thread.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    if page.thread.is_finished() {
        let _ = page.thread.join();
    }
}

/// The answer to a dialog: `RUSTRON_FAKE_DIALOG` (JSON `{canceled, filePaths, filePath}`), or
/// cancelled when it is not set.
fn fake_dialog(request_id: u32, kind: DialogKind) -> UiEvent {
    let answer: Value = std::env::var("RUSTRON_FAKE_DIALOG")
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({ "canceled": true }));
    let canceled = answer
        .get("canceled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let file_paths = answer
        .get("filePaths")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let file_path = answer
        .get("filePath")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let _ = kind;
    UiEvent::DialogResult {
        request_id,
        canceled,
        file_paths,
        file_path,
    }
}

fn platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

fn nonce() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u8(1);
    format!("{:016x}", hasher.finish())
}

fn read_preload(path: &str) -> Option<(PathBuf, String)> {
    match std::fs::read_to_string(path) {
        Ok(source) => Some((PathBuf::from(path), source)),
        Err(err) => {
            eprintln!("Unable to load preload script: {path}: {err}");
            None
        }
    }
}

/// The HTML of a `data:text/html` URL.
fn data_url_html(url: &str) -> Option<String> {
    let rest = url.strip_prefix("data:")?;
    let (meta, body) = rest.split_once(',')?;
    if !meta.starts_with("text/html") {
        return None;
    }
    if meta.ends_with(";base64") {
        return None;
    }
    let bytes = body.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// The bodies of the page's inline `<script>` elements, in order.
fn scripts_of(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut scripts = Vec::new();
    let mut at = 0;
    while let Some(open) = lower[at..].find("<script") {
        let start = at + open;
        let Some(gt) = lower[start..].find('>') else {
            break;
        };
        let body = start + gt + 1;
        let Some(close) = lower[body..].find("</script") else {
            break;
        };
        scripts.push(html[body..body + close].to_owned());
        at = body + close + 1;
    }
    scripts
}

fn title_of(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title>")? + "<title>".len();
    let end = lower[start..].find("</title>")? + start;
    Some(html[start..end].to_owned())
}

fn state_of(id: u32, window: &Window) -> UiEvent {
    UiEvent::WindowState {
        id,
        bounds: window.bounds,
        maximized: window.maximized,
        minimized: window.minimized,
        full_screen: window.full_screen,
        focused: window.focused,
        visible: window.visible,
    }
}
