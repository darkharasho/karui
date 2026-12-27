//! The renderer runtime thread: a page's scripts run against the DOM shims, batches reach the sink
//! and host events reach the page.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use karui_electron::{renderer_user_script, RendererConfig, UiEvent};
use karui_renderer::{
    page_scripts_from_html, spawn, LayoutSource, NodeLayout, RendererBoot, RendererHandle,
    RendererInput, RendererOutput,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

const TIMEOUT: Duration = Duration::from_secs(10);

struct Page {
    handle: RendererHandle,
    outputs: Receiver<RendererOutput>,
    main_events: UnboundedReceiver<UiEvent>,
}

impl Page {
    fn start(page_script: &str, preload: Option<&str>) -> Page {
        Page::start_with_layout(page_script, preload, None)
    }

    fn start_with_layout(
        page_script: &str,
        preload: Option<&str>,
        layout: Option<std::sync::Arc<dyn LayoutSource>>,
    ) -> Page {
        Page::start_full(page_script, preload, layout, None)
    }

    fn start_with_storage(page_script: &str, storage: &Path) -> Page {
        Page::start_full(page_script, None, None, Some(storage.to_owned()))
    }

    fn start_full(
        page_script: &str,
        preload: Option<&str>,
        layout: Option<std::sync::Arc<dyn LayoutSource>>,
        storage_path: Option<PathBuf>,
    ) -> Page {
        let nonce = "n0nce".to_owned();
        let user_script = renderer_user_script(&RendererConfig {
            nonce: nonce.clone(),
            web_contents_id: 7,
            preload: preload.map(|src| (PathBuf::from("preload.js"), src.to_owned())),
            platform: "linux",
            frameless: false,
        });
        let boot = RendererBoot {
            web_contents_id: 7,
            nonce,
            user_script,
            page_scripts: vec![page_script.to_owned()],
            title: None,
            viewport: (1280.0, 720.0),
            platform: "linux",
            layout,
            storage_path,
        };
        let (tx, outputs) = channel();
        let (events, main_events) = unbounded_channel();
        let tx = std::sync::Mutex::new(tx);
        let handle = spawn(
            boot,
            events,
            Box::new(move |out| {
                let _ = tx.lock().unwrap().send(out);
            }),
        );
        Page {
            handle,
            outputs,
            main_events,
        }
    }

    /// The next output that is not `Loaded` or a `Console` line.
    fn next_raw(&self) -> RendererOutput {
        loop {
            match self.outputs.recv_timeout(TIMEOUT).expect("no output in 10 s") {
                RendererOutput::Loaded | RendererOutput::Console { .. } => {}
                other => return other,
            }
        }
    }

    /// The next output that is not `Loaded`, a `Console` line or a page-wide listener op
    /// (`[["l", type, on]]`, which listeners added in a page script bring along).
    fn next_output(&self) -> RendererOutput {
        loop {
            match self.next_raw() {
                RendererOutput::Batch(json) if json.starts_with(r#"[["l","#) => {}
                other => return other,
            }
        }
    }

    /// The next page-wide listener op, as `(type, on)`.
    fn next_listener(&self) -> (String, bool) {
        match self.next_raw() {
            RendererOutput::Batch(json) => {
                let ops: serde_json::Value = serde_json::from_str(&json).expect("a batch");
                assert_eq!(ops.as_array().map(Vec::len), Some(1), "{json}");
                assert_eq!(ops[0][0], "l", "{json}");
                (ops[0][1].as_str().unwrap().to_owned(), ops[0][2].as_bool().unwrap())
            }
            other => panic!("expected a listener op, got {other:?}"),
        }
    }

    fn send(&self, input: RendererInput) {
        self.handle.inputs.send(input).expect("renderer is gone");
    }

    fn finish(self) {
        drop(self.handle.inputs);
        self.handle.thread.join().expect("renderer thread panicked");
    }
}

#[test]
fn page_commit_reaches_sink() {
    let page = Page::start(r#"__karui.commit('[["c",2,"div",{}]]')"#, None);
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch(r#"[["c",2,"div",{}]]"#.into())
    );
    page.finish();
}

#[test]
fn open_external_reaches_the_sink() {
    let page = Page::start(r#"__karui.openExternal('https://example.com/x')"#, None);
    assert_eq!(page.next_output(), RendererOutput::OpenExternal("https://example.com/x".into()));
    page.finish();
}

#[test]
fn event_reaches_dispatcher() {
    let page = Page::start("__karui.setDispatcher((json) => __karui.commit(json))", None);
    let event = r#"{"type":"click","target":2}"#;
    page.send(RendererInput::Event(event.into()));
    assert_eq!(page.next_output(), RendererOutput::Batch(event.into()));
    page.finish();
}

/// Answers node 5 only, and records what each read asked for.
#[derive(Default)]
struct FakeLayout(std::sync::Mutex<Vec<(u64, u64, Duration)>>);

impl LayoutSource for FakeLayout {
    fn read(&self, id: u64, want: u64, timeout: Duration) -> Option<NodeLayout> {
        self.0.lock().unwrap().push((id, want, timeout));
        (id == 5).then_some(NodeLayout { x: 1.0, y: 2.0, w: 3.0, h: 4.0, visible: true, ..NodeLayout::default() })
    }
}

#[test]
fn layout_read_waits_for_the_pages_last_commit() {
    let fake = std::sync::Arc::new(FakeLayout::default());
    let page = Page::start_with_layout(
        "__karui.commit('one'); __karui.commit('two');\n\
         __karui.commit(JSON.stringify([__karui.layout(5), __karui.layout(6)]));",
        None,
        Some(fake.clone()),
    );
    assert_eq!(page.next_output(), RendererOutput::Batch("one".into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("two".into()));
    let RendererOutput::Batch(json) = page.next_output() else { panic!("no batch") };
    let read: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(read[0]["width"], 3.0);
    assert_eq!(read[0]["visible"], true);
    assert_eq!(read[1], serde_json::Value::Null);
    // Both reads wait for the page's second batch, for at most 100 ms.
    let asked = fake.0.lock().unwrap().clone();
    assert_eq!(asked, vec![(5, 2, Duration::from_millis(100)), (6, 2, Duration::from_millis(100))]);
    page.finish();
}

/// A page that registers 1000 unreachable objects with a `FinalizationRegistry` that commits
/// `cleaned` (once): that cleanup only happens when a GC runs, and the page runs none itself.
const GARBAGE_PAGE: &str = "let seen = false;\n\
    const reg = new FinalizationRegistry(() => { if (!seen) { seen = true; __karui.commit('cleaned'); } });\n\
    (() => { for (let i = 0; i < 1000; i++) reg.register({ i }, i); })();\n\
    __karui.setDispatcher((json) => __karui.commit('event'));";

#[test]
fn gc_hint_runs_a_collection_and_the_loop_goes_on() {
    let page = Page::start(GARBAGE_PAGE, None);
    page.send(RendererInput::GcHint);
    // The shrinking GC collected the garbage, so its cleanup ran; and the loop reads on after it.
    assert_eq!(page.next_output(), RendererOutput::Batch("cleaned".into()));
    page.send(RendererInput::Event(r#"{"type":"click","target":2}"#.into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("event".into()));
    page.finish();
}

#[test]
fn without_a_gc_hint_nothing_is_collected() {
    // The control for the test above: the cleanup does not come from some other GC.
    let page = Page::start(GARBAGE_PAGE, None);
    page.send(RendererInput::Event(r#"{"type":"click","target":2}"#.into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("event".into()));
    page.finish();
}

#[test]
fn invoke_goes_to_main_as_ipc() {
    let preload = "const { contextBridge, ipcRenderer } = require('electron');\n\
        contextBridge.exposeInMainWorld('api', { invoke: (c, ...a) => ipcRenderer.invoke(c, ...a) });";
    let mut page = Page::start("api.invoke('ping', 1);", Some(preload));
    // The runtime greets the main process first; the invoke follows.
    let deadline = std::time::Instant::now() + TIMEOUT;
    let payload = loop {
        match page.main_events.try_recv() {
            Ok(UiEvent::Ipc {
                web_contents_id,
                payload,
            }) => {
                assert_eq!(web_contents_id, 7);
                // The runtime's plain-text greeting is not JSON; the invoke is a v2 envelope.
                if payload.starts_with('{') {
                    break payload;
                }
            }
            Ok(_) => {}
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(_) => panic!("no invoke on main_events in 10 s"),
        }
    };
    // v2: `{"v":2,"channel":"ping","sc":"<base64 structured clone>"}`.
    let envelope: serde_json::Value = serde_json::from_str(&payload).expect("a JSON envelope");
    assert_eq!(envelope["v"], 2, "{payload}");
    assert_eq!(envelope["channel"], "ping", "{payload}");
    assert!(envelope["sc"].as_str().is_some_and(|sc| !sc.is_empty()), "{payload}");
    page.finish();
}

#[test]
fn no_node_globals() {
    let page = Page::start(
        "__karui.commit([typeof process, typeof require, typeof Buffer].join(','))",
        None,
    );
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch("undefined,undefined,undefined".into())
    );
    page.finish();
}

#[test]
fn throwing_handler_keeps_runtime_alive() {
    let page = Page::start(
        "let n = 0; __karui.setDispatcher(() => { if (n++ === 0) throw new Error('boom'); __karui.commit('alive'); });",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"a","target":2}"#.into()));
    page.send(RendererInput::Event(r#"{"type":"b","target":2}"#.into()));
    match page.next_output() {
        RendererOutput::Error(text) => assert!(text.contains("boom"), "{text}"),
        other => panic!("expected Error, got {other:?}"),
    }
    assert_eq!(page.next_output(), RendererOutput::Batch("alive".into()));
    page.finish();
}

#[test]
fn resize_updates_window_size() {
    let page = Page::start(
        "let n = 0; window.addEventListener('resize', () => { n++; \
         __karui.commit(JSON.stringify([innerWidth, innerHeight, n])); });",
        None,
    );
    page.send(RendererInput::Event(
        r#"{"type":"resize","width":800,"height":600}"#.into(),
    ));
    assert_eq!(page.next_output(), RendererOutput::Batch("[800,600,1]".into()));
    page.finish();
}

#[test]
fn undispatched_events_with_null_target_reach_document_then_window() {
    let page = Page::start(
        "document.addEventListener('keydown', () => __karui.commit('document'));\
         window.addEventListener('keydown', () => __karui.commit('window'));",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"keydown","target":null}"#.into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("document".into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("window".into()));
    page.finish();
}

#[test]
fn dom_shims_have_the_documented_shape() {
    let page = Page::start(
        "document.documentElement.style.setProperty('--a', 'b');\
         localStorage.setItem('k', 1);\
         __karui.commit(JSON.stringify([\
           document.body.__karuiContainer, typeof document.getElementById,\
           document.documentElement.style.getPropertyValue('--a'),\
           localStorage.getItem('k'), navigator.platform, String(getSelection()), typeof querySelector,\
           typeof MutationObserver, document.visibilityState]))",
        None,
    );
    // The variable goes to the host first (`v` op; see `set_property_emits_v_op`).
    assert_eq!(page.next_output(), RendererOutput::Batch(r#"[["v","--a","b"]]"#.into()));
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch(
            r#"[1,"undefined","b","1","linux","","undefined","undefined","visible"]"#.into()
        )
    );
    page.finish();
}

#[test]
fn shims_for_hml_renderer_startup() {
    // The runtime's app-region handler needs `getComputedStyle`. There is no DOMPurify
    // passthrough (no document node type, `Element` or `createElement`): READMEs are drawn by
    // `karui-markdown`, and HTML never reaches a page unsanitised.
    let page = Page::start(
        "__karui.commit(JSON.stringify([typeof document.nodeType, typeof Element,\
         getComputedStyle(document.body).getPropertyValue('--x'),\
         typeof document.createElement]))",
        None,
    );
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch(r#"["undefined","undefined","","undefined"]"#.into())
    );
    page.finish();
}

fn stage_html() -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stage/karui/out/renderer/index.html");
    if path.exists() {
        return Some(path);
    }
    if std::env::var("KARUI_REQUIRE_STAGE").as_deref() == Ok("1") {
        panic!("no stage at {} (KARUI_REQUIRE_STAGE=1)", path.display());
    }
    println!("SKIPPED: no stage");
    None
}

#[test]
fn scripts_from_hml_index() {
    let Some(index) = stage_html() else { return };
    let dir = index.parent().unwrap();
    let (scripts, title) =
        page_scripts_from_html(&std::fs::read_to_string(&index).unwrap(), dir).unwrap();
    assert_eq!(scripts.len(), 1);
    let bundle = std::fs::read_dir(dir.join("assets"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "js"))
        .unwrap();
    assert_eq!(scripts[0], std::fs::read_to_string(bundle).unwrap());
    assert_eq!(title.as_deref(), Some("HML"));
}

#[test]
fn inline_script_is_kept() {
    let dir = std::env::temp_dir().join(format!("karui-renderer-html-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.js"), "b()").unwrap();
    let (scripts, title) = page_scripts_from_html(
        "<html><head><title>T</title></head><script>a()</script><script src=\"b.js\"></script>",
        &dir,
    )
    .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(scripts, ["a()", "b()"]);
    assert_eq!(title.as_deref(), Some("T"));
}

/// As in Chromium, a script that can't be read doesn't fail the page: it logs to the console.
#[test]
fn missing_script_logs_instead_of_failing_the_page() {
    let dir = std::env::temp_dir().join(format!("karui-renderer-missing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (scripts, _) =
        page_scripts_from_html("<script src=\"gone.js\"></script><script>a()</script>", &dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        scripts,
        [r#"console.error("Failed to load resource: net::ERR_FILE_NOT_FOUND (gone.js)");"#, "a()"]
    );
}

fn expect_error_then_batch(page: &Page, needle: &str, batch: &str) {
    match page.next_output() {
        RendererOutput::Error(text) => assert!(text.contains(needle), "{text}"),
        other => panic!("expected Error, got {other:?}"),
    }
    assert_eq!(page.next_output(), RendererOutput::Batch(batch.into()));
}

#[test]
fn absent_dom_api_in_dispatcher_is_an_error_and_runtime_survives() {
    let page = Page::start(
        "let n = 0; __karui.setDispatcher(() => { if (n++ === 0) document.querySelector('x'); \
         __karui.commit('alive'); });",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"a","target":2}"#.into()));
    page.send(RendererInput::Event(r#"{"type":"b","target":2}"#.into()));
    expect_error_then_batch(&page, "querySelector", "alive");
    page.finish();
}

#[test]
fn throwing_timer_callback_is_an_error_and_runtime_survives() {
    let page = Page::start(
        "setTimeout(() => { throw new Error('timer boom'); }, 1);\
         setTimeout(() => __karui.commit('alive'), 100);",
        None,
    );
    expect_error_then_batch(&page, "timer boom", "alive");
    page.finish();
}

#[test]
fn throwing_animation_frame_is_an_error_and_runtime_survives() {
    let page = Page::start(
        "requestAnimationFrame(() => { throw new Error('raf boom'); });\
         setTimeout(() => __karui.commit('alive'), 100);",
        None,
    );
    expect_error_then_batch(&page, "raf boom", "alive");
    page.finish();
}

#[test]
fn one_throwing_listener_does_not_stop_the_others() {
    let page = Page::start(
        "window.addEventListener('x', () => { throw new Error('first'); });\
         window.addEventListener('x', () => __karui.commit('second'));\
         __karui.setDispatcher(() => window.dispatchEvent({ type: 'x' }));",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"go","target":2}"#.into()));
    expect_error_then_batch(&page, "first", "second");
    page.finish();
}

#[test]
fn setup_failure_reaches_the_sink() {
    // The error's `stack` getter throws, so the setup script's own error handling fails.
    let page = Page::start("throw { get stack() { throw new Error('inner'); } };", None);
    match page.next_output() {
        RendererOutput::Error(text) => assert!(text.contains("inner"), "{text}"),
        other => panic!("expected Error, got {other:?}"),
    }
    page.finish();
}

#[test]
fn live_timers_do_not_keep_the_thread_after_inputs_close() {
    let page = Page::start(
        "setInterval(() => {}, 50); requestAnimationFrame(function f() { requestAnimationFrame(f); });\
         __karui.commit('up');",
        None,
    );
    assert_eq!(page.next_output(), RendererOutput::Batch("up".into()));
    let Page { handle, .. } = page;
    drop(handle.inputs);
    let (done, joined) = channel();
    std::thread::spawn(move || {
        let _ = handle.thread.join();
        let _ = done.send(());
    });
    joined.recv_timeout(TIMEOUT).expect("renderer thread still running 10 s after inputs closed");
}

#[test]
fn listener_ops_follow_the_first_add_and_the_last_remove() {
    let page = Page::start(
        "const f = () => {}, g = () => {};\
         document.addEventListener('mousedown', f);\
         document.addEventListener('mousedown', f);\
         window.addEventListener('mousedown', g, true);\
         window.addEventListener('keyup', f, { capture: true });\
         document.removeEventListener('mousedown', f);\
         window.removeEventListener('mousedown', g, true);\
         window.removeEventListener('keyup', f);\
         window.removeEventListener('keyup', f, true);",
        None,
    );
    // `mousedown`: on at the first add; a repeat and a second target change nothing; off at the
    // last remove (the capture flag is part of a listener's identity). `keyup`: a bubble remove
    // of a capture listener removes nothing.
    assert_eq!(page.next_listener(), ("mousedown".into(), true));
    assert_eq!(page.next_listener(), ("keyup".into(), true));
    assert_eq!(page.next_listener(), ("mousedown".into(), false));
    assert_eq!(page.next_listener(), ("keyup".into(), false));
    page.finish();
}

#[test]
fn capture_listeners_run_in_their_own_phase() {
    let page = Page::start(
        "const log = [];\
         document.addEventListener('x', () => log.push('document'));\
         window.addEventListener('x', () => log.push('window'));\
         document.addEventListener('x', () => log.push('document capture'), true);\
         window.addEventListener('x', () => log.push('window capture'), { capture: true });\
         __karui.setDispatcher(() => {\
           const e = { type: 'x' };\
           window.dispatchEvent(e, 'capture'); document.dispatchEvent(e, 'capture');\
           log.push('target');\
           document.dispatchEvent(e, 'bubble'); window.dispatchEvent(e, 'bubble');\
           __karui.commit(log.join(','));\
         });",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"go","target":2}"#.into()));
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch("window capture,document capture,target,document,window".into())
    );
    page.finish();
}

#[test]
fn visibility_and_window_focus_events() {
    let page = Page::start(
        "const log = [document.visibilityState];\
         document.addEventListener('visibilitychange', () => log.push('doc:' + document.visibilityState));\
         window.addEventListener('visibilitychange', () => log.push('win:' + document.hidden));\
         document.addEventListener('blur', () => log.push('doc blur'));\
         window.addEventListener('blur', () => log.push('blur'));\
         window.addEventListener('focus', () => { log.push('focus'); __karui.commit(log.join(',')); });",
        None,
    );
    for event in [
        r#"{"type":"visibilitychange","state":"hidden"}"#,
        r#"{"type":"blur","target":null}"#,
        r#"{"type":"visibilitychange","state":"visible"}"#,
        r#"{"type":"focus","target":null}"#,
    ] {
        page.send(RendererInput::Event(event.into()));
    }
    // Window focus and blur are for `window` alone.
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch(
            "visible,doc:hidden,win:true,blur,doc:visible,win:false,focus".into()
        )
    );
    page.finish();
}

#[test]
fn set_property_emits_v_op() {
    // HML's gameTheme.ts sets and removes the accent tokens on documentElement.style. Setting a
    // value it already has, or removing one that is not set, sends nothing; the page reads its
    // own values back from the JS side.
    let page = Page::start(
        "const style = document.documentElement.style;\
         style.setProperty('--color-ember', '#00ff00');\
         style.setProperty('--color-ember', '#00ff00');\
         style.setProperty('--color-ember-hover', 'color-mix(in oklab, #00ff00 82%, white)');\
         const seen = [style.getPropertyValue('--color-ember')];\
         seen.push(style.removeProperty('--color-ember-hover'), style.removeProperty('--color-ember-hover'));\
         seen.push(style.getPropertyValue('--color-ember-hover'));\
         style.setProperty('--color-ember', '');\
         style.setProperty('--color-ember', null);\
         seen.push(style.getPropertyValue('--color-ember'));\
         __karui.commit(JSON.stringify(seen));",
        None,
    );
    let mut got = Vec::new();
    loop {
        match page.next_output() {
            RendererOutput::Batch(json) if json.starts_with(r#"[["v","#) => got.push(json),
            RendererOutput::Batch(json) => {
                assert_eq!(json, r##"["#00ff00","color-mix(in oklab, #00ff00 82%, white)","","",""]"##);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(
        got,
        [
            r##"[["v","--color-ember","#00ff00"]]"##,
            r##"[["v","--color-ember-hover","color-mix(in oklab, #00ff00 82%, white)"]]"##,
            r#"[["v","--color-ember-hover",null]]"#,
            r#"[["v","--color-ember",null]]"#,
        ]
    );
    page.finish();
}

#[test]
fn root_data_attributes_become_rattr_ops() {
    // HML's gameTheme.ts: `root.dataset.gameColors = ''` / `delete root.dataset.gameColors`.
    // Setting a value it already has sends nothing; other attributes stay local.
    let page = Page::start(
        "const root = document.documentElement;\
         root.dataset.gameColors = '';\
         root.dataset.gameColors = '';\
         const seen = [root.dataset.gameColors, 'gameColors' in root.dataset, root.getAttribute('data-game-colors')];\
         delete root.dataset.gameColors;\
         root.setAttribute('data-theme-id', 7);\
         root.setAttribute('lang', 'en');\
         seen.push(root.dataset.themeId, root.hasAttribute('data-theme-id'), root.getAttribute('lang'), Object.keys(root.dataset));\
         root.removeAttribute('data-theme-id');\
         root.removeAttribute('data-theme-id');\
         seen.push('gameColors' in root.dataset, root.getAttribute('data-theme-id'));\
         __karui.commit(JSON.stringify(seen));",
        None,
    );
    let mut got = Vec::new();
    loop {
        match page.next_output() {
            RendererOutput::Batch(json) if json.starts_with(r#"[["rattr","#) => got.push(json),
            RendererOutput::Batch(json) => {
                assert_eq!(json, r#"["",true,"","7",true,"en",["themeId"],false,null]"#);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(
        got,
        [
            r#"[["rattr","data-game-colors",""]]"#,
            r#"[["rattr","data-game-colors",null]]"#,
            r#"[["rattr","data-theme-id","7"]]"#,
            r#"[["rattr","data-theme-id",null]]"#,
        ]
    );
    page.finish();
}

#[test]
fn get_selection_to_string_reflects_host_selection() {
    // Owner decision O1: `getSelection()` is the selection in the focused text block, as the
    // host's last `selectionchange` said. HML's context menu offers Copy when it is not empty.
    let page = Page::start(
        "const seen = [];\
         const show = () => { const s = getSelection(); return [String(s), s.toString(), s.rangeCount, s.isCollapsed]; };\
         seen.push(show());\
         document.addEventListener('selectionchange', () => {\
           seen.push(show());\
           if (seen.length === 3) __karui.commit(JSON.stringify(seen));\
         });",
        None,
    );
    for event in [
        r#"{"type":"selectionchange","text":"log line"}"#,
        r#"{"type":"selectionchange","text":""}"#,
    ] {
        page.send(RendererInput::Event(event.into()));
    }
    assert_eq!(
        page.next_output(),
        RendererOutput::Batch(r#"[["","",0,true],["log line","log line",1,false],["","",0,true]]"#.into())
    );
    page.finish();
}

#[test]
fn selectionchange_reaches_document_with_a_dispatcher_installed() {
    // With `@karui/react-dom`'s dispatcher in place the event still updates the selection and
    // reaches `document` listeners; the dispatcher does not see it.
    let page = Page::start(
        "__karui.setDispatcher((json) => __karui.commit('dispatcher ' + json));\
         document.addEventListener('selectionchange', () => __karui.commit('doc ' + getSelection().toString()));",
        None,
    );
    page.send(RendererInput::Event(r#"{"type":"selectionchange","text":"abc"}"#.into()));
    assert_eq!(page.next_output(), RendererOutput::Batch("doc abc".into()));
    page.finish();
}

/// A fresh store path under the system temp folder.
fn store_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("karui-storage-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("Local Storage").join("karui.json")
}

fn committed_text(page: &Page) -> String {
    match page.next_output() {
        RendererOutput::Batch(json) => json,
        other => panic!("expected a batch, got {other:?}"),
    }
}

#[test]
fn clipboard_write_then_read_roundtrips() {
    let page = Page::start(
        r#"navigator.clipboard.writeText('share-code-42')
             .then(() => navigator.clipboard.readText())
             .then((t) => __karui.commit(JSON.stringify([['t', t]])))"#,
        None,
    );
    // This test is the UI thread: it owns a clipboard and answers each request.
    let mut clipboard = String::new();
    loop {
        match page.next_output() {
            RendererOutput::ClipboardWrite { local_id, text } => {
                clipboard = text;
                page.send(RendererInput::Clipboard { local_id, text: None });
            }
            RendererOutput::ClipboardRead { local_id } => {
                page.send(RendererInput::Clipboard { local_id, text: Some(clipboard.clone()) });
            }
            RendererOutput::Batch(json) => {
                assert_eq!(json, r#"[["t","share-code-42"]]"#);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    page.finish();
}

#[test]
fn clipboard_read_of_an_empty_clipboard_is_an_empty_string() {
    let page = Page::start(
        "navigator.clipboard.readText().then((t) => __karui.commit(JSON.stringify([[typeof t, t]])))",
        None,
    );
    let RendererOutput::ClipboardRead { local_id } = page.next_output() else { panic!("no read") };
    page.send(RendererInput::Clipboard { local_id, text: None });
    assert_eq!(committed_text(&page), r#"[["string",""]]"#);
    page.finish();
}

#[test]
fn local_storage_survives_page_restart() {
    let path = store_path("restart");
    let page = Page::start_with_storage(
        "localStorage.setItem('accent:repo', '#ff8800'); localStorage.setItem('b', '2'); localStorage.removeItem('b')",
        &path,
    );
    // Nothing waits for the 250 ms timer: closing the page flushes.
    page.finish();
    assert!(path.exists(), "no store file at {}", path.display());

    let page = Page::start_with_storage(
        "__karui.commit(JSON.stringify([[localStorage.getItem('accent:repo'), localStorage.getItem('b'), localStorage.length]]))",
        &path,
    );
    assert_eq!(committed_text(&page), r##"[["#ff8800",null,1]]"##);
    page.finish();
}

#[test]
fn another_windows_keys_survive_a_write() {
    let path = store_path("merge");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // The page starts when the file holds `a`; another window then adds `other` before this one
    // writes `mine`.
    std::fs::write(&path, r#"{"a":"1"}"#).unwrap();
    let page = Page::start_with_storage(
        "setTimeout(() => localStorage.setItem('mine', 'x'), 300); setTimeout(() => __karui.commit('[[1]]'), 900)",
        &path,
    );
    std::fs::write(&path, r#"{"a":"1","other":"2"}"#).unwrap();
    assert_eq!(committed_text(&page), "[[1]]");
    page.finish();
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"a":"1","other":"2","mine":"x"}));
}

#[test]
fn corrupt_store_is_set_aside() {
    let path = store_path("corrupt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ not json").unwrap();
    let page = Page::start_with_storage(
        "__karui.commit(JSON.stringify([[localStorage.length]])); localStorage.setItem('k', 'v')",
        &path,
    );
    let (mut warnings, mut batch) = (Vec::new(), None);
    while batch.is_none() {
        match page.outputs.recv_timeout(TIMEOUT).expect("no output in 10 s") {
            RendererOutput::Console { level, message } if level == "warning" => warnings.push(message),
            RendererOutput::Batch(json) if !json.starts_with(r#"[["l","#) => batch = Some(json),
            _ => {}
        }
    }
    assert_eq!(batch.unwrap(), "[[0]]");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("karui.json"), "{warnings:?}");
    assert_eq!(std::fs::read_to_string(path.with_file_name("karui.json.bad")).unwrap(), "{ not json");
    page.finish();
    // The page started empty and kept working: its own write made a fresh store.
    let stored = std::fs::read_to_string(&path).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&stored).unwrap(), serde_json::json!({"k":"v"}));
}

#[test]
fn writes_are_debounced_and_atomic() {
    let path = store_path("debounce");
    let page = Page::start_with_storage(
        // 100 writes 5 ms apart: 500 ms in all, so a timer that was not restarted would fire twice.
        "let i = 0; \
         const tick = () => { localStorage.setItem('k', String(i)); if (++i < 100) setTimeout(tick, 5); \
           else setTimeout(() => __karui.commit('[[0]]'), 700); }; \
         tick();",
        &path,
    );
    assert_eq!(committed_text(&page), "[[0]]");
    // 100 quick writes became one file write, made after the quiet period...
    assert_eq!(karui_renderer::storage_file_writes(&path), 1);
    // ...and closing the page, with nothing changed since, writes nothing more.
    page.finish();
    assert_eq!(karui_renderer::storage_file_writes(&path), 1);
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"k":"99"}));
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(leftovers, ["karui.json"], "a temp file was left behind");
}

#[test]
fn concurrent_saves_keep_every_windows_keys_and_leave_no_temp_files() {
    let path = store_path("concurrent");
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let path = path.clone();
            std::thread::spawn(move || {
                for i in 0..20 {
                    let patch = serde_json::json!({"set": {format!("w{t}-{i}"): "v"}}).to_string();
                    karui_renderer::save_storage_patch(&path, &patch).expect("a save");
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored.as_object().unwrap().len(), 160);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "a temp file was left");
}

#[test]
fn two_pages_closing_together_keep_both_windows_keys() {
    let path = store_path("two-pages");
    let a = Page::start_with_storage("localStorage.setItem('from-a', '1')", &path);
    let b = Page::start_with_storage("localStorage.setItem('from-b', '2')", &path);
    // Let both scripts run, then close both at once.
    std::thread::sleep(Duration::from_millis(300));
    let (ta, tb) = (std::thread::spawn(move || a.finish()), std::thread::spawn(move || b.finish()));
    ta.join().unwrap();
    tb.join().unwrap();
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"from-a": "1", "from-b": "2"}));
}

#[test]
fn a_failed_save_keeps_the_changes_for_a_later_one() {
    let path = store_path("failing");
    // A plain file where the `Local Storage` folder should be: every save fails.
    let blocker = path.parent().unwrap().to_owned();
    std::fs::create_dir_all(blocker.parent().unwrap()).unwrap();
    std::fs::write(&blocker, "in the way").unwrap();
    let page = Page::start_with_storage(
        "localStorage.setItem('kept', 'yes'); setTimeout(() => __karui.commit('[[0]]'), 1500)",
        &path,
    );
    let mut warned = false;
    let mut cleared = false;
    loop {
        match page.outputs.recv_timeout(TIMEOUT).expect("no output in 10 s") {
            RendererOutput::Console { level, message } if level == "warning" && message.contains("could not save") => {
                warned = true;
                if !cleared {
                    cleared = true;
                    std::fs::remove_file(&blocker).unwrap();
                }
            }
            RendererOutput::Batch(json) if json == "[[0]]" => break,
            _ => {}
        }
    }
    assert!(warned, "the failed save should warn");
    page.finish();
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"kept": "yes"}));
}

#[test]
fn a_store_that_goes_bad_mid_session_is_set_aside() {
    let path = store_path("midbad");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    karui_renderer::save_storage_patch(&path, r#"{"set":{"a":"1"}}"#).unwrap();
    std::fs::write(&path, "garbage").unwrap();
    karui_renderer::save_storage_patch(&path, r#"{"set":{"b":"2"}}"#).unwrap();
    assert_eq!(std::fs::read_to_string(path.with_file_name("karui.json.bad")).unwrap(), "garbage");
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"b": "2"}));
}
