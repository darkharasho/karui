//! The fake renderer: a page that is a second `karui_js::Runtime` on its own thread. It runs the
//! renderer user script, then the page's scripts, with `window`, `console` and `document` from
//! `js/fake/renderer_setup.js`. Its `console.log` output goes through the same parsing a host does
//! (`transport_text`): IPC lines become `Ipc` events, the rest `ConsoleMessage` events.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread::JoinHandle;

use karui_js::{
    ErrorPolicy, Extension, LocalBoxFuture, MainEntry, OpError, OpRegistry, OpState, OpValue,
    Runtime, RuntimeOptions,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use tokio::sync::mpsc::{
    unbounded_channel, UnboundedReceiver, UnboundedSender, WeakUnboundedSender,
};

use crate::protocol::UiEvent;
use crate::{transport_text, JS_SOURCES};

/// What a fake page starts with.
pub(super) struct Boot {
    pub web_contents_id: u32,
    pub nonce: String,
    pub user_script: String,
    pub page_scripts: Vec<String>,
    pub title: Option<String>,
}

/// What the UI hands a page.
pub(super) enum Delivery {
    /// IPC message text for the page's runtime.
    Ipc(String),
    /// The answer to a protocol request the page made.
    Protocol {
        request_id: u32,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
}

/// A running fake page. Dropping `deliveries` ends it.
pub(super) struct Renderer {
    pub deliveries: UnboundedSender<Delivery>,
    pub thread: JoinHandle<()>,
}

/// Request ids are unique across pages: a protocol answer finds its page here.
static NEXT_REQUEST: AtomicU32 = AtomicU32::new(1000);
static PENDING: Mutex<Vec<(u32, WeakUnboundedSender<Delivery>)>> = Mutex::new(Vec::new());

/// Routes the UI's `protocolResponse` to the page that asked.
pub(super) fn answer_protocol(
    request_id: u32,
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) {
    let mut pending = PENDING.lock().unwrap();
    if let Some(at) = pending.iter().position(|(id, _)| *id == request_id) {
        let (_, sender) = pending.remove(at);
        if let Some(sender) = sender.upgrade() {
            let _ = sender.send(Delivery::Protocol {
                request_id,
                status,
                headers,
                body,
            });
        }
    }
}

struct Link {
    boot: Boot,
    events: UnboundedSender<UiEvent>,
    /// The next `requestId` for a navigation or `window.open` (the UI's answers are not awaited:
    /// the fake page never leaves its `data:` URL).
    next_request: u32,
    /// For protocol requests: where the answer should go (weak, so the page can still end).
    me: WeakUnboundedSender<Delivery>,
}

struct Incoming(UnboundedReceiver<Delivery>);

pub(super) fn spawn(boot: Boot, events: UnboundedSender<UiEvent>) -> Renderer {
    let (tx, rx) = unbounded_channel();
    let me = tx.downgrade();
    let thread = std::thread::Builder::new()
        .name(format!("fake-renderer-{}", boot.web_contents_id))
        .spawn(move || {
            let options = RuntimeOptions {
                argv: Vec::new(),
                exec_path: std::env::current_exe().unwrap_or_default(),
                cwd: std::env::current_dir().unwrap_or_default(),
                errors: ErrorPolicy::Electron,
            };
            // Before the page's scripts, which may set another.
            if let Some(title) = &boot.title {
                let _ = events.send(UiEvent::TitleChanged {
                    web_contents_id: boot.web_contents_id,
                    title: title.clone(),
                });
            }
            let result = Runtime::with_extensions(options, vec![extension()]).and_then(|mut rt| {
                rt.put_state(Link {
                    boot,
                    events,
                    next_request: 1,
                    me,
                });
                rt.put_state(Incoming(rx));
                rt.run_main(MainEntry::Eval(String::new()))
            });
            if let Err(err) = result {
                eprintln!("fake renderer: {err:#}");
            }
        })
        .expect("spawning a fake renderer thread");
    Renderer {
        deliveries: tx,
        thread,
    }
}

fn extension() -> Extension {
    let mut ops = OpRegistry::new();
    ops.sync("rendererBoot", boot);
    ops.sync("rendererConsole", console);
    ops.sync("rendererLoaded", loaded);
    ops.sync("rendererTitle", title);
    ops.sync("rendererNavigate", navigate);
    ops.sync("rendererOpen", open);
    ops.sync("rendererProtocol", protocol);
    ops.async_op("rendererNext", next);
    Extension {
        ops,
        sources: JS_SOURCES,
        builtins: &[],
        setup: Some("fake/renderer_setup.js"),
    }
}

fn link(state: &mut OpState) -> Result<&mut Link, OpError> {
    state
        .extra::<Link>()
        .ok_or_else(|| OpError::with_code("ERR_KARUI_NO_UI", "no page is attached"))
}

fn text(value: &str) -> OpValue {
    OpValue::String(value.to_owned())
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
    ]))
}

