//! Renderer prestart and page loads: a page started ahead of `LoadUrl` is adopted, one that was
//! not is prepared off the calling thread, output of a page that is not shown never reaches the
//! tree, and every renderer that is not adopted retires its thread. Each test uses its own web contents id; the retired
//! list is process-wide, so the tests also run one at a time.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use karui_electron::{UiCommand, UiEvent, WindowOp};
use karui_renderer::RendererOutput;
use karui_tree::Tag;
use karui_host::commands::{
    ClipboardAnswer, ClipboardRequest, HostCore, PageKey, WindowBackend, ipc_channel, join_retired, retired_renderers,
};
use karui_host::prestart::{PrestartParts, Prestarted, Prestarter, prepare_page, prepare_threads};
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
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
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
    outputs: Receiver<(PageKey, RendererOutput)>,
}

fn rig() -> Rig {
    let (events_tx, events) = unbounded_channel();
    let (out_tx, outputs) = channel();
    let out_tx = Mutex::new(out_tx);
    let mut core = HostCore::new(
        events_tx,
        Arc::new(move |key, out| {
            let _ = out_tx.lock().unwrap().send((key, out));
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
        PageKey::next(wc),
        &page_url(name),
        preload,
        (800.0, 600.0),
        parts.ipc_tap.clone(),
        Arc::clone(&parts.deliver),
    )
    .expect("preparing the fixture page");
    assert!(parts.map.lock().unwrap().insert(wc, page).is_none());
}

/// Reads renderer output until page `key` reports `Loaded`, handing everything to `core` (which
/// holds what is for a page that is not adopted yet). Returns how many batches `key` sent.
fn feed_until_loaded(rig: &mut Rig, key: PageKey) -> usize {
    let mut batches = 0;
    loop {
        let (from, out) = rig.outputs.recv_timeout(Duration::from_secs(20)).expect("renderer output");
        let loaded = from == key && matches!(out, RendererOutput::Loaded);
        batches += (from == key && matches!(out, RendererOutput::Batch(_))) as usize;
        rig.core.on_renderer_output(from, out, &mut Backend);
        if loaded {
            return batches;
        }
    }
}

/// The page waiting in the prestart map for `wc`.
fn waiting(parts_map: &Prestarted, wc: u32) -> PageKey {
    parts_map.lock().unwrap().get(&wc).expect("a prestarted page").key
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

/// Handles a `LoadUrl`; a page that was not prestarted is still being prepared on return.
fn start_load(core: &mut HostCore, wc: u32, name: &str) {
    core.handle(UiCommand::LoadUrl { web_contents_id: wc, url: page_url(name) }, &mut Backend);
}

/// Handles a `LoadUrl` and waits for the page to be installed.
fn load(core: &mut HostCore, wc: u32, name: &str) {
    start_load(core, wc, name);
    core.finish_loads(&mut Backend);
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
    let key = waiting(&rig.parts.map, 7);
    // The renderer finishes before the UI handles the load: all of it lands in `early`.
    assert!(feed_until_loaded(&mut rig, key) >= 1);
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
    let key = waiting(&rig.parts.map, 8);
    feed_until_loaded(&mut rig, key);
    load(&mut rig.core, 8, "b.html");
    assert_eq!(rig.core.renderers_spawned(), 1);
    // The new page's own output, until it has loaded.
    let new = rig.core.page_key(8).unwrap();
    let batches = feed_until_loaded(&mut rig, new);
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
    let key = waiting(&rig.parts.map, 9);
    feed_until_loaded(&mut rig, key);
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
    let key = waiting(&rig.parts.map, 10);
    feed_until_loaded(&mut rig, key);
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
fn reload_is_prestarted() {
    let _guard = serial();
    let (mut core, parts) = core();
    let map = Arc::clone(&parts.map);
    let mut prestarter = Prestarter::new(parts);
    prestarter.observe(&UiCommand::CreateWindow { id: 12, web_contents_id: 12, options: json!({}), preload: None });
    create_window(&mut core, 12);
    let mut keys = Vec::new();
    for name in ["a.html", "b.html", "b.html"] {
        prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 12, url: page_url(name) });
        keys.push(waiting(&map, 12));
        start_load(&mut core, 12, name);
        // Adopted at once: nothing is left to prepare.
        assert_eq!(core.page_key(12), keys.last().copied());
        assert!(map.lock().unwrap().is_empty());
    }
    assert_eq!(core.renderers_spawned(), 0);
    assert!(keys.windows(2).all(|k| k[1].page > k[0].page), "{keys:?}");
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

/// The paragraphs in the tree of `wc`.
fn paragraphs(core: &HostCore, wc: u32) -> usize {
    core.tree(wc).map_or(0, |t| t.count_reachable(Tag::P))
}

/// A batch that adds one more paragraph to the root, under a node id of its own.
const EXTRA_PARAGRAPH: &str = r#"[["c",900,"p",{}],["a",0,900]]"#;

#[test]
fn reload_output_of_new_page_never_reaches_old_tree() {
    let _guard = serial();
    let mut rig = rig();
    create_window(&mut rig.core, 13);
    load(&mut rig.core, 13, "a.html");
    let old = rig.core.page_key(13).unwrap();
    assert!(feed_until_loaded(&mut rig, old) >= 1);
    assert_eq!(paragraphs(&rig.core, 13), 1);

    // The reload is prestarted: its renderer reports everything while the old page is shown.
    prestart(&rig.parts, 13, "b.html");
    let new = waiting(&rig.parts.map, 13);
    assert!(new.page > old.page, "{new:?} {old:?}");
    feed_until_loaded(&mut rig, new);
    rig.core.on_renderer_output(new, RendererOutput::Batch(EXTRA_PARAGRAPH.into()), &mut Backend);
    assert_eq!(rig.core.page_key(13), Some(old));
    assert_eq!(paragraphs(&rig.core, 13), 1, "the new page's output reached the old tree");

    load(&mut rig.core, 13, "b.html");
    assert_eq!(rig.core.page_key(13), Some(new));
    assert_eq!(paragraphs(&rig.core, 13), 2, "what was held is replayed into the new tree");

    // What the old page had still in flight is dropped; the new page's batches apply.
    let another = r#"[["c",901,"p",{}],["a",0,901]]"#;
    rig.core.on_renderer_output(old, RendererOutput::Batch(another.into()), &mut Backend);
    assert_eq!(paragraphs(&rig.core, 13), 2);
    rig.core.on_renderer_output(new, RendererOutput::Batch(another.into()), &mut Backend);
    assert_eq!(paragraphs(&rig.core, 13), 3);
    assert_eq!(rig.core.error_count(), 0);
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn two_quick_loads_show_only_the_second_page() {
    let _guard = serial();
    let mut rig = rig();
    create_window(&mut rig.core, 14);
    // Both are handled before either page is ready.
    start_load(&mut rig.core, 14, "a.html");
    start_load(&mut rig.core, 14, "b.html");
    assert!(rig.core.tree(14).is_none(), "no page was prepared on this thread");
    rig.core.finish_loads(&mut Backend);
    assert_eq!(rig.core.renderers_spawned(), 2);
    let second = rig.core.page_key(14).unwrap();
    // Both renderers report; only the second page's paragraph is in the tree.
    feed_until_loaded(&mut rig, second);
    while let Ok((key, out)) = rig.outputs.recv_timeout(Duration::from_millis(300)) {
        rig.core.on_renderer_output(key, out, &mut Backend);
    }
    assert_eq!(paragraphs(&rig.core, 14), 1);
    let events = events_after(&mut rig, Duration::from_millis(100));
    let finished = events.iter().filter(|e| matches!(e, UiEvent::DidFinishLoad { .. })).count();
    assert_eq!(finished, 1, "{events:?}");
    // A's renderer was retired when its page arrived.
    assert!(retired("karui-renderer-14"), "{:?}", retired_renderers());
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn a_load_superseded_by_a_prestarted_one_is_retired() {
    let _guard = serial();
    let mut rig = rig();
    create_window(&mut rig.core, 15);
    start_load(&mut rig.core, 15, "a.html");
    prestart(&rig.parts, 15, "b.html");
    start_load(&mut rig.core, 15, "b.html");
    let second = rig.core.page_key(15).unwrap();
    assert!(!retired("karui-renderer-15"), "{:?}", retired_renderers());
    // A's page arrives after B's is shown: it is dropped and its renderer retired.
    rig.core.finish_loads(&mut Backend);
    assert!(retired("karui-renderer-15"), "{:?}", retired_renderers());
    assert_eq!(rig.core.page_key(15), Some(second));
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn a_failed_reload_keeps_the_page_and_the_old_one_does_not_finish_it() {
    let _guard = serial();
    let mut rig = rig();
    create_window(&mut rig.core, 17);
    load(&mut rig.core, 17, "a.html");
    let old = rig.core.page_key(17).unwrap();
    start_load(&mut rig.core, 17, "gone.html");
    events_after(&mut rig, Duration::from_millis(100));
    // The shown page finishes while the next one is still being read.
    rig.core.on_renderer_output(old, RendererOutput::Loaded, &mut Backend);
    let events = events_after(&mut rig, Duration::from_millis(100));
    assert!(events.iter().all(|e| !matches!(e, UiEvent::DidFinishLoad { .. })), "{events:?}");
    let failed = rig.core.finish_loads(&mut Backend);
    assert!(
        matches!(failed.as_slice(), [UiEvent::DidFailLoad { error_code: -6, url, .. }] if *url == page_url("gone.html")),
        "{failed:?}"
    );
    assert_eq!(rig.core.page_key(17), Some(old));
    assert_eq!(rig.core.error_count(), 1);
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

/// Feeds renderer output to the core until the page reports the size `want`; returns every size
/// reported on the way, `want` last.
fn sizes_until(rig: &mut Rig, want: &str) -> Vec<String> {
    let mut sizes: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while sizes.last().is_none_or(|s| s != want) {
        assert!(Instant::now() < deadline, "no {want}: the page reported {sizes:?}");
        if let Ok((key, out)) = rig.outputs.recv_timeout(Duration::from_millis(20)) {
            rig.core.on_renderer_output(key, out, &mut Backend);
        }
        sizes.extend(std::iter::from_fn(|| rig.events.try_recv().ok()).filter_map(|e| match e {
            UiEvent::ConsoleMessage { message, .. } => message.strip_prefix("size:").map(str::to_owned),
            _ => None,
        }));
    }
    sizes
}

#[test]
fn a_prestarted_reload_gets_the_windows_current_size() {
    let _guard = serial();
    let mut rig = rig();
    let map = Arc::clone(&rig.parts.map);
    let mut prestarter = Prestarter::new(PrestartParts {
        ipc_tap: rig.parts.ipc_tap.clone(),
        deliver: Arc::clone(&rig.parts.deliver),
        map: Arc::clone(&map),
    });
    prestarter.observe(&UiCommand::CreateWindow { id: 18, web_contents_id: 18, options: json!({}), preload: None });
    create_window(&mut rig.core, 18);
    load(&mut rig.core, 18, "a.html");
    // The user resizes; the prestarter only knows the size the window was created with.
    assert!(rig.core.window_changed(18, 1200, 900, false, true));
    prestarter.observe(&UiCommand::LoadUrl { web_contents_id: 18, url: page_url("size.html") });
    assert!(map.lock().unwrap().contains_key(&18));
    load(&mut rig.core, 18, "size.html");
    assert_eq!(sizes_until(&mut rig, "1200x900"), ["800x600", "1200x900"]);
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn a_resize_while_a_page_loads_reaches_it() {
    let _guard = serial();
    let mut rig = rig();
    create_window(&mut rig.core, 19);
    start_load(&mut rig.core, 19, "size.html");
    assert!(rig.core.window_changed(19, 1024, 768, false, true));
    rig.core.finish_loads(&mut Backend);
    assert_eq!(sizes_until(&mut rig, "1024x768"), ["800x600", "1024x768"]);
    rig.core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

#[test]
fn load_reads_html_off_the_ui_thread() {
    let _guard = serial();
    let (mut core, _parts) = core();
    create_window(&mut core, 16);
    load(&mut core, 16, "a.html");
    let threads = prepare_threads(16);
    assert_eq!(threads, ["karui-load-16"]);
    assert_ne!(Some(threads[0].as_str()), std::thread::current().name());
    core.close_all();
    assert!(join_retired(Duration::from_secs(3)));
}

/// A backend with an in-memory clipboard, answering at once.
#[derive(Default)]
struct ClipboardBackend(String);

impl WindowBackend for ClipboardBackend {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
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
        let (key, out) = rig.outputs.recv_timeout(Duration::from_secs(20)).expect("renderer output");
        rig.core.on_renderer_output(key, out, &mut backend);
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
