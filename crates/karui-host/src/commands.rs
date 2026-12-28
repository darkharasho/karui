//! `HostCore`: what the host does with the main process's `UiCommand`s and with what the
//! renderers report. GPUI mode and headless mode share it; each supplies a [`WindowBackend`].
//!
//! Everything here runs on the host's UI thread. Renderers run on their own threads; their
//! output comes back through the `deliver` function given to [`HostCore::new`], which the host
//! must route to [`HostCore::on_renderer_output`] on the UI thread. A page that was not
//! prestarted is read on a thread of its own; the host routes what that produces
//! ([`HostCore::set_prepared_sink`]) to [`HostCore::page_prepared`] the same way.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use karui_electron::{Bounds, EditCommand, UiCommand, UiEvent, WindowOp};
use karui_renderer::{
    RendererHandle, RendererInput, RendererOutput,
};
use karui_tree::{decode_batch, StyleTable, Tree};
use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::images::ImageLoader;
use crate::layout_store::LayoutStore;
use crate::prestart::{PageError, PreparedPage, PrestartParts, Prestarted, prepare_page};

/// A change the page asked for on a node (`el.focus()`, `el.blur()`, `el.select()`, putting a
/// controlled input's value back, `el.scrollTop = y`, `el.scrollIntoView()`).
#[derive(Clone, Debug, PartialEq)]
pub enum NodeFocus {
    Focus(u64),
    Blur(u64),
    Select(u64),
    /// Input `id` shows this value again (React DOM's restoreControlledState).
    Restore(u64, String),
    /// Text field `id`: the page kept this value for the `input` event with this number.
    Answer(u64, u64, String),
    /// Checkbox or radio `id` shows this state again (restoreControlledState for `checked`).
    RestoreChecked(u64, bool),
    /// Scroll container `id` scrolls to this offset from its top (CSS px).
    ScrollTop(u64, f32),
    /// The scroll containers around `id` scroll so its top shows.
    ScrollIntoView(u64),
    /// The page's answer to the `mousedown` numbered so: whether it prevented the default.
    /// Unprevented, the focus change the press asked for happens now.
    Press(u64, bool),
    /// Tab (`1`) or Shift+Tab (`-1`) the page did not prevent: focus moves along the Tab order.
    FocusNext(i8),
    /// `el.open = x`, `show()` or `close()` on a `<details>` or `<dialog>`: it shows this state.
    /// The flag is set by `dialog.close()`, which makes the host send `close`.
    SetOpen(u64, bool, bool),
}

/// What the page asked of the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardRequest {
    Write(String),
    Read,
}

/// How a backend answers a [`ClipboardRequest`].
#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardAnswer {
    Now(Option<String>),
    /// The backend answers through [`HostCore::clipboard_answer`] once it can.
    Later,
}

/// What a host window system does for [`HostCore`].
pub trait WindowBackend {
    /// A window was created (`options` are the `BrowserWindow` options).
    fn create(&mut self, id: u32, wc: u32, options: &Value);
    fn op(&mut self, id: u32, op: WindowOp);
    /// The title of window `id` changed.
    fn set_title(&mut self, _id: u32, _title: String) {}
    /// The tree of web contents `wc` changed: the nodes in `touched` (see [`Applied::touched`])
    /// and the page-wide inputs in `cascade` (see [`Applied::cascade`]).
    ///
    /// [`Applied::touched`]: karui_tree::Applied::touched
    /// [`Applied::cascade`]: karui_tree::Applied::cascade
    fn batch_applied(&mut self, wc: u32, touched: &[u64], cascade: karui_tree::Cascade);
    fn quit(&mut self, code: i32);
    /// `page` asked to focus, blur or select a node. The node may be gone by now, and so may
    /// the page (a reload): node ids start again with each.
    fn node_focus(&mut self, _page: PageKey, _op: NodeFocus) {}
    /// Run an editing command (`webContents.copy()` and the like) on what has focus in `wc`.
    fn edit(&mut self, _wc: u32, _command: EditCommand) {}
    /// The page of `wc` uses the clipboard. Returns the answer when it is known at once (the
    /// clipboard's text for a read, `None` for a write or an empty clipboard); a backend that
    /// answers later returns `None` from here and calls [`HostCore::clipboard_answer`] itself.
    /// The default has no clipboard: writes are dropped and reads are empty.
    fn clipboard(&mut self, _wc: u32, _local_id: u32, _request: ClipboardRequest) -> ClipboardAnswer {
        ClipboardAnswer::Now(None)
    }
    /// Show a file dialog (`dialog.showOpenDialog` / `showSaveDialog`). Returns the answer when
    /// it is known at once; a backend that shows a picker returns `None` and sends
    /// `UiEvent::DialogResult` itself when the user is done. The default has no pickers: every
    /// dialog is canceled.
    fn dialog(&mut self, request: crate::dialog::DialogRequest) -> Option<UiEvent> {
        Some(crate::dialog::canceled(request.request_id()))
    }
    /// A link the user clicked (`http:`, `https:` or `mailto:` only; the core checks): hand it to
    /// the desktop, as `shell.openExternal` does.
    fn open_external(&mut self, url: &str) {
        if let Err(err) = karui_electron::open_external(url) {
            eprintln!("karui: opening a link: {err}");
        }
    }
}

/// Who asked for a protocol request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asker {
    Renderer { key: PageKey, local_id: u32 },
    Image,
}

