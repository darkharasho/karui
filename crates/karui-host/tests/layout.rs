//! The layout store: what the view publishes after each frame, and the renderer's synchronous
//! read of it (`karuiLayout`), on GPUI's test platform.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
use karui_host::layout_store::{FRAME_WAIT, LayoutStore, NodeLayout};
use karui_host::view::WindowView;
use karui_renderer::RendererOutput;
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

mod places;

const READ: Duration = Duration::from_millis(100);

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"position":"absolute","left":{"px":10},"top":{"px":20},"width":{"px":100},"height":{"px":40}}},
            "scroller":{"variant":"base","order":2,"decl":{"width":{"px":100},"height":{"px":200},"overflowY":"scroll"}},
            "tall":{"variant":"base","order":3,"decl":{"height":{"px":1000}}},
            "row":{"variant":"base","order":4,"decl":{"height":{"px":100}}},
            "auto-y":{"variant":"base","order":5,"decl":{"width":{"px":100},"height":{"px":100},"overflowY":"auto"}},
            "auto-x":{"variant":"base","order":6,"decl":{"width":{"px":100},"height":{"px":100},"overflowX":"auto"}},
            "auto":{"variant":"base","order":7,"decl":{"width":{"px":100},"height":{"px":100},"overflowX":"auto","overflowY":"auto"}},
            "square":{"variant":"base","order":8,"decl":{"width":{"px":100},"height":{"px":100}}},
            "border-2":{"variant":"base","order":9,"decl":{"borderTopWidth":2,"borderRightWidth":3,"borderBottomWidth":4,"borderLeftWidth":5}},
            "clip-x":{"variant":"base","order":8,"decl":{"overflowX":"hidden"}},
            "wide":{"variant":"base","order":10,"decl":{"width":{"px":150},"height":{"px":20}}},
            "w-100.6%":{"variant":"base","order":11,"decl":{"width":{"pct":100.6},"height":{"px":20}}},
            "w-101%":{"variant":"base","order":12,"decl":{"width":{"pct":101},"height":{"px":20}}},
            "w-full":{"variant":"base","order":13,"decl":{"width":{"pct":100},"height":{"px":20}}},
            "none":{"variant":"base","order":14,"decl":{"display":"none"}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

#[derive(Default)]
struct Backend(Vec<NodeFocus>, Vec<u64>);

impl WindowBackend for Backend {
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: NodeFocus) {
        self.0.push(op);
    }
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, touched: &[u64], _: karui_tree::Cascade) {
        self.1.extend(touched);
    }
    fn quit(&mut self, _: i32) {}
}

struct Rig {
    core: Rc<RefCell<HostCore>>,
    view: gpui::Entity<WindowView>,
}

impl Rig {
    /// The page commits a batch; its node requests (focus, scroll) go to the view, as the real
    /// backend does. Returns the nodes it touched.
    fn batch(&self, cx: &mut VisualTestContext, json: &str) -> Vec<u64> {
        let mut backend = Backend::default();
        self.core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut backend);
        for op in backend.0 {
            cx.update(|window, app| self.view.update(app, |view, cx| view.node_focus(op, window, cx)));
        }
        backend.1
    }

    /// `batch`, and the frame that shows it: cached pieces hear what it touched.
    fn commit(&self, cx: &mut VisualTestContext, json: &str) {
        let touched = self.batch(cx, json);
        self.view.update(cx, |view, cx| view.batch_applied(&touched, Default::default(), cx));
        cx.run_until_parked();
    }

    fn store(&self) -> LayoutStore {
        self.core.borrow().layout_store(1).expect("the page has a layout store")
    }
}

fn redraw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> (&'a mut VisualTestContext, Rig) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let page = core.clone();
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1);
        view.attach(window, cx);
        view
    });
    redraw(cx);
    (cx, Rig { core: page, view })
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