/// `rendererConsole(level, message)`.
fn console(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let as_text = |i: usize| match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    };
    let (level, message) = (as_text(0), as_text(1));
    let link = link(state)?;
    let event = match transport_text(&message, &link.boot.nonce) {
        Some(payload) => UiEvent::Ipc {
            web_contents_id: link.boot.web_contents_id,
            payload: payload.to_owned(),
        },
        None => UiEvent::ConsoleMessage {
            web_contents_id: link.boot.web_contents_id,
            level,
            message,
        },
    };
    let _ = link.events.send(event);
    Ok(OpValue::Undefined)
}

/// `rendererLoaded()`: the page's scripts have run.
fn loaded(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let link = link(state)?;
    let web_contents_id = link.boot.web_contents_id;
    for event in [
        UiEvent::DomReady { web_contents_id },
        UiEvent::DidFinishLoad { web_contents_id },
        UiEvent::FirstFrame { web_contents_id },
    ] {
        let _ = link.events.send(event);
    }
    Ok(OpValue::Undefined)
}

fn string_arg(args: &[OpValue], i: usize) -> String {
    match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// `rendererTitle(title)`: the page set `document.title`.
fn title(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let title = string_arg(&args, 0);
    let link = link(state)?;
    let _ = link.events.send(UiEvent::TitleChanged {
        web_contents_id: link.boot.web_contents_id,
        title,
    });
    Ok(OpValue::Undefined)
}

/// `rendererNavigate(url)`: the page started a navigation.
fn navigate(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let url = string_arg(&args, 0);
    let link = link(state)?;
    let request_id = link.next_request;
    link.next_request += 1;
    let _ = link.events.send(UiEvent::Navigation {
        request_id,
        web_contents_id: link.boot.web_contents_id,
        url,
    });
    Ok(OpValue::Undefined)
}

/// `rendererOpen(url, frameName, features)`: the page called `window.open`.
fn open(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (url, frame_name, features) = (
        string_arg(&args, 0),
        string_arg(&args, 1),
        string_arg(&args, 2),
    );
    let link = link(state)?;
    let request_id = link.next_request;
    link.next_request += 1;
    let _ = link.events.send(UiEvent::WindowOpen {
        request_id,
        web_contents_id: link.boot.web_contents_id,
        url,
        frame_name,
        features,
    });
    Ok(OpValue::Undefined)
}

/// `rendererProtocol(url, method)`: the page fetched a URL the UI must answer; returns the id.
fn protocol(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (url, method) = (string_arg(&args, 0), string_arg(&args, 1));
    let link = link(state)?;
    let request_id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    PENDING.lock().unwrap().push((request_id, link.me.clone()));
    let _ = link.events.send(UiEvent::ProtocolRequest {
        request_id,
        url,
        method,
        headers: Vec::new(),
    });
    Ok(OpValue::Number(f64::from(request_id)))
}

/// `rendererNext()`: the next message (text, or a protocol answer) for the page, or `null` when the window is gone.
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
        state.borrow_mut().put_extra(Incoming(rx));
        Ok(match next {
            Some(Delivery::Ipc(text)) => OpValue::String(text),
            Some(Delivery::Protocol {
                request_id,
                status,
                headers,
                body,
            }) => OpValue::Object(vec![
                ("requestId".into(), OpValue::Number(f64::from(request_id))),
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
