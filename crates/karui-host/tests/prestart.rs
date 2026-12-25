//! Renderer prestart: a page started ahead of `LoadUrl` is adopted, and every prestart that is
//! not adopted retires its renderer thread. Each test uses its own web contents id; the retired
//! list is process-wide, so the tests also run one at a time.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use karui_electron::{UiCommand, UiEvent, WindowOp};
use karui_renderer::RendererOutput;
use karui_tree::Tag;
use karui_host::commands::{ClipboardAnswer, ClipboardRequest, HostCore, WindowBackend, ipc_channel, join_retired, retired_renderers};
use karui_host::prestart::{PrestartParts, Prestarter, prepare_page};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Backend;

impl WindowBackend for Backend {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32) {}
    fn quit(&mut self, _: i32) {}
}

fn page_url(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prestart");
    let path: PathBuf = dir.join(name);
    format!("file://{}", path.display())
}

/// A core whose renderer output and main-process events can be read by the test.
struct Rig {
    core: HostCore,
    parts: PrestartParts,
    events: UnboundedReceiver<UiEvent>,
    outputs: Receiver<(u32, RendererOutput)>,
}

fn rig() -> Rig {
    let (events_tx, events) = unbounded_channel();
    let (out_tx, outputs) = channel();
    let out_tx = Mutex::new(out_tx);
    let mut core = HostCore::new(
        events_tx,
        Arc::new(move |wc, out| {
            let _ = out_tx.lock().unwrap().send((wc, out));
        }),
    );
    let parts = core.enable_prestart();
    Rig { core, parts, events, outputs }
}

fn core() -> (HostCore, PrestartParts) {
    let Rig { core, parts, events, outputs } = rig();
    // The tests that use this one never read either; keep the receivers alive.
    std::mem::forget((events, outputs));
    (core, parts)
}

fn preload_path() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prestart/preload.js").display().to_string()
}

fn prestart(parts: &PrestartParts, wc: u32, name: &str) {
    prestart_with(parts, wc, name, None);
}

fn prestart_with(parts: &PrestartParts, wc: u32, name: &str, preload: Option<&str>) {
    let page = prepare_page(
        wc,
        &page_url(name),
        preload,
        (800.0, 600.0),
        parts.ipc_tap.clone(),
        Arc::clone(&parts.deliver),
    )
    .expect("preparing the fixture page");
    assert!(parts.map.lock().unwrap().insert(wc, page).is_none());
}

/// Reads renderer output until `Loaded`, handing each to `core` (which holds it for the page
/// that is not adopted yet). Returns how many batches came.
fn feed_until_loaded(rig: &mut Rig, wc: u32) -> usize {
    let mut batches = 0;
    loop {
        let (from, out) = rig.outputs.recv_timeout(Duration::from_secs(20)).expect("renderer output");
        assert_eq!(from, wc);
        let loaded = matches!(out, RendererOutput::Loaded);
        batches += matches!(out, RendererOutput::Batch(_)) as usize;
        rig.core.on_renderer_output(wc, out, &mut Backend);
        if loaded {
            return batches;
        }
    }
}

/// Events the main process has been sent so far, after giving the IPC tap time to pass them on.
fn events_after(rig: &mut Rig, settle: Duration) -> Vec<UiEvent> {
    std::thread::sleep(settle);
    std::iter::from_fn(|| rig.events.try_recv().ok()).collect()
}

fn ipc_channels(events: &[UiEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            UiEvent::Ipc { payload, .. } => ipc_channel(payload),
            _ => None,
        })
        .collect()
}

fn create_window(core: &mut HostCore, wc: u32) {
    core.handle(
        UiCommand::CreateWindow { id: wc, web_contents_id: wc, options: json!({}), preload: None },
        &mut Backend,
    );
}

fn load(core: &mut HostCore, wc: u32, name: &str) {
    core.handle(UiCommand::LoadUrl { web_contents_id: wc, url: page_url(name) }, &mut Backend);
}

fn retired(name: &str) -> bool {
    retired_renderers().iter().any(|n| n == name)
}

