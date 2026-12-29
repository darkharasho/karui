//! A KarUI window's renderer: React (`@karui/react-dom`) runs in a `karui_js::Runtime` on its own
//! thread, with `window`, `document` and friends from `js/dom.js`. Batches of ops leave through
//! `__karui.commit` as [`RendererOutput::Batch`]; host events and IPC enter as [`RendererInput`].
//!
//! Console lines that [`transport_text`] recognises are IPC and go straight to `main_events`; the
//! rest, and everything else the page reports, go to the `sink`.

#![allow(clippy::result_large_err)]

mod html;
mod storage;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use karui_electron::{transport_text, UiEvent};
use karui_js::{
    ErrorPolicy, Extension, LocalBoxFuture, MainEntry, OpError, OpRegistry, OpState, OpValue,
    Runtime, RuntimeOptions,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

pub use html::page_scripts_from_html;
pub use storage::file_writes as storage_file_writes;
/// Merges a `localStorage` patch into a store file (what a page's flush does); for tests.
#[doc(hidden)]
pub use storage::save as save_storage_patch;

include!(concat!(env!("OUT_DIR"), "/js_sources.rs"));

/// Stamps for the bench's typing trace: when the renderer thread took a host `input` event off
/// its queue, and when it committed each batch. Off (one relaxed load per event and commit)
/// unless the bench arms it.
pub mod trace {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Instant;

    static ARMED: AtomicBool = AtomicBool::new(false);
    static STAMPS: Mutex<Vec<Stamp>> = Mutex::new(Vec::new());

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Stage {
        /// The page's dispatcher (`__karuiDispatch`) is about to run a host event (`input` is
        /// whether it is an `input` event): whatever the loop ran before it (timers, other
        /// completions) is behind this stamp.
        EventDispatched { input: bool },
        /// `__karui.commit` sent the page's batch `generation` (batches count from 1, as the
        /// host counts them).
        Committed { generation: u64 },
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Stamp {
        pub web_contents_id: u32,
        pub stage: Stage,
        pub at: Instant,
    }

    /// Starts (or stops) stamping; either way the stamps so far are dropped.
    pub fn arm(on: bool) {
        let mut stamps = STAMPS.lock().unwrap();
        stamps.clear();
        ARMED.store(on, Ordering::Relaxed);
    }

    pub fn armed() -> bool {
        ARMED.load(Ordering::Relaxed)
    }

    /// The stamps since the last [`arm`] or `take`, oldest first.
    pub fn take() -> Vec<Stamp> {
        std::mem::take(&mut *STAMPS.lock().unwrap())
    }

    pub(crate) fn stamp(web_contents_id: u32, stage: Stage) {
        if armed() {
            let at = Instant::now();
            STAMPS.lock().unwrap().push(Stamp { web_contents_id, stage, at });
        }
    }

    /// Whether host event `json` is an `input` event (read only while armed).
    pub(crate) fn is_input(json: &str) -> bool {
        serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .is_some_and(|v| v.get("type").and_then(|t| t.as_str()) == Some("input"))
    }
}

/// A node's layout as the host last drew it: window coordinates, CSS px.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeLayout {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scroll_top: f32,
    pub scroll_height: f32,
    pub client_width: f32,
    pub client_height: f32,
    /// False when the node is not drawn (hidden, or under a hidden ancestor).
    pub visible: bool,
}

/// Where a page reads its layout synchronously (the host's per-page layout store).
pub trait LayoutSource: Send + Sync {
    /// Node `id`'s layout once the host has drawn the page's batch `want_generation` (batches
    /// count from 1), giving up when the host draws nothing for `timeout` (a frame under way may
    /// take longer). `None` for a node the host does not know.
    fn read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout>;
}

/// How long `karuiLayout` waits for the host to draw the page's last commit when no frame is
/// under way. The source may wait longer, within its own cap, for a frame that is.
pub const LAYOUT_READ_TIMEOUT: Duration = Duration::from_millis(100);

/// What a renderer starts with.
pub struct RendererBoot {
    pub web_contents_id: u32,
    pub nonce: String,
    /// The renderer runtime (`karui_electron::renderer_user_script`).
    pub user_script: String,
    /// Script sources, run in order after the user script.
    pub page_scripts: Vec<String>,
    pub title: Option<String>,
    /// `(innerWidth, innerHeight)`.
    pub viewport: (f32, f32),
    /// `navigator.platform`.
    pub platform: &'static str,
    /// The page's layout, for `karuiLayout`; without one every read is `null`.
    pub layout: Option<Arc<dyn LayoutSource>>,
    /// The page's `localStorage` file (`<userData>/Local Storage/karui.json`); without one the
    /// store lives in memory only.
    pub storage_path: Option<std::path::PathBuf>,
}

/// What the host hands a renderer.
pub enum RendererInput {
    /// IPC message text for the page's runtime.
    Ipc(String),
    /// The answer to a protocol request the page made; `local_id` is the page's own counter.
    Protocol {
        local_id: u32,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// The answer to a clipboard request the page made (`local_id` as in the request): the
    /// clipboard's text for a read (`None` when it has none), `None` for a write.
    Clipboard {
        local_id: u32,
        text: Option<String>,
    },
    /// A host event (JSON) for `__karuiDispatch`. `resize`, `visibilitychange`, window `focus` /
    /// `blur` and `selectionchange` (whose `text` is what `getSelection()` returns, owner decision
    /// O1) are handled by `js/dom.js`; the rest go to the page's dispatcher.
    Event(String),
    /// The page has been quiet for a while: run a shrinking GC.
    GcHint,
}

/// What a renderer reports to the host.
#[derive(Debug, PartialEq)]
pub enum RendererOutput {
    /// A batch of ops from `__karui.commit`.
    Batch(String),
    Console {
        level: String,
        message: String,
    },
    /// The page's scripts have run.
    Loaded,
    Title(String),
    /// The page fetched a URL the host must answer. The host picks the request id.
    ProtocolRequest {
        local_id: u32,
        url: String,
        method: String,
    },
    /// `navigator.clipboard.writeText`: the host answers with [`RendererInput::Clipboard`].
    ClipboardWrite { local_id: u32, text: String },
    /// `navigator.clipboard.readText`: the host answers with [`RendererInput::Clipboard`].
    ClipboardRead { local_id: u32 },
    /// The user clicked a link (`a[href]`, not default-prevented): the host decides whether to
    /// open it (http, https and mailto only).
    OpenExternal(String),
    /// An `error` console line or an uncaught exception.
    Error(String),
}

/// A running renderer. Dropping `inputs` ends it.
pub struct RendererHandle {
    pub inputs: UnboundedSender<RendererInput>,
    pub thread: JoinHandle<()>,
}

struct Link {
    boot: RendererBoot,
    main_events: UnboundedSender<UiEvent>,
    sink: Rc<dyn Fn(RendererOutput)>,
    next_local_id: u32,
    /// Batches committed so far: the generation a layout read waits for.
    committed: u64,
    /// The host event `rendererNext` just handed the page, while the trace is armed: whether it
    /// is an `input` event.
    dispatching: Option<bool>,
}

struct Incoming(UnboundedReceiver<RendererInput>);

/// Starts the renderer's thread. `sink` runs on that thread.
pub fn spawn(
    boot: RendererBoot,
    main_events: UnboundedSender<UiEvent>,
    sink: Box<dyn Fn(RendererOutput) + Send>,
) -> RendererHandle {
    let (tx, rx) = unbounded_channel();
    let thread = std::thread::Builder::new()
        .name(format!("karui-renderer-{}", boot.web_contents_id))
        .spawn(move || {
            let options = RuntimeOptions {
                argv: Vec::new(),
                exec_path: std::env::current_exe().unwrap_or_default(),
                cwd: std::env::current_dir().unwrap_or_default(),
                errors: ErrorPolicy::Electron,
            };
            // The sink is shared with `Link` (inside the runtime) so that a failure to start or
            // run the runtime can still reach the host.
            let sink: Rc<dyn Fn(RendererOutput)> = Rc::from(sink as Box<dyn Fn(RendererOutput)>);
            let link_sink = Rc::clone(&sink);
            // Before the page's scripts, which may set another.
            if let Some(title) = &boot.title {
                sink(RendererOutput::Title(title.clone()));
            }
            let result = Runtime::with_extensions(options, vec![extension()]).and_then(|mut rt| {
                rt.put_state(Link {
                    boot,
                    main_events,
                    sink: link_sink,
                    next_local_id: 1,
                    committed: 0,
                    dispatching: None,
                });
                rt.put_state(Incoming(rx));
                rt.run_main(MainEntry::Eval(String::new()))
            });
            if let Err(err) = result {
                sink(RendererOutput::Error(format!("{err:#}")));
            }
        })
        .expect("spawning a renderer thread");
    RendererHandle { inputs: tx, thread }
}

fn extension() -> Extension {
    let mut ops = OpRegistry::new();
    ops.sync("rendererBoot", boot);
    ops.sync("rendererConsole", console);
    ops.sync("rendererLoaded", loaded);
    ops.sync("rendererTitle", title);
    ops.sync("rendererProtocol", protocol);
    ops.sync("karuiCommit", commit);
    ops.sync("karuiLayout", layout);
    ops.sync("karuiOpenExternal", open_external);
    ops.sync("karuiClipboard", clipboard);
    ops.sync("karuiStorageLoad", storage_load);
    ops.sync("karuiStorageSave", storage_save);
    ops.sync("rendererDispatching", dispatching);
    ops.async_op("rendererNext", next);
    Extension {
        ops,
        sources: JS_SOURCES,
        builtins: &[],
        setup: Some("renderer_setup.js"),
    }
}

fn link(state: &mut OpState) -> Result<&mut Link, OpError> {
    state
        .extra::<Link>()
        .ok_or_else(|| OpError::with_code("ERR_KARUI_NO_HOST", "no host is attached"))
}

fn text(value: &str) -> OpValue {
    OpValue::String(value.to_owned())
}

fn string_arg(args: &[OpValue], i: usize) -> String {
    match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn boot(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let link = link(state)?;
    let b = &link.boot;
    Ok(OpValue::Object(vec![
        ("nonce".into(), text(&b.nonce)),
        (
            "webContentsId".into(),
            OpValue::Number(f64::from(b.web_contents_id)),
        ),
        ("userScript".into(), text(&b.user_script)),
        (
            "pageScripts".into(),
            OpValue::Array(b.page_scripts.iter().map(|s| text(s)).collect()),
        ),
        (
            "title".into(),
            b.title.as_deref().map_or(OpValue::Null, text),
        ),
        (
            "viewport".into(),
            OpValue::Array(vec![
                OpValue::Number(f64::from(b.viewport.0)),
                OpValue::Number(f64::from(b.viewport.1)),
            ]),
        ),
        ("platform".into(), text(b.platform)),
    ]))
}

/// `rendererConsole(level, message)`: IPC lines go to the main process, the rest to the sink.
fn console(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (level, message) = (string_arg(&args, 0), string_arg(&args, 1));
    let link = link(state)?;
    if let Some(payload) = transport_text(&message, &link.boot.nonce) {
        let _ = link.main_events.send(UiEvent::Ipc {
            web_contents_id: link.boot.web_contents_id,
            payload: payload.to_owned(),
        });
        return Ok(OpValue::Undefined);
    }
    (link.sink)(RendererOutput::Console {
        level: level.clone(),
        message: message.clone(),
    });
    if level == "error" {
        (link.sink)(RendererOutput::Error(message));
    }
    Ok(OpValue::Undefined)
}

/// `rendererLoaded()`: the page's scripts have run.
fn loaded(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    (link(state)?.sink)(RendererOutput::Loaded);
    Ok(OpValue::Undefined)
}

/// `rendererTitle(title)`: the page set `document.title`.
fn title(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let title = string_arg(&args, 0);
    (link(state)?.sink)(RendererOutput::Title(title));
    Ok(OpValue::Undefined)
}

/// `karuiCommit(text)`: a batch of ops from `__karui.commit`.
fn commit(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let batch = string_arg(&args, 0);
    let link = link(state)?;
    link.committed += 1;
    trace::stamp(
        link.boot.web_contents_id,
        trace::Stage::Committed {
            generation: link.committed,
        },
    );
    (link.sink)(RendererOutput::Batch(batch));
    Ok(OpValue::Undefined)
}

/// `rendererDispatching()`: the page's dispatcher is about to run the host event `rendererNext`
/// returned (a typing-trace stamp; nothing while the trace is off).
fn dispatching(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let link = link(state)?;
    if let Some(input) = link.dispatching.take() {
        trace::stamp(link.boot.web_contents_id, trace::Stage::EventDispatched { input });
    }
    Ok(OpValue::Undefined)
}

/// `karuiOpenExternal(url)`: the page asks the host to open a clicked link.
fn open_external(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let url = string_arg(&args, 0);
    (link(state)?.sink)(RendererOutput::OpenExternal(url));
    Ok(OpValue::Undefined)
}

/// `karuiClipboard(kind, text)`: `kind` is `"write"` or `"read"`; returns the request's id, which
/// the host's answer ([`RendererInput::Clipboard`]) carries.
fn clipboard(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (kind, text) = (string_arg(&args, 0), string_arg(&args, 1));
    let link = link(state)?;
    let local_id = link.next_local_id;
    link.next_local_id += 1;
    (link.sink)(if kind == "write" {
        RendererOutput::ClipboardWrite { local_id, text }
    } else {
        RendererOutput::ClipboardRead { local_id }
    });
    Ok(OpValue::Number(f64::from(local_id)))
}

/// `karuiStorageLoad()`: `{ items: [[key, value], ...], warning }` from the page's store file, or
/// `null` when the page has no store. A store that cannot be read is set aside first.
fn storage_load(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(path) = link(state)?.boot.storage_path.clone() else { return Ok(OpValue::Null) };
    let (items, warning) = storage::load(&path);
    Ok(OpValue::Object(vec![
        (
            "items".into(),
            OpValue::Array(
                items
                    .into_iter()
                    .map(|(k, v)| OpValue::Array(vec![OpValue::String(k), OpValue::String(v)]))
                    .collect(),
            ),
        ),
        ("warning".into(), warning.map_or(OpValue::Null, OpValue::String)),
    ]))
}

/// `karuiStorageSave(patch)`: merges the page's changes (JSON `{clear, set, remove}`) into the
/// store file and writes it atomically. Returns an error message, or `null`.
fn storage_save(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(path) = link(state)?.boot.storage_path.clone() else { return Ok(OpValue::Null) };
    Ok(match storage::save(&path, &string_arg(&args, 0)) {
        Ok(()) => OpValue::Null,
        Err(message) => OpValue::String(message),
    })
}

/// `karuiLayout(id)`: node `id`'s layout once the host has drawn every batch this page committed,
/// or `null`. Blocks this (the renderer's) thread for [`LAYOUT_READ_TIMEOUT`] when the host is not
/// drawing, and up to the source's cap (1 s) while a frame is under way.
fn layout(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = match args.first() {
        Some(OpValue::Number(n)) if *n >= 0.0 && n.fract() == 0.0 => *n as u64,
        _ => return Ok(OpValue::Null),
    };
    let link = link(state)?;
    let Some(source) = &link.boot.layout else { return Ok(OpValue::Null) };
    let Some(l) = source.read(id, link.committed, LAYOUT_READ_TIMEOUT) else {
        return Ok(OpValue::Null);
    };
    let number = |v: f32| OpValue::Number(f64::from(v));
    Ok(OpValue::Object(vec![
        ("x".into(), number(l.x)),
        ("y".into(), number(l.y)),
        ("width".into(), number(l.w)),
        ("height".into(), number(l.h)),
        ("scrollTop".into(), number(l.scroll_top)),
        ("scrollHeight".into(), number(l.scroll_height)),
        ("clientWidth".into(), number(l.client_width)),
        ("clientHeight".into(), number(l.client_height)),
        ("visible".into(), OpValue::Bool(l.visible)),
    ]))
}

/// `rendererProtocol(url, method)`: the page fetched a URL the host must answer; returns the
/// page's own id for the request.
fn protocol(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (url, method) = (string_arg(&args, 0), string_arg(&args, 1));
    let link = link(state)?;
    let local_id = link.next_local_id;
    link.next_local_id += 1;
    (link.sink)(RendererOutput::ProtocolRequest {
        local_id,
        url,
        method,
    });
    Ok(OpValue::Number(f64::from(local_id)))
}

/// `rendererNext()`: the next input for the page, or `null` when the window is gone.
fn next(
    state: Rc<RefCell<OpState>>,
    _: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    Box::pin(async move {
        let incoming = state.borrow_mut().take_extra::<Incoming>();
        let Some(Incoming(mut rx)) = incoming else {
            return Ok(OpValue::Null);
        };
        let next = rx.recv().await;
        if let (true, Some(RendererInput::Event(text))) = (trace::armed(), &next) {
            // Stamped when the page's dispatcher takes it (`rendererDispatching`).
            let input = trace::is_input(text);
            if let Some(link) = state.borrow_mut().extra::<Link>() {
                link.dispatching = Some(input);
            }
        }
        state.borrow_mut().put_extra(Incoming(rx));
        let message = |kind: &str, text: String| {
            OpValue::Object(vec![
                ("kind".into(), OpValue::String(kind.into())),
                ("text".into(), OpValue::String(text)),
            ])
        };
        Ok(match next {
            Some(RendererInput::Ipc(text)) => message("ipc", text),
            Some(RendererInput::Event(text)) => message("event", text),
            Some(RendererInput::Clipboard { local_id, text }) => OpValue::Object(vec![
                ("kind".into(), OpValue::String("clipboard".into())),
                ("localId".into(), OpValue::Number(f64::from(local_id))),
                ("text".into(), text.map_or(OpValue::Null, OpValue::String)),
            ]),
            Some(RendererInput::GcHint) => {
                OpValue::Object(vec![("kind".into(), OpValue::String("gcHint".into()))])
            }
            Some(RendererInput::Protocol {
                local_id,
                status,
                headers,
                body,
            }) => OpValue::Object(vec![
                ("kind".into(), OpValue::String("protocol".into())),
                ("localId".into(), OpValue::Number(f64::from(local_id))),
                ("status".into(), OpValue::Number(f64::from(status))),
                (
                    "headers".into(),
                    OpValue::Array(
                        headers
                            .into_iter()
                            .map(|(k, v)| {
                                OpValue::Array(vec![OpValue::String(k), OpValue::String(v)])
                            })
                            .collect(),
                    ),
                ),
                ("body".into(), OpValue::Bytes(body)),
            ]),
            None => OpValue::Null,
        })
    })
}