#[gpui::test]
fn layout_reports_bounds_after_paint(cx: &mut TestAppContext) {
    let (_cx, rig) = open(cx, r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#);
    let l = rig.store().read(3, 0, READ).expect("node 3 published");
    assert!(near(l.x, 10.0) && near(l.y, 20.0) && near(l.w, 100.0) && near(l.h, 40.0), "{l:?}");
    assert!(l.visible);
    // A plain box: its scroll size is its own.
    assert!(near(l.scroll_top, 0.0) && near(l.client_height, 40.0) && near(l.scroll_height, 40.0), "{l:?}");
}

#[gpui::test]
fn layout_read_waits_for_pending_batch(cx: &mut TestAppContext) {
    let (cx, rig) = open(cx, r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#);
    // The page's first commit: generation 1. Nothing has drawn it yet.
    rig.batch(cx, r#"[["c",4,"div",{"className":"row"}],["a",0,4]]"#);
    assert_eq!(rig.core.borrow().layout_generation(1), Some(1));
    let store = rig.store();
    let reader = std::thread::spawn(move || store.read(4, 1, Duration::from_secs(5)));
    std::thread::sleep(Duration::from_millis(20));
    redraw(cx);
    let l = reader.join().unwrap().expect("node 4 once the frame ran");
    assert!(near(l.h, 100.0), "{l:?}");
}

#[test]
fn layout_read_times_out_at_100ms() {
    let store = LayoutStore::new();
    let start = Instant::now();
    assert_eq!(store.read(3, 1, READ), None);
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_millis(100) && elapsed < Duration::from_millis(150), "{elapsed:?}");
    // Once a frame with that generation is published, a read answers at once.
    store.publish(1, [(3, NodeLayout { w: 5.0, visible: true, ..NodeLayout::default() })].into_iter());
    let start = Instant::now();
    assert_eq!(store.read(3, 1, READ).map(|l| l.w), Some(5.0));
    assert!(start.elapsed() < Duration::from_millis(50));
}

#[gpui::test]
fn layout_read_of_removed_node_is_null(cx: &mut TestAppContext) {
    let (cx, rig) = open(cx, r#"[["c",4,"div",{"className":"row"}],["c",3,"div",{"className":"box"}],["a",3,4],["a",0,3]]"#);
    assert!(rig.store().read(4, 0, READ).is_some());
    rig.batch(cx, r#"[["r",0,3]]"#);
    // Forgotten as soon as the batch is applied, before any frame.
    assert_eq!(rig.store().read(3, 0, READ), None);
    assert_eq!(rig.store().read(4, 0, READ), None);
    redraw(cx);
    assert_eq!(rig.store().read(3, 1, READ), None);
}

/// A 200 px scroller (node 3) holding ten 100 px rows (nodes 10..=19).
const SCROLLER: &str = r#"[["c",3,"div",{"className":"scroller"}],
    ["c",10,"div",{"className":"row"}],["c",11,"div",{"className":"row"}],["c",12,"div",{"className":"row"}],
    ["c",13,"div",{"className":"row"}],["c",14,"div",{"className":"row"}],["c",15,"div",{"className":"row"}],
    ["c",16,"div",{"className":"row"}],["c",17,"div",{"className":"row"}],["c",18,"div",{"className":"row"}],
    ["c",19,"div",{"className":"row"}],
    ["a",3,10],["a",3,11],["a",3,12],["a",3,13],["a",3,14],["a",3,15],["a",3,16],["a",3,17],["a",3,18],["a",3,19],
    ["a",0,3]]"#;

#[gpui::test]
fn scroll_top_pseudo_prop_scrolls_container(cx: &mut TestAppContext) {
    let (cx, rig) = open(
        cx,
        r#"[["c",3,"div",{"className":"scroller"}],["c",4,"div",{"className":"tall"}],["a",3,4],["a",0,3]]"#,
    );
    let before = rig.store().read(3, 0, READ).unwrap();
    assert!(near(before.scroll_top, 0.0) && near(before.client_height, 200.0), "{before:?}");
    assert!(near(before.scroll_height, 1000.0), "{before:?}");
    rig.batch(cx, r#"[["p",3,{"__scrollTop":300},[]]]"#);
    redraw(cx);
    let after = rig.store().read(3, 1, READ).unwrap();
    assert!(near(after.scroll_top, 300.0), "{after:?}");
    // The content moved up with it, in window coordinates.
    let content = rig.store().read(4, 1, READ).unwrap();
    assert!(near(content.y, after.y - 300.0), "{content:?} in {after:?}");
}

#[gpui::test]
fn scroll_into_view_brings_child_into_viewport(cx: &mut TestAppContext) {
    let (cx, rig) = open(cx, SCROLLER);
    let row = rig.store().read(17, 0, READ).unwrap();
    let scroller = rig.store().read(3, 0, READ).unwrap();
    assert!(row.y >= scroller.y + scroller.client_height, "row 17 starts out of view: {row:?}");
    rig.batch(cx, r#"[["p",17,{"__scrollIntoView":true},[]]]"#);
    redraw(cx);
    let scroller = rig.store().read(3, 1, READ).unwrap();
    let row = rig.store().read(17, 1, READ).unwrap();
    assert!(scroller.scroll_top > 0.0, "{scroller:?}");
    assert!(
        row.y >= scroller.y - 0.5 && row.y + row.h <= scroller.y + scroller.client_height + 0.5,
        "row {row:?} not inside {scroller:?}"
    );
}

#[test]
fn consecutive_reads_without_frame_wait_once() {
    // A window that is not drawing (minimized, not shown yet, a prestarted page): the first read
    // waits out its 100 ms, later reads for the same generation answer at once.
    let store = LayoutStore::new();
    let start = Instant::now();
    for id in 0..5 {
        assert_eq!(store.read(id, 1, READ), None);
    }
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(150), "{elapsed:?}");
    // A newer commit waits again (once).
    let start = Instant::now();
    assert_eq!(store.read(3, 2, READ), None);
    assert_eq!(store.read(4, 2, READ), None);
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_millis(100) && elapsed < Duration::from_millis(150), "{elapsed:?}");
    // Once drawn, a read answers with the frame's layout.
    store.publish(2, [(3, NodeLayout { w: 7.0, visible: true, ..NodeLayout::default() })].into_iter());
    assert_eq!(store.read(3, 2, READ).map(|l| l.w), Some(7.0));
}

/// A layout 7 px (the old frame) or 9 px (the new one) wide.
fn wide(w: f32) -> impl Iterator<Item = (u64, NodeLayout)> {
    [(3, NodeLayout { w, visible: true, ..NodeLayout::default() })].into_iter()
}

#[test]
fn read_waits_out_a_slow_frame() {
    // The window is drawing the page's commit, but the frame takes longer than the read's timeout
    // (a long list on a busy machine). Answering with the old layout made `el.scrollTop =
    // el.scrollHeight` stop short of the end.
    let store = LayoutStore::new();
    store.publish(1, wide(7.0));
    store.begin_frame();
    let reader = std::thread::spawn({
        let store = store.clone();
        move || store.read(3, 2, READ)
    });
    std::thread::sleep(READ * 3);
    store.publish(2, wide(9.0));
    assert_eq!(reader.join().unwrap().map(|l| l.w), Some(9.0));
}

#[test]
fn read_waits_for_the_frame_after_a_slow_older_one() {
    // The commit came while the frame before it was still being drawn: its own frame is next.
    let store = LayoutStore::new();
    store.begin_frame();
    let reader = std::thread::spawn({
        let store = store.clone();
        move || store.read(3, 2, READ)
    });
    std::thread::sleep(READ * 2);
    store.publish(1, wide(7.0));
    store.begin_frame();
    std::thread::sleep(READ * 2);
    store.publish(2, wide(9.0));
    assert_eq!(reader.join().unwrap().map(|l| l.w), Some(9.0));
}

#[test]
fn frame_that_never_finishes_costs_one_capped_wait() {
    let store = LayoutStore::new();
    store.publish(1, wide(7.0));
    store.begin_frame();
    let start = Instant::now();
    assert_eq!(store.read(3, 2, READ).map(|l| l.w), Some(7.0));
    assert!(start.elapsed() >= FRAME_WAIT, "{:?}", start.elapsed());
    // The frame is given up on: this commit is not waited for again, and the next one only for
    // the plain timeout.
    let start = Instant::now();
    assert_eq!(store.read(3, 2, READ).map(|l| l.w), Some(7.0));
    assert_eq!(store.read(3, 3, READ).map(|l| l.w), Some(7.0));
    assert!(start.elapsed() < FRAME_WAIT, "{:?}", start.elapsed());
}

fn at_x(x: f32) -> NodeLayout {
    NodeLayout { x, w: 10.0, visible: true, ..NodeLayout::default() }
}

#[test]
fn publish_delta_keeps_unchanged_nodes_readable() {
    let store = LayoutStore::new();
    store.publish(1, [(3, at_x(1.0)), (4, at_x(2.0))].into_iter());
    // The next frame moved node 4 only: node 3 is still there, at its old place.
    store.begin_frame();
    store.publish_delta(2, [(4, at_x(5.0))].into_iter(), std::iter::empty());
    let start = Instant::now();
    assert_eq!(store.read(3, 2, READ), Some(at_x(1.0)));
    assert_eq!(store.read(4, 2, READ), Some(at_x(5.0)));
    assert!(start.elapsed() < Duration::from_millis(50), "the delta published generation 2");
    // An empty delta still publishes its generation (a frame where nothing moved).
    store.begin_frame();
    store.publish_delta(3, std::iter::empty(), std::iter::empty());
    let start = Instant::now();
    assert_eq!(store.read(3, 3, READ), Some(at_x(1.0)));
    assert!(start.elapsed() < Duration::from_millis(50));
}

#[test]
fn publish_delta_forgets_gone_nodes() {
    let store = LayoutStore::new();
    store.publish(1, [(3, at_x(1.0)), (4, at_x(2.0))].into_iter());
    store.publish_delta(2, [(5, at_x(3.0))].into_iter(), [4].into_iter());
    assert_eq!(store.read(4, 2, READ), None);
    assert_eq!(store.read(3, 2, READ), Some(at_x(1.0)));
    assert_eq!(store.read(5, 2, READ), Some(at_x(3.0)));
}

/// Scroll-only frames publish deltas; the store must hold what a full publish would.
#[gpui::test]
fn scrolled_frames_publish_current_layout(cx: &mut TestAppContext) {
    let (cx, rig) = open(cx, SCROLLER);
    let row = rig.store().read(12, 0, READ).unwrap();
    let off = rig.store().read(19, 0, READ).unwrap();
    rig.batch(cx, r#"[["p",3,{"__scrollTop":150},[]]]"#);
    redraw(cx);
    let moved = rig.store().read(12, 1, READ).unwrap();
    assert!(near(moved.y, row.y - 150.0), "{moved:?} was {row:?}");
    assert!(near(rig.store().read(3, 1, READ).unwrap().scroll_top, 150.0));
    // A scroll with no batch: the view scrolls the container itself.
    cx.update(|window, app| rig.view.update(app, |v, cx| v.node_focus(NodeFocus::ScrollTop(3, 400.0), window, cx)));
    redraw(cx);
    let moved = rig.store().read(19, 1, READ).unwrap();
    assert!(near(moved.y, off.y - 400.0), "{moved:?} was {off:?}");
    assert!(near(rig.store().read(3, 1, READ).unwrap().scroll_top, 400.0));
    // Removing a node and adding one: the store follows.
    rig.batch(cx, r#"[["r",3,19],["c",20,"div",{"className":"row"}],["a",3,20]]"#);
    redraw(cx);
    assert_eq!(rig.store().read(19, 2, READ), None);
    assert!(rig.store().read(20, 2, READ).is_some_and(|l| near(l.h, 100.0)));
    assert!(rig.store().read(10, 2, READ).is_some());
}

/// The size left for the content of a box of class `outer` that holds a box of each of `inner`.
fn client(cx: &mut TestAppContext, outer: &str, inner: &[&str]) -> (f32, f32) {
    let mut batch = format!(r#"[["c",3,"div",{{"className":"{outer}"}}]"#);
    for (i, class) in inner.iter().enumerate() {
        let id = 10 + i;
        batch.push_str(&format!(r#",["c",{id},"div",{{"className":"{class}"}}],["a",3,{id}]"#));
    }
    batch.push_str(r#",["a",0,3]]"#);
    let (_cx, rig) = open(cx, &batch);
    let l = rig.store().read(3, 0, READ).unwrap();
    assert!(near(l.w, 100.0) && near(l.h, 100.0), "{l:?}");
    (l.client_width, l.client_height)
}

#[gpui::test]
fn an_overflowing_box_gives_its_scrollbars_their_space(cx: &mut TestAppContext) {
    assert_eq!(client(cx, "auto", &["row"]), (100.0, 100.0));
    assert_eq!(client(cx, "auto", &["row", "w-full"]), (90.0, 100.0));
    assert_eq!(client(cx, "auto", &["wide"]), (100.0, 90.0));
    assert_eq!(client(cx, "auto", &["wide", "tall"]), (90.0, 90.0));
    // The box still scrolls to the end of what it holds.
    let (cx, rig) = open(cx, r#"[["c",3,"div",{"className":"auto"}],["c",4,"div",{"className":"wide"}],["c",5,"div",{"className":"tall"}],["a",3,4],["a",3,5],["a",0,3]]"#);
    rig.batch(cx, r#"[["p",3,{"__scrollTop":5000},[]]]"#);
    redraw(cx);
    let l = rig.store().read(3, 1, READ).unwrap();
    assert_eq!((l.scroll_top, l.scroll_height, l.client_height), (930.0, 1020.0, 90.0));
}

/// `clientWidth` and `clientHeight` are the box inside its borders and scrollbars, and a box
/// scrolls until the end of its content is in there.
#[gpui::test]
fn the_client_size_leaves_out_the_borders(cx: &mut TestAppContext) {
    assert_eq!(client(cx, "square border-2", &[]), (92.0, 94.0));
    assert_eq!(client(cx, "auto border-2", &[]), (92.0, 94.0));
    assert_eq!(client(cx, "auto border-2", &["w-full"]), (92.0, 94.0));
    assert_eq!(client(cx, "auto border-2", &["row"]), (82.0, 94.0));
    let (cx, rig) = open(cx, r#"[["c",3,"div",{"className":"auto border-2"}],["c",4,"div",{"className":"wide"}],["c",5,"div",{"className":"tall"}],["a",3,4],["a",3,5],["a",0,3]]"#);
    rig.batch(cx, r#"[["p",3,{"__scrollTop":5000},[]]]"#);
    redraw(cx);
    let l = rig.store().read(3, 1, READ).unwrap();
    assert_eq!((l.client_width, l.client_height), (82.0, 84.0));
    assert_eq!((l.scroll_top, l.scroll_height), (936.0, 1020.0));
    let last = rig.store().read(5, 1, READ).unwrap();
    assert_eq!(last.y + last.h, l.y + 2.0 + l.client_height, "the end of the content is at the end of the port");
}

/// `overflow: auto` on one axis makes a `visible` other one `auto` too, as in CSS.
#[gpui::test]
fn overflow_auto_on_one_axis_is_auto_on_both(cx: &mut TestAppContext) {
    assert_eq!(client(cx, "auto-y", &["wide"]), (100.0, 90.0));
    assert_eq!(client(cx, "auto-x", &["tall"]), (90.0, 100.0));
    // `scroll` is always there; the other axis is `auto`.
    let (_cx, rig) = open(cx, r#"[["c",3,"div",{"className":"scroller"}],["c",4,"div",{"className":"wide"}],["a",3,4],["a",0,3]]"#);
    let l = rig.store().read(3, 0, READ).unwrap();
    assert_eq!((l.client_width, l.client_height), (90.0, 190.0));
}

#[gpui::test]
fn less_than_a_pixel_of_overflow_makes_no_gutter(cx: &mut TestAppContext) {
    assert_eq!(client(cx, "auto-y", &["w-100.6%"]), (100.0, 100.0));
    assert_eq!(client(cx, "auto-y", &["w-101%"]), (100.0, 90.0));
}

#[gpui::test]
fn an_axis_that_hides_its_overflow_has_no_gutter(cx: &mut TestAppContext) {
    assert_eq!(client(cx, "auto-y clip-x", &["wide"]), (100.0, 100.0));
    assert_eq!(client(cx, "auto-y clip-x", &["wide", "tall"]), (90.0, 100.0));
}

/// A node that stops being drawn with no tree change (a summary click closes its details) must
/// read back not visible: the delta publish re-measures what was visible last frame.
#[gpui::test]
fn node_hidden_by_summary_click_reads_not_visible(cx: &mut TestAppContext) {
    let (cx, rig) = open(
        cx,
        r#"[["c",3,"details",{"open":true}],["c",4,"summary",{"className":"row"}],["c",5,"div",{"className":"row"}],["a",3,4],["a",3,5],["a",0,3]]"#,
    );
    assert!(rig.store().read(5, 0, READ).is_some_and(|l| l.visible), "the open details' body is drawn");
    let at = rig.view.read_with(cx, |v, _| v.bounds_of(4)).expect("summary laid out").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    redraw(cx);
    assert_eq!(rig.view.read_with(cx, |v, _| v.disclosure_open(3)), Some(false), "the click closed it");
    let body = rig.store().read(5, 0, READ).expect("still an element of the page");
    assert!(!body.visible, "{body:?}");
    assert!(rig.store().read(4, 0, READ).is_some_and(|l| l.visible));
}

/// Scroll box 3 with borders holds a box, a tall one with a button in it (8), and scroll box 6.
const CONTENT: &str = r#"["c",3,"div",{"className":"auto border-2"}],["c",4,"div",{"className":"wide border-2"}],["c",5,"div",{"className":"tall"}],
    ["c",6,"div",{"className":"scroller"}],["c",7,"div",{"className":"tall"}],["c",8,"button",{}],["t",9,"Save"],["a",8,9],
    ["a",6,7],["a",5,8],["a",3,4],["a",3,5],["a",3,6]"#;

/// One frame, as a notify draws it: what can be reused is.
fn frame(cx: &mut VisualTestContext, rig: &Rig) {
    rig.view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// What the page reads of `ids`, from where node 3 is.
fn read(rig: &Rig, ids: impl IntoIterator<Item = u64>) -> Vec<(u64, NodeLayout)> {
    let generation = rig.core.borrow().layout_generation(1).unwrap();
    let store = rig.store();
    let at = store.read(3, generation, READ).expect("node 3 published");
    ids.into_iter()
        .map(|id| {
            let l = store.read(id, generation, READ).expect("published");
            (id, NodeLayout { x: l.x - at.x, y: l.y - at.y, ..l })
        })
        .collect()
}

#[gpui::test]
fn a_raised_box_reads_as_the_page_does(cx: &mut TestAppContext) {
    let mut in_page = None;
    for (place, put) in places::places(3) {
        let (cx, rig) = open(cx, &format!("[{CONTENT},{put}]"));
        let first = read(&rig, 3..=8);
        assert!(first.iter().all(|(_, l)| l.visible && l.w > 0.0 && l.client_width > 0.0), "{place}: {first:?}");
        rig.commit(cx, r#"[["p",3,{"__scrollTop":60},[]],["p",6,{"__scrollTop":5000},[]],["p",4,{"className":"row"},[]]]"#);
        let changed = read(&rig, 3..=8);
        assert_eq!((changed[0].1.scroll_top, changed[3].1.scroll_top), (60.0, 800.0), "{place}");
        for _ in 0..4 {
            frame(cx, &rig);
        }
        let settled = read(&rig, 3..=8);
        assert_eq!(changed, settled, "{place}: nothing comes a frame late");
        let seen = (first, settled);
        assert_eq!(&seen, in_page.get_or_insert_with(|| seen.clone()), "{place}");
    }
}

/// Where a box and what is in it are is right in the frame that moves it, for cached pieces too.
#[gpui::test]
fn a_moved_raised_box_reads_where_it_is_now(cx: &mut TestAppContext) {
    for (place, put) in places::places(3).filter(|(place, _)| place.contains("fixed")) {
        let (cx, rig) = open(cx, &format!("[{CONTENT},{put}]"));
        for _ in 0..4 {
            frame(cx, &rig);
        }
        let before = [3, 4, 8].map(|id| rig.store().read(id, 0, READ).unwrap());
        rig.commit(cx, &format!(r#"[["p",{},{{"style":{{"position":"fixed","top":90,"left":130,"width":400,"height":400}}}},[]]]"#, places::OUTER));
        let moved = [3, 4, 8].map(|id| rig.store().read(id, 1, READ).unwrap());
        assert_eq!(moved, before.map(|l| NodeLayout { x: l.x + 100.0, y: l.y + 50.0, ..l }), "{place}");
    }
}

#[gpui::test]
fn a_hidden_or_removed_raised_box_leaves_no_layout(cx: &mut TestAppContext) {
    for (place, put) in places::places(3).skip(1) {
        let (cx, rig) = open(cx, &format!("[{CONTENT},{put}]"));
        let outer = places::OUTER;
        let shown = read(&rig, 3..=8);
        rig.commit(cx, &format!(r#"[["p",{outer},{{"className":"none"}},[]]]"#));
        for id in 3..=8 {
            assert_eq!(rig.store().read(id, 1, READ), Some(NodeLayout::default()), "{place}: {id}");
        }
        rig.commit(cx, &format!(r#"[["p",{outer},{{}},["className"]]]"#));
        frame(cx, &rig);
        assert_eq!(read(&rig, 3..=8), shown, "{place}");
        rig.commit(cx, &format!(r#"[["r",0,{outer}]]"#));
        for id in 3..=8 {
            assert_eq!(rig.store().read(id, 3, READ), None, "{place}: {id}");
        }
    }
}