#[test]
fn prestarted_page_is_adopted() {
    let _guard = serial();
    let (mut core, parts) = core();
    prestart(&parts, 2, "a.html");
    create_window(&mut core, 2);
    load(&mut core, 2, "a.html");
    assert_eq!(core.renderers_spawned(), 0);
    assert!(parts.map.lock().unwrap().is_empty());
    assert!(core.page_mut(2).is_some(), "the adopted page is installed");
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn prestart_for_other_url_is_dropped() {
    let _guard = serial();
    let (mut core, parts) = core();
    prestart(&parts, 3, "a.html");
    create_window(&mut core, 3);
    load(&mut core, 3, "b.html");
    assert_eq!(core.renderers_spawned(), 1);
    assert!(parts.map.lock().unwrap().is_empty());
    assert!(retired("karui-renderer-3"), "{:?}", retired_renderers());
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn prestart_dropped_when_window_destroyed() {
    let _guard = serial();
    let (mut core, parts) = core();
    create_window(&mut core, 4);
    prestart(&parts, 4, "a.html");
    core.handle(UiCommand::WindowOp { id: 4, op: WindowOp::Destroy }, &mut Backend);
    assert!(parts.map.lock().unwrap().is_empty());
    assert!(retired("karui-renderer-4"), "{:?}", retired_renderers());
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn close_all_drops_prestarted_pages() {
    let _guard = serial();
    let (mut core, parts) = core();
    prestart(&parts, 5, "a.html");
    core.close_all();
    assert!(parts.map.lock().unwrap().is_empty());
    assert!(retired("karui-renderer-5"), "{:?}", retired_renderers());
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn prestarter_starts_only_file_urls_of_known_windows() {
    let _guard = serial();
    let (mut core, parts) = core();
    let map = Arc::clone(&parts.map);
    let mut prestarter = Prestarter::new(parts);
    let create = UiCommand::CreateWindow {
        id: 6,
        web_contents_id: 6,
        options: json!({"width": 640, "height": 480}),
        preload: None,
    };
    prestarter.observe(&create);
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 6, url: "https://example.test/".into() });
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 99, url: page_url("a.html") });
    assert!(map.lock().unwrap().is_empty());
    // A file URL of the known window does start.
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 6, url: page_url("a.html") });
    assert_eq!(map.lock().unwrap().len(), 1);
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn early_output_is_replayed_into_the_adopted_page() {
    let _guard = serial();
    let mut rig = rig();
    prestart(&rig.parts, 7, "a.html");
    create_window(&mut rig.core, 7);
    // The renderer finishes before the UI handles the load: all of it lands in `early`.
    assert!(feed_until_loaded(&mut rig, 7) >= 1);
    assert!(rig.core.tree(7).is_none());
    load(&mut rig.core, 7, "a.html");
    assert_eq!(rig.core.renderers_spawned(), 0);
    assert_eq!(rig.core.tree(7).expect("the page is installed").count_reachable(Tag::P), 1);
    let events = events_after(&mut rig, Duration::from_millis(200));
    let count = |f: fn(&UiEvent) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(count(|e| matches!(e, UiEvent::DidStartLoading { .. })), 1, "{events:?}");
    assert_eq!(count(|e| matches!(e, UiEvent::DomReady { .. })), 1, "{events:?}");
    assert_eq!(count(|e| matches!(e, UiEvent::DidFinishLoad { .. })), 1, "{events:?}");
    let started = events.iter().position(|e| matches!(e, UiEvent::DidStartLoading { .. }));
    let ready = events.iter().position(|e| matches!(e, UiEvent::DomReady { .. }));
    assert!(started < ready, "{events:?}");
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn dropped_prestart_leaves_no_trace_in_the_new_tree() {
    let _guard = serial();
    let mut rig = rig();
    prestart(&rig.parts, 8, "a.html");
    create_window(&mut rig.core, 8);
    feed_until_loaded(&mut rig, 8);
    load(&mut rig.core, 8, "b.html");
    assert_eq!(rig.core.renderers_spawned(), 1);
    // The new page's own output, until it has loaded.
    let mut batches = 0;
    loop {
        let (_, out) = rig.outputs.recv_timeout(Duration::from_secs(20)).expect("renderer output");
        let loaded = matches!(out, RendererOutput::Loaded);
        batches += matches!(out, RendererOutput::Batch(_)) as usize;
        rig.core.on_renderer_output(8, out, &mut Backend);
        if loaded {
            break;
        }
    }
    assert!(batches >= 1);
    assert_eq!(rig.core.tree(8).unwrap().count_reachable(Tag::P), 1, "only b's own paragraph");
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn ipc_of_a_prestarted_page_comes_after_did_start_loading() {
    let _guard = serial();
    let mut rig = rig();
    let preload = preload_path();
    prestart_with(&rig.parts, 9, "a.html", Some(&preload));
    create_window(&mut rig.core, 9);
    feed_until_loaded(&mut rig, 9);
    // The preload has run (its IPC left the renderer), but the page is not adopted: nothing
    // may have reached the main process.
    let before = events_after(&mut rig, Duration::from_millis(300));
    assert!(before.iter().all(|e| !matches!(e, UiEvent::Ipc { .. })), "{before:?}");
    load(&mut rig.core, 9, "a.html");
    let after = events_after(&mut rig, Duration::from_millis(300));
    let started = after.iter().position(|e| matches!(e, UiEvent::DidStartLoading { .. })).expect("did-start-loading");
    let first_ipc = after.iter().position(|e| matches!(e, UiEvent::Ipc { .. })).expect("the held IPC");
    assert!(started < first_ipc, "{after:?}");
    assert!(ipc_channels(&after).iter().any(|c| c == "early-ping"), "{after:?}");
    assert!(rig.core.ipc_channels().iter().any(|c| c == "early-ping"));
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn ipc_of_a_discarded_prestart_never_reaches_main() {
    let _guard = serial();
    let mut rig = rig();
    let preload = preload_path();
    prestart_with(&rig.parts, 10, "a.html", Some(&preload));
    create_window(&mut rig.core, 10);
    feed_until_loaded(&mut rig, 10);
    // Another URL is loaded: the prestart (preload included) is discarded.
    load(&mut rig.core, 10, "b.html");
    let events = events_after(&mut rig, Duration::from_millis(500));
    assert!(!ipc_channels(&events).iter().any(|c| c == "early-ping"), "{events:?}");
    assert!(!rig.core.ipc_channels().iter().any(|c| c == "early-ping"));
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn a_second_prestart_for_a_waiting_wc_is_skipped() {
    let _guard = serial();
    let (mut core, parts) = core();
    let map = Arc::clone(&parts.map);
    let mut prestarter = Prestarter::new(parts);
    prestarter.observe(&UiCommand::CreateWindow { id: 11, web_contents_id: 11, options: json!({}), preload: None });
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 11, url: page_url("a.html") });
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 11, url: page_url("b.html") });
    assert_eq!(map.lock().unwrap().get(&11).map(|p| p.url.clone()), Some(page_url("a.html")));
    // Closing the window makes the prestarter forget it: a later load for the wc starts nothing.
    prestarter.observe(&UiCommand::WindowOp { id: 11, op: WindowOp::Destroy });
    map.lock().unwrap().clear();
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 11, url: page_url("a.html") });
    assert!(map.lock().unwrap().is_empty());
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn only_the_first_load_of_a_wc_is_prestarted() {
    let _guard = serial();
    let (mut core, parts) = core();
    let map = Arc::clone(&parts.map);
    let mut prestarter = Prestarter::new(parts);
    prestarter.observe(&UiCommand::CreateWindow { id: 12, web_contents_id: 12, options: json!({}), preload: None });
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 12, url: page_url("a.html") });
    assert_eq!(map.lock().unwrap().len(), 1);
    // The window adopts the page; a reload of the same wc must not prestart again.
    let adopted = map.lock().unwrap().remove(&12);
    drop(adopted);
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 12, url: page_url("b.html") });
    assert!(map.lock().unwrap().is_empty());
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

