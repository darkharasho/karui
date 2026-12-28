//! The bench report the host posts at the first screen.

use std::io::{Read, Write};
use std::net::TcpListener;

use karui_host::bench::{first_screen, post_report, report_body, FirstScreen};

#[test]
fn report_body_has_the_probe_shape() {
    let v: serde_json::Value = serde_json::from_str(&report_body(432, 3)).unwrap();
    assert_eq!(v["engine"], "karui");
    assert_eq!(v["gridSinceLaunch"], 432);
    assert_eq!(v["errors"], 3);
}

#[test]
fn posts_the_body_to_the_path() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/report", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = conn.read(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            if let Some(i) = text.find("\r\n\r\n")
                && text.len() >= i + 4 + 20
            {
                break;
            }
        }
        conn.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").unwrap();
        String::from_utf8(got).unwrap()
    });
    post_report(&url, r#"{"errors":0,"x":1234}"#).unwrap();
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /report HTTP/1.1\r\n"), "{request}");
    assert!(request.contains("Content-Length: 21\r\n"), "{request}");
    assert!(request.ends_with(r#"{"errors":0,"x":1234}"#), "{request}");
}

#[test]
fn rejects_a_url_that_is_not_http() {
    assert!(post_report("https://127.0.0.1:1/x", "{}").is_err());
}

#[test]
fn first_screen_waits_for_the_window() {
    assert_eq!(first_screen(&[(2, 12, false)]), FirstScreen::WaitingForWindow(2));
}

#[test]
fn first_screen_ready_when_shown() {
    assert_eq!(first_screen(&[(2, 12, true)]), FirstScreen::Ready(2));
}

#[test]
fn first_screen_not_yet_below_ten() {
    assert_eq!(first_screen(&[(2, 9, true)]), FirstScreen::NotYet);
}

// --- `--bench-drive`: scroll and typing after the first screen, on GPUI's test platform ---

mod drive {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui::TestAppContext;
    use karui_electron::{EditCommand, WindowOp};
    use karui_host::bench::interactive_body;
    use karui_host::bench_drive::{self, DriveResult, DriveSpec};
    use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
    use karui_host::text_input;
    use karui_host::view::{EventSink, WindowView};
    use karui_renderer::RendererOutput;
    use karui_tree::{NodeKind, StyleTable, Tree, decode_batch};
    use serde_json::Value;
    use tokio::sync::mpsc::unbounded_channel;

    /// What the app's backend keeps of an applied batch: what it touched, for the view's pieces.
    #[derive(Default)]
    struct Touched(Vec<u64>, karui_tree::Cascade);

    impl WindowBackend for Touched {
        fn node_focus(&mut self, _: karui_host::commands::PageKey, _: NodeFocus) {}
        fn edit(&mut self, _: u32, _: EditCommand) {}
        fn create(&mut self, _: u32, _: u32, _: &Value) {}
        fn op(&mut self, _: u32, _: WindowOp) {}
        fn batch_applied(&mut self, _: u32, touched: &[u64], cascade: karui_tree::Cascade) {
            self.0.extend_from_slice(touched);
            self.1.insert(cascade);
        }
        fn quit(&mut self, _: i32) {}
    }

    fn styles() -> StyleTable {
        StyleTable::from_json(
            r#"{"classes":{
                "scroller":{"variant":"base","order":1,"decl":{"width":{"px":200},"height":{"px":200},"overflowY":"scroll"}},
                "tall":{"variant":"base","order":2,"decl":{"width":{"px":180},"height":{"px":3000}}},
                "box":{"variant":"base","order":3,"decl":{"width":{"px":160},"height":{"px":30}}}
            },"root":{"fontSize":14}}"#,
        )
        .unwrap()
    }

    /// A page with HML's two bench nodes: a scrolling grid (3000 px tall, so 60 steps of 120 px
    /// reach the end and come back) and a controlled search input.
    const PAGE: &str = r#"[
        ["c",4,"div",{"className":"tall"}],
        ["c",3,"main",{"className":"scroller","data-bench":"grid-scroll"}],["a",3,4],["a",0,3],
        ["c",5,"input",{"className":"box","type":"search","value":"","onChange":true,"data-bench":"game-search"}],["a",0,5]
    ]"#;

    struct Drove {
        result: DriveResult,
        /// The grid's largest scroll offset seen.
        scrolled: f32,
        core: Rc<RefCell<HostCore>>,
        /// What the page heard (event type, field events only), each with the number of frames
        /// simulated before it.
        heard: Vec<(String, u32)>,
    }

    /// Runs the drive on a headless window (GPUI's test platform), one 16 ms turn per frame. With
    /// `answer`, the page (this test) answers each `input` it heard by the end of a turn at the
    /// start of the next turn, before that turn's frame, as React on the renderer thread would;
    /// the view is told what the batch touched, and frames draw only what changed. Without, the
    /// page never takes the typed text.
    fn drive(cx: &mut TestAppContext, answer: bool, spec: DriveSpec) -> Drove {
        drive_with(cx, answer, spec, false)
    }

    /// As [`drive`]; with `inactive`, the window is deactivated (another window has focus) before
    /// the drive starts.
    fn drive_with(cx: &mut TestAppContext, answer: bool, spec: DriveSpec, inactive: bool) -> Drove {
        let answers = if answer { Answers::BeforeTheFrame } else { Answers::Never };
        drive_page(cx, PAGE, answers, spec, inactive)
    }

    /// When the test page answers what it heard.
    #[derive(Clone, Copy, PartialEq)]
    enum Answers {
        Never,
        /// At the start of the next turn, before its frame.
        BeforeTheFrame,
        /// 1 ms into the next turn's frame, after its start (a next-frame callback that runs after
        /// the drive's): that frame does not draw it.
        JustAfterTheFrameStarted,
    }

    /// As [`drive_with`], on page `page` (which has [`PAGE`]'s two bench nodes).
    fn drive_page(cx: &mut TestAppContext, page: &str, answers: Answers, spec: DriveSpec, inactive: bool) -> Drove {
        let (events, _rx) = unbounded_channel();
        let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
        let mut tree = Tree::new();
        tree.apply(decode_batch(page).unwrap()).unwrap();
        core.attach_static_page(1, 1, tree, styles());
        let core = Rc::new(RefCell::new(core));
        let inputs: Rc<RefCell<Vec<String>>> = Rc::default();
        let scrolled: Rc<RefCell<f32>> = Rc::default();
        let frames = Rc::new(std::cell::Cell::new(0u32));
        let heard: Rc<RefCell<Vec<(String, u32)>>> = Rc::default();
        let sink: EventSink = {
            let (inputs, frames, heard) = (inputs.clone(), frames.clone(), heard.clone());
            Rc::new(move |json| {
                let event: Value = serde_json::from_str(&json).unwrap();
                if event["target"] == 5 {
                    heard.borrow_mut().push((event["type"].as_str().unwrap_or_default().to_owned(), frames.get()));
                }
                if event["type"] == "input" && event["target"] == 5 {
                    inputs.borrow_mut().push(event["value"].as_str().unwrap().to_owned());
                }
            })
        };
        cx.update(text_input::bind_keys);
        let page = core.clone();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let mut view = WindowView::new(page, 1).with_sink(sink);
            view.attach(window, cx);
            view
        });
        cx.update(|window, _| window.activate_window());
        for _ in 0..2 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }

        if inactive {
            cx.deactivate_window();
            assert!(!cx.update(|window, _| window.is_window_active()), "the window starts inactive");
        }
        let result: Rc<RefCell<Option<DriveResult>>> = Rc::default();
        {
            let (result, view) = (result.clone(), view.clone());
            cx.update(|window, app| {
                bench_drive::start(window.window_handle(), view, spec, app, move |r| *result.borrow_mut() = Some(r));
            });
        }
        // The test platform has no frame loop: each turn is one 16 ms frame.
        for _ in 0..3000 {
            if result.borrow().is_some() {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(16));
            // The page answers what it heard by the last frame; the view is told what the batch
            // touched, as the app's backend tells it.
            let answer = {
                let (core, view) = (core.clone(), view.clone());
                move |heard: Vec<String>, app: &mut gpui::App| {
                    for value in heard {
                        let batch = format!(r#"[["p",5,{{"value":{}}},[]]]"#, serde_json::to_string(&value).unwrap());
                        let mut touched = Touched::default();
                        core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::Batch(batch.into()), &mut touched);
                        view.update(app, |v, cx| v.batch_applied(&touched.0, touched.1, cx));
                    }
                }
            };
            let heard_now = inputs.take();
            match answers {
                Answers::Never => {}
                Answers::BeforeTheFrame => cx.update(|_, app| answer(heard_now, app)),
                Answers::JustAfterTheFrameStarted => {
                    let executor = cx.executor().clone();
                    cx.update(|window, _| {
                        window.on_next_frame(move |_, app| {
                            // The clock alone: `advance_clock` would run the drive here, inside
                            // the frame.
                            let test = executor.dispatcher().as_test().expect("the test platform");
                            test.scheduler().clock().advance(Duration::from_millis(1));
                            answer(heard_now, app);
                        })
                    });
                }
            }
            cx.run_until_parked();
            // A frame: draws what changed (a window with nothing new only ticks).
            cx.update(|window, app| window.simulate_next_frame(app));
            frames.set(frames.get() + 1);
            cx.run_until_parked();
            let top = view.read_with(cx, |v, _| v.bench_scroll_metrics(3)).map_or(0.0, |(top, _)| top);
            let mut most = scrolled.borrow_mut();
            *most = most.max(top);
        }
        let result = result.borrow_mut().take().expect("the drive finished");
        println!("{result:?} (most scrolled {})", scrolled.borrow());
        let scrolled = *scrolled.borrow();
        let heard = heard.borrow().clone();
        Drove { result, scrolled, core, heard }
    }

    /// The driver scrolls 60 times and types `valheim`; every step and keystroke is timed.
    #[gpui::test]
    fn bench_drive_records_60_scroll_frames_and_7_keystrokes(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, ..DriveSpec::default() };
        assert_eq!((spec.scroll_steps, spec.scroll_px, spec.type_text.as_str()), (60, 120.0, "valheim"));
        let Drove { result, scrolled, core, .. } = drive(cx, true, spec);
        assert_eq!(result.fail, None);
        assert_eq!(result.frame_ms.len(), 60, "{result:?}");
        assert!(result.frame_ms.iter().all(|&f| f > 0.0), "{result:?}");
        assert_eq!(result.type_ms.len(), 7, "{result:?}");
        assert!(result.type_ms.iter().all(|&t| t > 0.0), "{result:?}");
        assert!(scrolled >= 2000.0, "the grid scrolled to its end: {scrolled}");
        let value = {
            let core = core.borrow();
            match &core.tree(1).unwrap().node(5).unwrap().kind {
                NodeKind::Element { props, .. } => props.value.clone(),
                _ => None,
            }
        };
        assert_eq!(value.as_deref(), Some("valheim"));

        // What the host posts: the probe's shape, marked as the interactive report.
        let v: Value = serde_json::from_str(&interactive_body(&result, 0)).unwrap();
        assert_eq!(v["engine"], "karui");
        assert_eq!(v["phase"], "interactive");
        assert_eq!(v["frameMs"].as_array().unwrap().len(), 60);
        assert_eq!(v["typeMs"].as_array().unwrap().len(), 7);
        assert!(v["driveStart"].as_f64().is_some());
        assert_eq!(v["windowActive"], true, "the drive asks for the window to be active");
    }

    /// Frames keep running through the whole typing phase, between keys too, as the Electron
    /// probe's `requestAnimationFrame` loop keeps Chromium's: an idle GPUI window answers a frame
    /// request with an immediate frame off the compositor's clock, which could be a key's drawing
    /// frame. Typing 7 keys 120 ms apart spans about 6 x 120 / 16 = 45 frames on this platform;
    /// the drive's own waits alone see about 3 a key.
    #[gpui::test]
    fn bench_drive_keeps_frames_running_while_typing(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 3, ..DriveSpec::default() };
        let Drove { result, .. } = drive(cx, true, spec);
        assert_eq!(result.fail, None);
        assert_eq!(result.type_ms.len(), 7, "{result:?}");
        assert!(result.typing_frames >= 45, "frames seen through typing: {}", result.typing_frames);
    }

    /// The drive's frames are profiled, each tagged with the phase it was drawn in, and the
    /// interactive report carries them (camelCase keys).
    #[gpui::test]
    fn interactive_body_carries_frame_profile(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 3, type_text: "va".into(), ..DriveSpec::default() };
        let Drove { result, .. } = drive(cx, true, spec);
        assert_eq!(result.fail, None);
        let v: Value = serde_json::from_str(&interactive_body(&result, 0)).unwrap();
        let frames = v["frameProfile"].as_array().expect("frameProfile is an array");
        assert!(!frames.is_empty(), "{v}");
        assert!(frames[0]["nodesBuilt"].as_u64().is_some_and(|n| n > 0), "{}", frames[0]);
        for key in ["walk", "style", "build", "layout", "paint", "present"] {
            assert!(frames[0][key].as_f64().is_some(), "{key}: {}", frames[0]);
        }
        for key in ["stylesComputed", "wholeTreePasses", "elements"] {
            assert!(frames[0][key].as_u64().is_some(), "{key}: {}", frames[0]);
        }
        let phases: Vec<&str> = frames.iter().map(|f| f["phase"].as_str().expect("every frame has a phase")).collect();
        assert!(phases.contains(&"scroll") && phases.contains(&"typing"), "{phases:?}");
        // Scroll frames come before typing frames.
        let first_typing = phases.iter().position(|p| *p == "typing").unwrap();
        assert!(phases[first_typing..].iter().all(|p| *p == "typing"), "{phases:?}");
    }

    /// Every timed key is traced through the round trip, its stages in order, and the trace ends
    /// where the sample does.
    #[gpui::test]
    fn typing_trace_stages_are_ordered_and_complete(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 3, ..DriveSpec::default() };
        let Drove { result, .. } = drive(cx, true, spec.clone());
        assert_eq!(result.fail, None);
        assert_eq!(result.typing_trace.len(), 7, "{result:?}");
        for (k, t) in result.typing_trace.iter().enumerate() {
            let (Some(sent), Some(received), Some(applied)) = (t.event_sent, t.batch_received, t.batch_applied) else {
                panic!("key {k}: the host's stamps are all made: {t:?}");
            };
            assert!(
                0.0 <= sent && sent <= received && received <= applied && applied <= t.drawn && t.drawn < t.presented,
                "key {k}: {t:?}"
            );
            assert_eq!(t.presented, result.type_ms[k], "key {k} ends where its sample does: {t:?}");
            assert!((t.key_at - (spec.key_interval_ms * k as u64) as f64).abs() < 20.0, "key {k}: {t:?}");
            // No renderer here: its stamps are missing, not made up.
            assert_eq!((t.event_dequeued, t.batch_sent), (None, None), "key {k}: {t:?}");
        }
        let v: Value = serde_json::from_str(&interactive_body(&result, 0)).unwrap();
        let posted = v["typingTrace"].as_array().expect("typingTrace is posted");
        assert_eq!(posted.len(), 7);
        for key in ["keyAt", "eventSent", "batchReceived", "batchApplied", "drawn", "presented"] {
            assert!(posted[0][key].as_f64().is_some(), "{key}: {}", posted[0]);
        }
    }

    /// An answer applied after a frame started is not drawn by that frame: the drive takes the
    /// next frame as the drawing frame (`drawn_by`), so the trace stays in order and the sample
    /// spans a frame more.
    #[gpui::test]
    fn typing_answer_applied_after_a_frame_started_is_drawn_by_the_next(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 2, ..DriveSpec::default() };
        let Drove { result, .. } = drive_page(cx, PAGE, Answers::JustAfterTheFrameStarted, spec, false);
        assert_eq!(result.fail, None);
        assert_eq!(result.typing_trace.len(), 7, "{result:?}");
        for (k, t) in result.typing_trace.iter().enumerate() {
            assert!(t.batch_applied.is_some_and(|a| a <= t.drawn) && t.drawn < t.presented, "key {k}: {t:?}");
            assert_eq!(t.presented, result.type_ms[k], "key {k}: {t:?}");
        }
    }

    /// As the Electron probe does, the field is focused at least two frames before the first key.
    #[gpui::test]
    fn typing_focuses_the_field_two_frames_before_the_first_key(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 2, type_text: "va".into(), ..DriveSpec::default() };
        let Drove { result, heard, .. } = drive_page(cx, PAGE, Answers::BeforeTheFrame, spec, false);
        assert_eq!(result.fail, None);
        let at = |kind: &str| heard.iter().find(|(k, _)| k == kind).map(|(_, f)| *f);
        let (focus, key) = (at("focus").expect("the field was focused"), at("keydown").expect("a key was pressed"));
        assert!(key >= focus + 2, "focus at frame {focus}, first key at frame {key}: {heard:?}");
    }

    /// Trim 1 (Task 11): the page's answer to a key touches only the field, so its frame renders
    /// no cached piece and builds only what sits outside the list's items: the scroller, its
    /// content, the field and the list (4 of the page's 64 nodes).
    #[gpui::test]
    fn answer_batch_rebuilds_only_touched_pieces(cx: &mut TestAppContext) {
        let mut page = PAGE.trim_end().trim_end_matches(']').to_string();
        page += r#",["c",6,"ul",{}],["a",0,6]"#;
        for i in 0..30u64 {
            let (li, text) = (100 + 2 * i, 101 + 2 * i);
            page += &format!(r#",["c",{li},"li",{{"className":"box"}}],["t",{text},"row {i}"],["a",{li},{text}],["a",6,{li}]"#);
        }
        page.push(']');
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 2, ..DriveSpec::default() };
        let Drove { result, .. } = drive_page(cx, &page, Answers::BeforeTheFrame, spec, false);
        assert_eq!(result.fail, None);
        assert_eq!(result.typing_trace.len(), 7, "{result:?}");
        let typing: Vec<_> = result.profile.iter().filter(|p| p.phase == Some(karui_host::frame_profile::DrivePhase::Typing)).collect();
        assert!(typing.len() >= 7, "each key's answer frame was profiled: {typing:?}");
        for p in &typing {
            assert_eq!(p.pieces_rendered, 0, "no list item was rendered again: {typing:?}");
            assert!(p.nodes_built <= 4, "only the nodes outside the items were built: {typing:?}");
        }
    }

    /// The field's own echo of a keystroke is not the page drawing it: with no answer from the
    /// page, the keystroke times out instead of being timed.
    #[gpui::test]
    fn bench_drive_typing_waits_for_the_page_not_the_fields_echo(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 2, frame_timeout_ms: 500, ..DriveSpec::default() };
        let Drove { result, .. } = drive(cx, false, spec);
        assert_eq!(result.frame_ms.len(), 2);
        assert!(result.type_ms.is_empty(), "{result:?}");
        let fail = result.fail.expect("typing failed");
        assert!(fail.starts_with("typing: keystroke 0 ('v') not drawn"), "{fail}");
    }

    /// An inactive window is activated through GPUI's own activation (the platform reports it
    /// active, as a user's focus would) before the first step, and stays active.
    #[gpui::test]
    fn bench_drive_activates_an_inactive_window_first(cx: &mut TestAppContext) {
        let spec = DriveSpec { start_after_ms: 100, scroll_steps: 3, type_text: "v".into(), ..DriveSpec::default() };
        let Drove { result, .. } = drive_with(cx, true, spec, true);
        assert_eq!(result.fail, None);
        assert_eq!(result.window_active, Some(true), "{result:?}");
        assert_eq!((result.frame_ms.len(), result.type_ms.len()), (3, 1));
    }

    #[test]
    fn drive_spec_reads_the_bench_file_and_defaults_the_rest() {
        let spec: DriveSpec = serde_json::from_str(r#"{"scrollSteps":3,"typeText":"ab"}"#).unwrap();
        assert_eq!((spec.scroll_steps, spec.type_text.as_str()), (3, "ab"));
        assert_eq!((spec.scroll_px, spec.key_interval_ms), (120.0, 120));
        assert_eq!((spec.scroll_target.as_str(), spec.type_target.as_str()), ("grid-scroll", "game-search"));
    }
}
