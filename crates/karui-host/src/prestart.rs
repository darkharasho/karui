//! Reading a page and starting its renderer ([`prepare_page`]), which never happens on the UI
//! thread, and doing it before the UI thread even handles the load.
//!
//! The UI thread spends its first ~200 ms creating the window and the GPU device while the main
//! process (on its own thread) has already asked for the page. [`Prestarter`] watches the command
//! stream on its way to the UI thread and starts the renderer for a `LoadUrl` at once, on the
//! forwarder thread. `HostCore::load_url` then adopts the [`PreparedPage`] instead of preparing
//! one (on a thread of its own). The UI thread only ever takes the map lock briefly; file reads
//! happen outside it, and it is held for no more than starting the renderer's threads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use karui_electron::{renderer_user_script, RendererConfig, UiCommand, UiEvent, WindowOp};
use karui_renderer::{
    page_scripts_from_html, spawn, RendererBoot, RendererHandle, RendererOutput,
};
use karui_tree::StyleTable;
use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::commands::{Deliver, PageKey, file_url_path, nonce, platform, read_preload, retire};
use crate::layout_store::LayoutStore;

/// A page whose renderer is running but which no window has adopted yet.
pub struct PreparedPage {
    /// The load this page is for; its renderer's output carries it.
    pub key: PageKey,
    pub url: String,
    /// The `innerWidth` and `innerHeight` its renderer started with.
    pub viewport: (f32, f32),
    pub renderer: Option<RendererHandle>,
    pub styles: StyleTable,
    /// Renderer outputs that arrived before the page was adopted, replayed in order on adoption.
    pub early: Vec<RendererOutput>,
    /// `karui-styles.json` was there but did not parse (the caller counts it as an error).
    pub styles_failed: bool,
    /// The page's layout, shared with its renderer (`karuiLayout`) and, once adopted, its view.
    pub layout: LayoutStore,
    /// Holds the renderer's IPC until the page is adopted.
    gate: Arc<IpcGate>,
}

impl PreparedPage {
    /// The page was adopted: sends the IPC it held, in order, and passes the rest straight on.
    /// The caller has already told the main process the page started loading.
    pub(crate) fn open_ipc(&self) {
        self.gate.open();
    }
}

enum GateState {
    Held(Vec<UiEvent>),
    Open,
    Discarded,
}

/// Between a prestarted renderer and the IPC tap: a renderer must not reach the main process
/// before its page started loading (Electron never allows that), and a prestart that is dropped
/// must leave nothing behind.
struct IpcGate {
    state: Mutex<GateState>,
    sink: UnboundedSender<UiEvent>,
}

impl IpcGate {
    fn pass(&self, event: UiEvent) {
        let mut state = self.state.lock().unwrap();
        match &mut *state {
            GateState::Held(held) => held.push(event),
            GateState::Open => {
                let _ = self.sink.send(event);
            }
            GateState::Discarded => {}
        }
    }

    fn open(&self) {
        let mut state = self.state.lock().unwrap();
        if let GateState::Held(held) = std::mem::replace(&mut *state, GateState::Open) {
            for event in held {
                let _ = self.sink.send(event);
            }
        }
    }

    fn discard(&self) {
        *self.state.lock().unwrap() = GateState::Discarded;
    }
}

impl Drop for PreparedPage {
    /// A prestart nobody adopted retires its renderer, so `join_retired` still sees the thread.
    fn drop(&mut self) {
        // An adopted page has had its renderer taken out; only an unadopted one is discarded.
        if let Some(handle) = self.renderer.take() {
            self.gate.discard();
            retire(handle);
        }
    }
}

#[derive(Debug)]
pub enum PageError {
    /// Not a `file://` URL.
    NotAFile,
    Read(String),
    Scripts(String),
}