/// A backend with an in-memory clipboard, answering at once.
#[derive(Default)]
struct ClipboardBackend(String);

impl WindowBackend for ClipboardBackend {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32) {}
    fn quit(&mut self, _: i32) {}
    fn clipboard(&mut self, _: u32, _: u32, request: ClipboardRequest) -> ClipboardAnswer {
        ClipboardAnswer::Now(match request {
            ClipboardRequest::Write(text) => {
                self.0 = text;
                None
            }
            ClipboardRequest::Read => Some(self.0.clone()),
        })
    }
}

#[test]
fn page_clipboard_requests_reach_the_backend_and_answers_the_page() {
    let _guard = serial();
    let mut rig = rig();
    prestart(&rig.parts, 21, "clip.html");
    create_window(&mut rig.core, 21);
    load(&mut rig.core, 21, "clip.html");
    let mut backend = ClipboardBackend::default();
    let mut seen = None;
    while seen.is_none() {
        let (wc, out) = rig.outputs.recv_timeout(Duration::from_secs(20)).expect("renderer output");
        rig.core.on_renderer_output(wc, out, &mut backend);
        seen = std::iter::from_fn(|| rig.events.try_recv().ok()).find_map(|e| match e {
            UiEvent::ConsoleMessage { message, .. } if message.starts_with("clipboard:") => Some(message),
            _ => None,
        });
    }
    assert_eq!(seen.unwrap(), "clipboard:hml://share/abc");
    assert_eq!(backend.0, "hml://share/abc");
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn local_storage_lives_under_the_user_data_dir_and_survives_a_restart() {
    let _guard = serial();
    let user_data = std::env::temp_dir().join(format!("karui-prestart-userdata-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&user_data);
    karui_host::prestart::set_user_data_dir(user_data.clone());
    let store = user_data.join("Local Storage").join("karui.json");
    for (wc, expect) in [(22, "1"), (23, "2")] {
        let (core, parts) = core();
        prestart(&parts, wc, "storage.html");
        // Dropping the page closes its renderer, which saves the store as it ends.
        drop(parts.map.lock().unwrap().remove(&wc));
        assert!(join_retired(Duration::from_secs(5)));
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
        assert_eq!(stored, json!({ "n": expect }), "after page {wc}");
        drop(core);
    }
}