/// Lets a worker thread make protocol requests for images: `reserve` an id (so the answer finds
/// its owner whenever it arrives), then `send` the request to the main process.
#[derive(Clone)]
pub struct ProtocolPort {
    requests: Arc<Mutex<HashMap<u32, Asker>>>,
    next: Arc<AtomicU32>,
    events: UnboundedSender<UiEvent>,
}

impl ProtocolPort {
    pub fn reserve(&self) -> u32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.requests.lock().unwrap().insert(id, Asker::Image);
        id
    }

    pub fn send(&self, request_id: u32, url: &str) {
        let _ = self.events.send(UiEvent::ProtocolRequest {
            request_id,
            url: url.to_owned(),
            method: "GET".into(),
            headers: Vec::new(),
        });
    }
}

/// A protocol answer for an image request (`next_protocol_request`).
#[derive(Debug, PartialEq, Eq)]
pub struct ImageResponse {
    pub request_id: u32,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

struct Page {
    key: PageKey,
    renderer: Option<RendererHandle>,
    tree: Tree,
    /// Tailwind classes -> decls, from `karui-styles.json` next to the page's `index.html`.
    styles: StyleTable,
    /// What the window drew, for the renderer's synchronous reads.
    layout: LayoutStore,
    /// Batches from the renderer so far; the view stamps each frame it publishes with it.
    generation: u64,
    /// The folder of the page's `index.html`: what `<img src>` paths resolve against.
    dir: Option<PathBuf>,
    /// Which install this is (see [`HostCore::page_install`]).
    install: u64,
}

/// A number for a page install: each install gets a new one (static pages reuse their key).
fn next_install() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A table with no classes: pages without a `karui-styles.json` draw unstyled.
pub(crate) fn empty_styles() -> StyleTable {
    StyleTable::from_json(r#"{"classes":{}}"#).expect("an empty table parses")
}

impl Page {
    fn send(&self, input: RendererInput) {
        if let Some(renderer) = &self.renderer {
            let _ = renderer.inputs.send(input);
        }
    }
}

impl Drop for Page {
    /// Closes the renderer's inputs, which ends its runtime, and retires its thread. Nothing
    /// waits here (the UI thread never blocks on JS); `join_retired` does, at shutdown.
    fn drop(&mut self) {
        if let Some(handle) = self.renderer.take() {
            retire(handle);
        }
    }
}

/// Closes `handle`'s inputs (ending its runtime) and parks its thread until `join_retired`.
pub(crate) fn retire(handle: RendererHandle) {
    let RendererHandle { inputs, thread } = handle;
    drop(inputs);
    RETIRED.lock().unwrap().push(thread);
}

/// Names of the renderer threads waiting to be joined (a test diagnostic).
pub fn retired_renderers() -> Vec<String> {
    RETIRED
        .lock()
        .unwrap()
        .iter()
        .filter_map(|t| t.thread().name().map(str::to_owned))
        .collect()
}

/// Renderer threads whose pages are gone, until `join_retired` joins them.
static RETIRED: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Waits (up to `timeout`) for every retired renderer thread to finish and joins it. A runtime
/// still unwinding when the process exits crashes SpiderMonkey's static destructors, so a host
/// calls this before it leaves. Returns false if some thread outlived the timeout.
pub fn join_retired(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let mut retired = RETIRED.lock().unwrap();
        let (done, running): (Vec<_>, Vec<_>) = retired.drain(..).partition(|t| t.is_finished());
        *retired = running;
        let left = retired.len();
        drop(retired);
        for thread in done {
            let _ = thread.join();
        }
        if left == 0 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Contents {
    window_id: u32,
    preload: Option<String>,
    page: Option<Page>,
    /// The load being prepared on its own thread; `page` stays shown until it arrives.
    pending: Option<Pending>,
    /// `IpcSend` payloads that arrived before the renderer existed, oldest first.
    queue: Vec<String>,
}

struct Window {
    web_contents_id: u32,
    bounds: Bounds,
    visible: bool,
    focused: bool,
    maximized: bool,
    minimized: bool,
    full_screen: bool,
}

/// One load of one web contents: what tells its renderer's output from that of the page it
/// replaces, or was replaced by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub wc: u32,
    pub page: u64,
}

impl PageKey {
    /// The key of a new load of `wc`. Numbers only go up, and none is 0.
    pub fn next(wc: u32) -> PageKey {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        PageKey { wc, page: NEXT.fetch_add(1, Ordering::Relaxed) }
    }

    /// The key of the page [`HostCore::attach_static_page`] gives `wc`.
    pub const fn static_page(wc: u32) -> PageKey {
        PageKey { wc, page: 0 }
    }
}

pub type Deliver = Arc<dyn Fn(PageKey, RendererOutput) + Send + Sync>;

/// Where a load thread puts what it prepared (see [`HostCore::set_prepared_sink`]).
pub type PreparedSink = Arc<dyn Fn(PageKey, Result<PreparedPage, PageError>) + Send + Sync>;

struct Pending {
    key: PageKey,
    url: String,
    /// Output of its renderer that came before the page did.
    early: Vec<RendererOutput>,
}

/// `net::ERR_FILE_NOT_FOUND`, what `did-fail-load` reports for a page that can't be read.
const ERR_FILE_NOT_FOUND: i32 = -6;

pub struct HostCore {
    events: UnboundedSender<UiEvent>,
    deliver: Deliver,
    /// Renderers' own events (IPC) pass through a tap that records channel names.
    ipc_tap: UnboundedSender<UiEvent>,
    channels: Arc<Mutex<Vec<String>>>,
    windows: HashMap<u32, Window>,
    contents: HashMap<u32, Contents>,
    next_request: Arc<AtomicU32>,
    requests: Arc<Mutex<HashMap<u32, Asker>>>,
    image_responses: Vec<ImageResponse>,
    /// The app's own URL schemes (`RegisterSchemes`), which the main process answers.
    schemes: Vec<String>,
    /// Loaders waiting on answers to image requests; with none, answers queue up for
    /// `take_image_responses`.
    image_loaders: Vec<Weak<ImageLoader>>,
    errors: usize,
    /// Pages load without a renderer runtime (the bench's baseline).
    no_renderer: bool,
    /// Pages whose renderer started before the load (see `prestart.rs`); `None` unless enabled.
    prestarted: Option<Prestarted>,
    /// Renderers this core started itself (not adopted from a prestart).
    spawned: usize,
    prepared: PreparedSink,
    /// What the default sink collected, for [`HostCore::finish_loads`].
    #[cfg(feature = "test-support")]
    prepared_inbox: std::sync::mpsc::Receiver<(PageKey, Result<PreparedPage, PageError>)>,
    /// Load threads whose result has not come back to [`HostCore::page_prepared`].
    loading: usize,
}

impl HostCore {
    /// `events` goes to the main process. `deliver(wc, output)` is called from renderer threads.
    pub fn new(events: UnboundedSender<UiEvent>, deliver: Deliver) -> HostCore {
        let (ipc_tap, mut tapped) = unbounded_channel::<UiEvent>();
        let channels = Arc::new(Mutex::new(Vec::new()));
        let (out, seen) = (events.clone(), Arc::clone(&channels));
        std::thread::Builder::new()
            .name("karui-ipc-tap".into())
            .spawn(move || {
                while let Some(event) = tapped.blocking_recv() {
                    if let UiEvent::Ipc { payload, .. } = &event
                        && let Some(channel) = ipc_channel(payload)
                    {
                        let mut seen = seen.lock().unwrap();
                        if !seen.contains(&channel) {
                            seen.push(channel);
                        }
                    }
                    if out.send(event).is_err() {
                        break;
                    }
                }
            })
            .expect("spawning the IPC tap thread");
        // Until the host sets its own sink, results wait here; without test support they are
        // dropped, which retires their renderers.
        let (inbox_tx, inbox) = std::sync::mpsc::channel();
        #[cfg(not(feature = "test-support"))]
        drop(inbox);
        let inbox_tx = Mutex::new(inbox_tx);
        HostCore {
            prepared: Arc::new(move |key, result| {
                let _ = inbox_tx.lock().unwrap().send((key, result));
            }),
            #[cfg(feature = "test-support")]
            prepared_inbox: inbox,
            loading: 0,
            events,
            deliver,
            ipc_tap,
            channels,
            windows: HashMap::new(),
            contents: HashMap::new(),
            next_request: Arc::new(AtomicU32::new(1)),
            requests: Arc::default(),
            image_responses: Vec::new(),
            schemes: Vec::new(),
            image_loaders: Vec::new(),
            errors: 0,
            no_renderer: false,
            prestarted: None,
            spawned: 0,
        }
    }

    /// Lets a forwarder thread start pages' renderers ahead of `LoadUrl`; `load_url` adopts them.
    /// Not for `--no-renderer` mode.
    pub fn enable_prestart(&mut self) -> PrestartParts {
        let map = Prestarted::default();
        self.prestarted = Some(Arc::clone(&map));
        PrestartParts { ipc_tap: self.ipc_tap.clone(), deliver: Arc::clone(&self.deliver), map }
    }

    /// Sets where load threads put their results; the host passes each to
    /// [`HostCore::page_prepared`] on the UI thread.
    pub fn set_prepared_sink(&mut self, sink: PreparedSink) {
        self.prepared = sink;
    }

    /// How many load threads have yet to be heard from.
    pub fn loads_outstanding(&self) -> usize {
        self.loading
    }

    /// Waits for every load thread and takes in what it prepared, as a host's loop would.
    #[cfg(feature = "test-support")]
    pub fn finish_loads(&mut self, ui: &mut dyn WindowBackend) -> Vec<UiEvent> {
        let mut events = Vec::new();
        while self.loading > 0 {
            let (key, result) = self.prepared_inbox.recv_timeout(Duration::from_secs(20)).expect("a page load");
            events.extend(self.page_prepared(key, result, ui));
        }
        events
    }

    /// Which install `wc`'s page is: a new number each time a page is put in (a load, or
    /// [`HostCore::attach_static_page`] again), unlike the static page's key.
    pub fn page_install(&self, wc: u32) -> Option<u64> {
        self.contents.get(&wc)?.page.as_ref().map(|p| p.install)
    }

    /// The load whose page `wc` shows.
    pub fn page_key(&self, wc: u32) -> Option<PageKey> {
        self.contents.get(&wc)?.page.as_ref().map(|p| p.key)
    }

    /// How many renderers this core started itself (adopted prestarts don't count).
    pub fn renderers_spawned(&self) -> usize {
        self.spawned
    }

    /// The prestart map, if enabled.
    pub fn prestart_map(&self) -> Option<Prestarted> {
        self.prestarted.clone()
    }

    /// Takes (and so ends the life of, if dropped) the prestarted page of `wc`.
    fn take_prestarted(&self, wc: u32) -> Option<PreparedPage> {
        self.prestarted.as_ref()?.lock().unwrap().remove(&wc)
    }

    /// With `true`, `loadURL` and `loadFile` finish without starting a renderer runtime: the main
    /// process runs and the window opens, but nothing runs the page.
    pub fn set_no_renderer(&mut self, on: bool) {
        self.no_renderer = on;
    }

    pub fn tree(&self, wc: u32) -> Option<&Tree> {
        self.contents.get(&wc)?.page.as_ref().map(|p| &p.tree)
    }

    /// The tree and style table of `wc`'s page, for the view to draw.
    pub fn page_mut(&mut self, wc: u32) -> Option<(&Tree, &mut StyleTable)> {
        let page = self.contents.get_mut(&wc)?.page.as_mut()?;
        Some((&page.tree, &mut page.styles))
    }

    /// The folder of `wc`'s page (where its `index.html` is), for resolving image paths.
    pub fn page_dir(&self, wc: u32) -> Option<PathBuf> {
        self.contents.get(&wc)?.page.as_ref()?.dir.clone()
    }

    /// Sets the folder image paths of `wc`'s page resolve against (tests and tools that draw a
    /// tree without a page file).
    pub fn set_page_dir(&mut self, wc: u32, dir: PathBuf) {
        if let Some(page) = self.contents.get_mut(&wc).and_then(|c| c.page.as_mut()) {
            page.dir = Some(dir);
        }
    }

    /// The layout store of `wc`'s page.
    pub fn layout_store(&self, wc: u32) -> Option<LayoutStore> {
        self.contents.get(&wc)?.page.as_ref().map(|p| p.layout.clone())
    }

    /// How many batches `wc`'s page has sent (the generation a frame of its tree publishes).
    pub fn layout_generation(&self, wc: u32) -> Option<u64> {
        self.contents.get(&wc)?.page.as_ref().map(|p| p.generation)
    }

    /// Gives `wc` (shown in window `window_id`) a page that has no renderer, holding `tree`.
    /// For tests and tools that draw a tree without running a page.
    pub fn attach_static_page(&mut self, wc: u32, window_id: u32, tree: Tree, styles: StyleTable) {
        self.contents.insert(
            wc,
            Contents {
                window_id,
                preload: None,
                pending: None,
                page: Some(Page { key: PageKey::static_page(wc), renderer: None, tree, styles, layout: LayoutStore::new(), generation: 0, dir: None, install: next_install() }),
                queue: Vec::new(),
            },
        );
    }

    /// Answers a clipboard request of `wc`'s page (see [`WindowBackend::clipboard`]).
    pub fn clipboard_answer(&self, wc: u32, local_id: u32, text: Option<String>) {
        if let Some(page) = self.contents.get(&wc).and_then(|c| c.page.as_ref()) {
            page.send(RendererInput::Clipboard { local_id, text });
        }
    }

    /// Sends a host event (JSON) to the page of `wc`.
    pub fn send_event(&self, wc: u32, json: String) {
        if let Some(page) = self.contents.get(&wc).and_then(|c| c.page.as_ref()) {
            page.send(RendererInput::Event(json));
        }
    }

    /// Tells the renderer of `wc`'s page to run a shrinking GC (a no-op without a renderer).
    /// Only sends: the GC runs on the renderer's own thread.
    pub fn gc_hint(&self, wc: u32) {
        if let Some(page) = self.contents.get(&wc).and_then(|c| c.page.as_ref()) {
            page.send(RendererInput::GcHint);
        }
    }

    /// The window's real state changed (the user resized or maximized it, or focus moved): tells
    /// the main process, and the page when the size changed. Returns whether anything changed.
    pub fn window_changed(&mut self, id: u32, width: i32, height: i32, maximized: bool, focused: bool) -> bool {
        let Some(window) = self.windows.get_mut(&id) else {
            return false;
        };
        let resized = window.bounds.width != width || window.bounds.height != height;
        if !resized && window.maximized == maximized && window.focused == focused {
            return false;
        }
        window.bounds.width = width;
        window.bounds.height = height;
        window.maximized = maximized;
        window.focused = focused;
        let (wc, state) = (window.web_contents_id, state_of(id, window));
        let _ = self.events.send(state);
        if resized {
            self.send_event(wc, resize_event(width, height));
        }
        true
    }

    /// The window that shows web contents `wc`.
    pub fn window_of(&self, wc: u32) -> Option<u32> {
        self.contents.get(&wc).map(|c| c.window_id)
    }

    /// Sends `command` to the view of window `window_id`, which runs it on what has focus
    /// ([`crate::view::WindowView::edit`]). A window that does not exist is ignored.
    pub fn edit(&self, window_id: u32, command: EditCommand, ui: &mut dyn WindowBackend) {
        if let Some((&wc, _)) = self.contents.iter().find(|(_, c)| c.window_id == window_id) {
            ui.edit(wc, command);
        }
    }

    /// Closes every window and page (the renderer threads are retired, not joined).
    pub fn close_all(&mut self) {
        self.windows.clear();
        self.contents.clear();
        if let Some(map) = &self.prestarted {
            // Dropped after the lock is released: each drop retires a renderer thread.
            let dropped: Vec<_> = map.lock().unwrap().drain().collect();
            drop(dropped);
        }
    }

    /// Renderer errors and rejected batches so far.
    pub fn error_count(&self) -> usize {
        self.errors
    }

    /// The IPC channels the pages used, first use first.
    pub fn ipc_channels(&self) -> Vec<String> {
        self.channels.lock().unwrap().clone()
    }

    /// A protocol request of the host's own (an image): the id its `ProtocolResponse` carries.
    /// The request goes to the main process.
    pub fn next_protocol_request(&mut self, url: String) -> u32 {
        let request_id = self.new_request(Asker::Image);
        let _ = self.events.send(UiEvent::ProtocolRequest {
            request_id,
            url,
            method: "GET".into(),
            headers: Vec::new(),
        });
        request_id
    }

    /// The URL schemes the app registered (`protocol.registerSchemesAsPrivileged`).
    pub fn image_schemes(&self) -> Vec<String> {
        self.schemes.clone()
    }

    /// Routes answers to image requests to `loader` (for the ids it asked for).
    pub fn attach_image_loader(&mut self, loader: &Arc<ImageLoader>) {
        self.image_loaders.retain(|l| l.strong_count() > 0);
        self.image_loaders.push(Arc::downgrade(loader));
    }

    /// Answers to `next_protocol_request`s that have arrived, oldest first.
    pub fn take_image_responses(&mut self) -> Vec<ImageResponse> {
        std::mem::take(&mut self.image_responses)
    }

    /// A handle image workers use to ask the main process for the body of an app-scheme image
    /// when they start the job (not when it is queued).
    pub fn protocol_port(&self) -> ProtocolPort {
        ProtocolPort {
            requests: Arc::clone(&self.requests),
            next: Arc::clone(&self.next_request),
            events: self.events.clone(),
        }
    }

    fn new_request(&mut self, asker: Asker) -> u32 {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed);
        self.requests.lock().unwrap().insert(id, asker);
        id
    }

    /// Runs a command from the main process; returns the events to send back at once.
    pub fn handle(&mut self, cmd: UiCommand, ui: &mut dyn WindowBackend) -> Vec<UiEvent> {
        match cmd {
            UiCommand::Start {} => vec![UiEvent::Ready {}],
            UiCommand::CreateWindow {
                id,
                web_contents_id,
                options,
                preload,
            } => {
                self.contents.insert(
                    web_contents_id,
                    Contents {
                        window_id: id,
                        preload,
                        page: None,
                        pending: None,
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
                self.windows.insert(id, window);
                ui.create(id, web_contents_id, &options);
                vec![state]
            }
            UiCommand::LoadUrl {
                web_contents_id,
                url,
            } => self.load_url(web_contents_id, &url, ui),
            UiCommand::IpcSend {
                web_contents_id,
                payload,
            } => {
                if let Some(c) = self.contents.get_mut(&web_contents_id) {
                    match &c.page {
                        Some(page) => page.send(RendererInput::Ipc(payload)),
                        None => c.queue.push(payload),
                    }
                }
                Vec::new()
            }
            UiCommand::WindowOp {
                id,
                op: op @ (WindowOp::Destroy | WindowOp::Close),
            } => {
                if let Some(window) = self.windows.remove(&id) {
                    // Dropping the page drops the renderer's inputs, which ends its thread.
                    self.contents.remove(&window.web_contents_id);
                    drop(self.take_prestarted(window.web_contents_id));
                }
                ui.op(id, op);
                vec![UiEvent::Closed { id }]
            }
            UiCommand::WindowOp { id, op } => {
                let Some(window) = self.windows.get_mut(&id) else {
                    return Vec::new();
                };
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
                let state = state_of(id, window);
                ui.op(id, op);
                vec![state]
            }
            UiCommand::SetFullScreen { id, on } => match self.windows.get_mut(&id) {
                Some(window) => {
                    window.full_screen = on;
                    vec![state_of(id, window)]
                }
                None => Vec::new(),
            },
            UiCommand::SetBounds { id, bounds } => match self.windows.get_mut(&id) {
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
                let asker = self.requests.lock().unwrap().remove(&request_id);
                match asker {
                    Some(Asker::Renderer { key, local_id }) => {
                        // A later page numbers its requests from the start again.
                        let page = self.contents.get(&key.wc).and_then(|c| c.page.as_ref());
                        if let Some(page) = page.filter(|p| p.key == key) {
                            page.send(RendererInput::Protocol {
                                local_id,
                                status,
                                headers,
                                body,
                            });
                        }
                    }
                    Some(Asker::Image) => {
                        let owner = self
                            .image_loaders
                            .iter()
                            .filter_map(Weak::upgrade)
                            .find(|l| l.owns_request(request_id));
                        match owner {
                            Some(loader) => loader.answer_protocol(request_id, status, body),
                            None => self.image_responses.push(ImageResponse {
                                request_id,
                                status,
                                headers,
                                body,
                            }),
                        }
                    }
                    None => {}
                }
                Vec::new()
            }
            UiCommand::ShowDialog { request_id, kind, options, .. } => {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
                let request = crate::dialog::DialogRequest::from_electron(request_id, kind, &options, &home);
                ui.dialog(request).into_iter().collect()
            }
            UiCommand::Quit { code } => {
                ui.quit(code);
                Vec::new()
            }
            UiCommand::RegisterSchemes { schemes } => {
                self.schemes = schemes.into_iter().map(|s| s.scheme).collect();
                Vec::new()
            }
            UiCommand::EditCommand { web_contents_id, command } => {
                if let Some(window_id) = self.window_of(web_contents_id) {
                    self.edit(window_id, command, ui);
                }
                Vec::new()
            }
            UiCommand::SetTitle { id, title } => {
                ui.set_title(id, title);
                Vec::new()
            }
            UiCommand::SetMinimumSize { .. }
            | UiCommand::NavigationReply { .. }
            | UiCommand::WindowOpenReply { .. } => Vec::new(),
        }
    }

    fn load_url(&mut self, wc: u32, url: &str, ui: &mut dyn WindowBackend) -> Vec<UiEvent> {
        // Sent here, not returned, so that it goes out before anything a prestarted renderer
        // already did (its held IPC and output are released below, after it).
        let _ = self.events.send(UiEvent::DidStartLoading {
            web_contents_id: wc,
        });
        let mut events = Vec::new();
        let loaded_without_page = |events: &mut Vec<UiEvent>| {
            events.extend([
                UiEvent::DomReady {
                    web_contents_id: wc,
                },
                UiEvent::DidFinishLoad {
                    web_contents_id: wc,
                },
                UiEvent::FirstFrame {
                    web_contents_id: wc,
                },
            ]);
        };
        let prestarted = self.take_prestarted(wc);
        // This load supersedes one still being prepared, whatever becomes of it.
        if let Some(c) = self.contents.get_mut(&wc) {
            c.pending = None;
        }
        if file_url_path(url).is_none() || self.no_renderer {
            loaded_without_page(&mut events);
            return events;
        }
        let Some(c) = self.contents.get_mut(&wc) else {
            loaded_without_page(&mut events);
            return events;
        };
        match prestarted {
            Some(page) if page.url == url => self.install(page, Vec::new(), ui),
            other => {
                // A prestart for another URL is dropped (and its renderer retired).
                drop(other);
                let viewport = self.windows.get(&c.window_id).map_or((1280.0, 720.0), |w| {
                    (w.bounds.width as f32, w.bounds.height as f32)
                });
                let key = PageKey::next(wc);
                c.pending = Some(Pending { key, url: url.to_owned(), early: Vec::new() });
                let (url, preload) = (url.to_owned(), c.preload.clone());
                let (ipc_tap, deliver) = (self.ipc_tap.clone(), Arc::clone(&self.deliver));
                let prepared = Arc::clone(&self.prepared);
                self.loading += 1;
                std::thread::Builder::new()
                    .name(format!("karui-load-{wc}"))
                    .spawn(move || {
                        let result = prepare_page(key, &url, preload.as_deref(), viewport, ipc_tap, deliver);
                        prepared(key, result);
                    })
                    .expect("spawning a page load thread");
            }
        }
        events
    }

    /// Takes in what the load thread of `key` prepared: the page replaces the one shown, unless
    /// a later load or the window's closing superseded it (its renderer is then retired).
    /// Returns the events to send back.
    pub fn page_prepared(
        &mut self,
        key: PageKey,
        result: Result<PreparedPage, PageError>,
        ui: &mut dyn WindowBackend,
    ) -> Vec<UiEvent> {
        self.loading = self.loading.saturating_sub(1);
        if result.is_ok() {
            self.spawned += 1;
        }
        let wanted = self.contents.get_mut(&key.wc).and_then(|c| c.pending.take_if(|p| p.key == key));
        let Some(pending) = wanted else {
            return Vec::new();
        };
        match result {
            Ok(page) => {
                self.install(page, pending.early, ui);
                Vec::new()
            }
            // `load_url` only starts a thread for a `file://` URL.
            Err(PageError::NotAFile) => Vec::new(),
            Err(PageError::Read(err) | PageError::Scripts(err)) => {
                eprintln!("karui: loading {err}");
                self.errors += 1;
                vec![UiEvent::DidFailLoad {
                    web_contents_id: key.wc,
                    error_code: ERR_FILE_NOT_FOUND,
                    error_description: "ERR_FILE_NOT_FOUND".to_owned(),
                    url: pending.url,
                }]
            }
        }
    }

    /// Shows `prepared` in its web contents. `held` is output of its renderer that arrived
    /// before it did.
    fn install(&mut self, mut prepared: PreparedPage, held: Vec<RendererOutput>, ui: &mut dyn WindowBackend) {
        let key = prepared.key;
        let Some(c) = self.contents.get_mut(&key.wc) else {
            return;
        };
        if prepared.styles_failed {
            self.errors += 1;
        }
        let renderer = prepared.renderer.take().expect("a prepared page has its renderer");
        // What was sent before the renderer existed is delivered first, in order.
        for payload in c.queue.drain(..) {
            let _ = renderer.inputs.send(RendererInput::Ipc(payload));
        }
        // The page has started loading as far as the main process knows: its held IPC follows.
        prepared.open_ipc();
        // The window may have changed size since the renderer started.
        if let Some(window) = self.windows.get(&c.window_id) {
            let Bounds { width, height, .. } = window.bounds;
            if prepared.viewport != (width as f32, height as f32) {
                let _ = renderer.inputs.send(RendererInput::Event(resize_event(width, height)));
            }
        }
        let mut early = std::mem::take(&mut prepared.early);
        early.extend(held);
        let styles = std::mem::replace(&mut prepared.styles, empty_styles());
        // A new page replaces the old one.
        c.page = Some(Page {
            key,
            renderer: Some(renderer),
            tree: Tree::new(),
            styles,
            layout: prepared.layout.clone(),
            generation: 0,
            dir: file_url_path(&prepared.url).and_then(|p| p.parent().map(Path::to_path_buf)),
            install: next_install(),
        });
        // Output that beat the adoption is handled now, in the order it arrived.
        for out in early {
            self.on_renderer_output(key, out, ui);
        }
    }

    /// Keeps `out` with the page of `key` that is not shown yet: the one being prepared, or the
    /// prestarted one. Output of any other page is dropped.
    fn hold_early(&mut self, key: PageKey, out: RendererOutput) {
        let pending = self.contents.get_mut(&key.wc).and_then(|c| c.pending.as_mut());
        if let Some(pending) = pending.filter(|p| p.key == key) {
            pending.early.push(out);
        } else if let Some(map) = &self.prestarted
            && let Some(page) = map.lock().unwrap().get_mut(&key.wc).filter(|p| p.key == key)
        {
            page.early.push(out);
        }
    }

    /// Handles what the renderer of `key` reported. Events for the main process go out directly.
    pub fn on_renderer_output(&mut self, key: PageKey, out: RendererOutput, ui: &mut dyn WindowBackend) {
        let wc = key.wc;
        let contents = self.contents.get(&wc);
        if contents.and_then(|c| c.page.as_ref()).is_none_or(|p| p.key != key) {
            self.hold_early(key, out);
            return;
        }
        // A page being replaced does not finish the load that replaces it.
        if matches!(out, RendererOutput::Loaded) && contents.is_some_and(|c| c.pending.is_some()) {
            return;
        }
        let send = |event: UiEvent| {
            let _ = self.events.send(event);
        };
        match out {
            RendererOutput::Batch(json) => {
                let Some(page) = self.contents.get_mut(&wc).and_then(|c| c.page.as_mut()) else {
                    return;
                };
                // Stamped here, past the page check: a held or dropped batch is not this page's.
                let received = crate::bench_drive::trace_batch_received(wc);
                // Every batch counts, applied or not: the renderer counts its commits the same way.
                page.generation += 1;
                let applied = decode_batch(&json).and_then(|ops| page.tree.apply(ops));
                match applied {
                    Ok(applied) => {
                        for id in &applied.removed {
                            page.layout.forget(*id);
                        }
                        for (name, value) in &applied.bad_vars {
                            crate::view::warn_once(
                                format!("var {name}"),
                                format!("karui: {name}: {value:?} is not a colour karui can draw (styles using it keep their build-time colour)"),
                            );
                        }
                        ui.batch_applied(wc, &applied.touched, applied.cascade);
                        // Before the focus requests: `dialog.show(); input.focus()` in one commit.
                        for (id, open, close) in applied.open {
                            ui.node_focus(key, NodeFocus::SetOpen(id, open, close));
                        }
                        if let Some(id) = applied.blur {
                            ui.node_focus(key, NodeFocus::Blur(id));
                        }
                        if let Some(id) = applied.focus {
                            ui.node_focus(key, NodeFocus::Focus(id));
                        }
                        if let Some(id) = applied.select {
                            ui.node_focus(key, NodeFocus::Select(id));
                        }
                        for (id, seq, value) in applied.answers {
                            ui.node_focus(key, NodeFocus::Answer(id, seq, value));
                        }
                        for (id, value) in applied.restore {
                            ui.node_focus(key, NodeFocus::Restore(id, value));
                        }
                        for (id, checked) in applied.restore_checked {
                            ui.node_focus(key, NodeFocus::RestoreChecked(id, checked));
                        }
                        if let Some((press, prevented)) = applied.press {
                            ui.node_focus(key, NodeFocus::Press(press, prevented));
                        }
                        // After `el.focus()`: Tab moves on from where the handler put focus.
                        if let Some(direction) = applied.focus_next {
                            ui.node_focus(key, NodeFocus::FocusNext(direction));
                        }
                        for (id, top) in applied.scroll_top {
                            ui.node_focus(key, NodeFocus::ScrollTop(id, top));
                        }
                        for id in applied.scroll_into_view {
                            ui.node_focus(key, NodeFocus::ScrollIntoView(id));
                        }
                        if let Some(at) = received {
                            crate::bench_drive::trace_batch_applied(wc, at, &page.tree, page.generation);
                        }
                    }
                    Err(err) => {
                        // Nothing changed, so nothing new will be drawn: readers need not wait.
                        page.layout.advance(page.generation);
                        self.errors += 1;
                        eprintln!("karui: rejected a batch from web contents {wc}: {err}");
                    }
                }
            }
            RendererOutput::Console { level, message } => send(UiEvent::ConsoleMessage {
                web_contents_id: wc,
                level,
                message,
            }),
            RendererOutput::Loaded => {
                for event in [
                    UiEvent::DomReady {
                        web_contents_id: wc,
                    },
                    UiEvent::DidFinishLoad {
                        web_contents_id: wc,
                    },
                    UiEvent::FirstFrame {
                        web_contents_id: wc,
                    },
                ] {
                    send(event);
                }
            }
            RendererOutput::Title(title) => send(UiEvent::TitleChanged {
                web_contents_id: wc,
                title,
            }),
            RendererOutput::ProtocolRequest {
                local_id,
                url,
                method,
            } => {
                let request_id = self.new_request(Asker::Renderer { key, local_id });
                let _ = self.events.send(UiEvent::ProtocolRequest {
                    request_id,
                    url,
                    method,
                    headers: Vec::new(),
                });
            }
            RendererOutput::ClipboardWrite { local_id, text } => {
                if let ClipboardAnswer::Now(answer) = ui.clipboard(wc, local_id, ClipboardRequest::Write(text)) {
                    self.clipboard_answer(wc, local_id, answer);
                }
            }
            RendererOutput::ClipboardRead { local_id } => {
                if let ClipboardAnswer::Now(answer) = ui.clipboard(wc, local_id, ClipboardRequest::Read) {
                    self.clipboard_answer(wc, local_id, answer);
                }
            }
            RendererOutput::OpenExternal(url) => {
                if karui_electron::is_openable(&url) {
                    ui.open_external(url.trim());
                } else {
                    eprintln!("karui: a page asked to open {url:?}, which is not an http, https or mailto link");
                }
            }
            RendererOutput::Error(message) => {
                self.errors += 1;
                eprintln!("karui: renderer {wc} error: {message}");
            }
        }
    }
}

/// The host event that gives a page its window's new size.
fn resize_event(width: i32, height: i32) -> String {
    format!(r#"{{"type":"resize","width":{width},"height":{height}}}"#)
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

pub(crate) fn platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

pub(crate) fn nonce() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u8(1);
    format!("{:016x}", hasher.finish())
}

pub(crate) fn read_preload(path: &str) -> Option<(PathBuf, String)> {
    match std::fs::read_to_string(path) {
        Ok(source) => Some((PathBuf::from(path), source)),
        Err(err) => {
            eprintln!("Unable to load preload script: {path}: {err}");
            None
        }
    }
}

/// The file a `file://` URL names (query and fragment dropped, `%XX` decoded).
pub(crate) fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let bytes = rest.as_bytes();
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
    let mut text = String::from_utf8_lossy(&out).into_owned();
    // `file:///C:/x` names `C:/x` on Windows.
    if cfg!(windows) {
        let b = text.as_bytes();
        if b.len() > 2 && b[0] == b'/' && b[2] == b':' {
            text.remove(0);
        }
    }
    Some(PathBuf::from(text))
}

/// The channel an IPC payload (wire text) names, if it has one. A v2 payload carries it as the
/// envelope's top-level `channel`; a v1 payload (the JS codec) as the `channel` member of an object
/// in the codec's reference table.
pub fn ipc_channel(payload: &str) -> Option<String> {
    // A v2 payload: only `v` and `channel` are read; `sc`, the bulk of it, is skipped, not copied.
    #[derive(serde::Deserialize)]
    struct Head<'a> {
        v: u64,
        #[serde(borrow, default)]
        channel: Option<std::borrow::Cow<'a, str>>,
    }
    if let Ok(head) = serde_json::from_str::<Head>(payload)
        && head.v == 2
    {
        return head.channel.map(std::borrow::Cow::into_owned);
    }
    let value: Value = serde_json::from_str(payload).ok()?;
    for entry in value.get("refs")?.as_array()? {
        let entry = entry.as_array()?;
        if entry.first()?.as_str() != Some("o") {
            continue;
        }
        for member in entry.get(1)?.as_array()? {
            let member = member.as_array()?;
            if member.first()?.as_str() == Some("channel")
                && let Some(channel) = member.get(1)?.as_str()
            {
                return Some(channel.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{HostCore, WindowBackend, ipc_channel};
    use crate::dialog::DialogRequest;
    use karui_electron::{DialogKind, UiCommand, UiEvent, WindowOp};
    use serde_json::{Value, json};

    /// A backend without dialogs (the trait's default).
    struct Plain;

    impl WindowBackend for Plain {
        fn create(&mut self, _: u32, _: u32, _: &Value) {}
        fn op(&mut self, _: u32, _: WindowOp) {}
        fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
        fn quit(&mut self, _: i32) {}
    }

    /// A backend that shows dialogs and answers later.
    #[derive(Default)]
    struct Shows(Vec<DialogRequest>);

    impl WindowBackend for Shows {
        fn create(&mut self, _: u32, _: u32, _: &Value) {}
        fn op(&mut self, _: u32, _: WindowOp) {}
        fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
        fn quit(&mut self, _: i32) {}
        fn dialog(&mut self, request: DialogRequest) -> Option<UiEvent> {
            self.0.push(request);
            None
        }
    }

    fn core() -> HostCore {
        let (events, _rx) = tokio::sync::mpsc::unbounded_channel();
        HostCore::new(events, std::sync::Arc::new(|_, _| {}))
    }

    fn show(kind: DialogKind, options: Value) -> UiCommand {
        UiCommand::ShowDialog { request_id: 5, window_id: Some(1), kind, options }
    }

    #[test]
    fn dialog_without_a_backend_picker_is_canceled_at_once() {
        let events = core().handle(show(DialogKind::Open, json!({"properties": ["openFile"]})), &mut Plain);
        assert_eq!(events, vec![crate::dialog::canceled(5)]);
    }

    #[test]
    fn dialog_goes_to_the_backend_which_answers_later() {
        let mut backend = Shows::default();
        let events = core().handle(show(DialogKind::Open, json!({"properties": ["openFile", "multiSelections"]})), &mut backend);
        assert!(events.is_empty(), "{events:?}");
        match backend.0.as_slice() {
            [DialogRequest::Open { request_id: 5, options }] => assert!(options.files && options.multiple, "{options:?}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ipc_channel_reads_v1() {
        let payload = r#"{"v":1,"root":["r",0],"refs":[["o",[["k","send"],["channel","hml:searchGames"],["args",["r",1]]]],["a",0,[]]]}"#;
        assert_eq!(ipc_channel(payload), Some("hml:searchGames".to_owned()));
    }

    #[test]
    fn ipc_channel_reads_v2_envelope() {
        assert_eq!(
            ipc_channel(r#"{"v":2,"channel":"hml:searchGames","sc":"AA=="}"#),
            Some("hml:searchGames".to_owned())
        );
        assert_eq!(ipc_channel(r#"{"v":2,"channel":null,"sc":"AA=="}"#), None);
    }
}