/// The app's `userData` folder, where pages keep `Local Storage/karui.json`.
static USER_DATA: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Sets the folder that pages' `localStorage` lives under (`<dir>/Local Storage/karui.json`);
/// with none set, a page's `localStorage` lasts only as long as the page. The host sets it from
/// the app's `package.json` (what `app.getPath('userData')` is until the app moves it).
pub fn set_user_data_dir(dir: PathBuf) {
    *USER_DATA.lock().unwrap() = Some(dir);
}

/// Which thread ran each `prepare_page` or prestart, by web contents (for tests).
#[cfg(feature = "test-support")]
static PREPARE_THREADS: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());

/// The names of the threads that read pages for `wc`, oldest first.
#[cfg(feature = "test-support")]
pub fn prepare_threads(wc: u32) -> Vec<String> {
    let all = PREPARE_THREADS.lock().unwrap();
    all.iter().filter(|(of, _)| *of == wc).map(|(_, name)| name.clone()).collect()
}

/// Reads `url`'s page, starts its renderer and loads its style table. `preload` is the preload
/// script's path. The caller reports (and counts) errors. This reads files: not for the UI thread.
pub fn prepare_page(
    key: PageKey,
    url: &str,
    preload: Option<&str>,
    viewport: (f32, f32),
    ipc_tap: UnboundedSender<UiEvent>,
    deliver: Deliver,
) -> Result<PreparedPage, PageError> {
    let files = read_page(key.wc, url, preload)?;
    Ok(start_page(key, files, viewport, ipc_tap, deliver))
}

/// What a page is made of, read from disk.
struct PageFiles {
    url: String,
    page_scripts: Vec<String>,
    title: Option<String>,
    preload: Option<(PathBuf, String)>,
    styles: StyleTable,
    styles_failed: bool,
}

fn read_page(wc: u32, url: &str, preload: Option<&str>) -> Result<PageFiles, PageError> {
    #[cfg(feature = "test-support")]
    PREPARE_THREADS.lock().unwrap().push((wc, std::thread::current().name().unwrap_or_default().to_owned()));
    #[cfg(not(feature = "test-support"))]
    let _ = wc;
    let path = file_url_path(url).ok_or(PageError::NotAFile)?;
    let html = std::fs::read_to_string(&path)
        .map_err(|err| PageError::Read(format!("{}: {err}", path.display())))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let (page_scripts, title) = page_scripts_from_html(&html, base)
        .map_err(|err| PageError::Scripts(format!("{}: {err:#}", path.display())))?;
    let title = title.map(|t| crate::markdown::decode_entities(&t));
    let preload = preload.and_then(read_preload);
    let styles_path = base.join("karui-styles.json");
    let mut styles_failed = false;
    let styles = match std::fs::read_to_string(&styles_path) {
        Ok(json) => StyleTable::from_json(&json).unwrap_or_else(|err| {
            eprintln!("karui: {}: {err}", styles_path.display());
            styles_failed = true;
            crate::commands::empty_styles()
        }),
        Err(err) => {
            eprintln!("karui: no karui-styles.json next to {}: {err}", path.display());
            crate::commands::empty_styles()
        }
    };
    Ok(PageFiles { url: url.to_owned(), page_scripts, title, preload, styles, styles_failed })
}

