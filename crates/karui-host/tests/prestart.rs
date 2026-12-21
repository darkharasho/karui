//! Renderer prestart: a page started ahead of `LoadUrl` is adopted, and every prestart that is
//! not adopted retires its renderer thread. Each test uses its own web contents id; the retired
//! list is process-wide, so the tests also run one at a time.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use karui_electron::{UiCommand, WindowOp};
use karui_host::commands::{HostCore, WindowBackend, join_retired, retired_renderers};
use karui_host::prestart::{PrestartParts, Prestarter, prepare_page};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;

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

fn core() -> (HostCore, PrestartParts) {
    let (events, _keep) = unbounded_channel();
    // The receiver lives as long as the test needs it: leak it, the process is short-lived.
    std::mem::forget(_keep);
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let parts = core.enable_prestart();
    (core, parts)
}

fn prestart(parts: &PrestartParts, wc: u32, name: &str) {
    let page = prepare_page(
        wc,
        &page_url(name),
        None,
        (800.0, 600.0),
        parts.ipc_tap.clone(),
        Arc::clone(&parts.deliver),
    )
    .expect("preparing the fixture page");
    assert!(parts.map.lock().unwrap().insert(wc, page).is_none());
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