/// Starts the renderer of a page that has been read. Only spawns threads.
fn start_page(
    key: PageKey,
    files: PageFiles,
    viewport: (f32, f32),
    ipc_tap: UnboundedSender<UiEvent>,
    deliver: Deliver,
) -> PreparedPage {
    let PageFiles { url, page_scripts, title, preload, styles, styles_failed } = files;
    let wc = key.wc;
    let nonce = nonce();
    let layout = LayoutStore::new();
    let boot = RendererBoot {
        web_contents_id: wc,
        user_script: renderer_user_script(&RendererConfig {
            nonce: nonce.clone(),
            web_contents_id: wc,
            preload,
            platform: platform(),
            frameless: true,
        }),
        nonce,
        page_scripts,
        title,
        viewport,
        platform: platform(),
        layout: Some(Arc::new(layout.clone())),
        storage_path: USER_DATA.lock().unwrap().as_ref().map(|d| d.join("Local Storage").join("karui.json")),
    };
    // The renderer talks to the main process through the gate; a thread moves its events along.
    let gate = Arc::new(IpcGate { state: Mutex::new(GateState::Held(Vec::new())), sink: ipc_tap });
    let (gated, mut held) = unbounded_channel::<UiEvent>();
    let relay = Arc::clone(&gate);
    std::thread::Builder::new()
        .name(format!("karui-gate-{wc}"))
        .spawn(move || {
            // Ends when the renderer (the only sender) is gone.
            while let Some(event) = held.blocking_recv() {
                relay.pass(event);
            }
        })
        .expect("spawning the IPC gate thread");
    let renderer = spawn(boot, gated, Box::new(move |out| deliver(key, out)));
    PreparedPage {
        key,
        url,
        viewport,
        renderer: Some(renderer),
        styles,
        early: Vec::new(),
        styles_failed,
        layout,
        gate,
    }
}

/// Prestarted pages by web contents id. The UI thread and the forwarder share it.
pub type Prestarted = Arc<Mutex<HashMap<u32, PreparedPage>>>;

/// What the forwarder needs to prestart pages (from `HostCore::enable_prestart`).
pub struct PrestartParts {
    pub ipc_tap: UnboundedSender<UiEvent>,
    pub deliver: Deliver,
    pub map: Prestarted,
}

/// Watches commands on their way to the UI thread and starts renderers early.
pub struct Prestarter {
    parts: PrestartParts,
    /// `wc` -> (preload path, window width and height) from `CreateWindow`.
    windows: HashMap<u32, (Option<String>, (f32, f32))>,
    /// window id -> web contents id, to forget a window when it closes.
    window_ids: HashMap<u32, u32>,
}

impl Prestarter {
    pub fn new(parts: PrestartParts) -> Prestarter {
        Prestarter { parts, windows: HashMap::new(), window_ids: HashMap::new() }
    }

    pub fn observe(&mut self, cmd: &UiCommand) {
        match cmd {
            UiCommand::CreateWindow { id, web_contents_id, options, preload } => {
                let number = |key: &str, default: f32| {
                    options.get(key).and_then(Value::as_i64).map_or(default, |v| v as f32)
                };
                self.window_ids.insert(*id, *web_contents_id);
                self.windows.insert(
                    *web_contents_id,
                    (preload.clone(), (number("width", 800.0), number("height", 600.0))),
                );
            }
            UiCommand::LoadUrl { web_contents_id: wc, url } => {
                let Some((preload, viewport)) = self.windows.get(wc) else { return };
                if !url.starts_with("file://") {
                    return;
                }
                // One page waits per web contents: it is for the oldest load the UI has not
                // handled, and a later one must not replace it.
                if self.parts.map.lock().unwrap().contains_key(wc) {
                    return;
                }
                // No lock is held while the page is read. An error is reported by the UI's
                // own attempt.
                let Ok(files) = read_page(*wc, url, preload.as_deref()) else {
                    return;
                };
                if std::env::var_os("KARUI_TRACE").is_some() {
                    eprintln!("prestart: wc={wc} {url}");
                }
                // The page is in the map before the UI can look for its renderer's output.
                let mut map = self.parts.map.lock().unwrap();
                let page = start_page(
                    PageKey::next(*wc),
                    files,
                    *viewport,
                    self.parts.ipc_tap.clone(),
                    Arc::clone(&self.parts.deliver),
                );
                map.insert(*wc, page);
            }
            UiCommand::WindowOp { id, op: WindowOp::Destroy | WindowOp::Close } => {
                // A window's id and its web contents id are separate; forget the window's.
                if let Some(wc) = self.window_ids.remove(id) {
                    self.windows.remove(&wc);
                }
            }
            _ => {}
        }
    }
}
