//! The per-frame profile (`frame_profile`): what each frame of the view cost, on GPUI's test
//! platform (no GPU).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use karui_host::commands::HostCore;
use karui_host::frame_profile::FrameProfile;
use karui_host::view::WindowView;
use karui_tree::{StyleTable, Tree, decode_batch};
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "scroller":{"variant":"base","order":1,"decl":{"width":{"px":200},"height":{"px":200},"overflowY":"scroll"}},
            "box":{"variant":"base","order":2,"decl":{"width":{"px":160},"height":{"px":100}}},
            "divide-y":{"variant":"base","order":3,"decl":{"divideY":1}},
            "fixed":{"variant":"base","order":4,"decl":{"position":"fixed"}},
            "group":{"variant":"base","order":5,"decl":{},"group":true},
            "peer":{"variant":"base","order":6,"decl":{},"peer":true},
            "small":{"variant":"base","order":7,"decl":{"display":"block","width":{"px":10},"height":{"px":10}}},
            "group-focus-within:wide":{"variant":"group-focus-within","order":20,"decl":{"width":{"px":50}}},
            "peer-checked:wide":{"variant":"peer-checked","order":21,"decl":{"width":{"px":50}}},
            "[&[open]]:wide":{"variant":"open","order":22,"decl":{"width":{"px":50}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

/// 50 elements: a scroller (node 2) holding 49 boxes 100 px tall (nodes 3..=51).
fn batch() -> String {
    let mut ops = vec![r#"["c",2,"main",{"className":"scroller"}]"#.to_string()];
    for id in 3..=51 {
        ops.push(format!(r#"["c",{id},"div",{{"className":"box"}}],["a",2,{id}]"#));
    }
    ops.push(r#"["a",0,2]"#.to_string());
    format!("[{}]", ops.join(","))
}

fn core_with(styles: StyleTable, batch: &str) -> Rc<RefCell<HostCore>> {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles);
    Rc::new(RefCell::new(core))
}

fn open(cx: &mut TestAppContext) -> (Entity<WindowView>, &mut VisualTestContext) {
    open_batch(cx, &batch())
}

fn open_batch<'a>(cx: &'a mut TestAppContext, batch: &str) -> (Entity<WindowView>, &'a mut VisualTestContext) {
    let core = core_with(styles(), batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn profile_counts_elements_and_nodes_built(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let p = view.read_with(cx, |v, _| v.last_frame_profile()).expect("the first frame was profiled");
    assert_eq!(p.elements, 50, "{p:?}");
    assert!(p.nodes_built >= 50, "{p:?}");
    // This page has no text (built, never styled), so the two counts are the same.
    assert_eq!(p.styles_computed, p.nodes_built, "{p:?}");
}

#[gpui::test]
fn each_element_styles_once_per_frame(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert_eq!(profiles[0].elements, 50, "{profiles:?}");
    assert_eq!(profiles[0].styles_computed, 50, "{profiles:?}");
    // The memo is per frame: the next one styles everything again.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let p = view.read_with(cx, |v, _| v.last_frame_profile()).unwrap();
    assert_eq!(p.styles_computed, 50, "{p:?}");
}

/// Elements are styled once and text nodes never, so `styles_computed` is `nodes_built` less the
/// text nodes. A fixed element is met in the flow and built in the overlay: still one style.
#[gpui::test]
fn styles_computed_counts_built_elements_not_text(cx: &mut TestAppContext) {
    let batch = r#"[["c",2,"div",{}],["c",3,"span",{}],["t",4,"a"],["a",3,4],["a",2,3],["t",5,"b"],["a",2,5],
        ["c",6,"div",{"className":"fixed"}],["t",7,"c"],["a",6,7],["a",2,6],["a",0,2]]"#;
    let (view, cx) = open_batch(cx, batch);
    let p = view.read_with(cx, |v, _| v.last_frame_profile()).unwrap();
    assert_eq!((p.nodes_built, p.styles_computed), (6, 3), "{p:?}");
}

#[gpui::test]
fn divide_y_parent_resolved_once(cx: &mut TestAppContext) {
    let mut ops = vec![r#"["c",2,"ul",{"className":"divide-y"}]"#.to_string()];
    for id in 3..=22 {
        ops.push(format!(r#"["c",{id},"li",{{}}],["a",2,{id}]"#));
    }
    ops.push(r#"["a",0,2]"#.to_string());
    let (view, cx) = open_batch(cx, &format!("[{}]", ops.join(",")));
    let p = view.read_with(cx, |v, _| v.last_frame_profile()).unwrap();
    // The rows are empty, so a row's height is its top border: every row but the first has one.
    let heights: Vec<f32> = view.read_with(cx, |v, _| {
        (3..=22).map(|id| f32::from(v.bounds_of(id).expect("laid out").size.height)).collect()
    });
    let mut want = [1.0; 20];
    want[0] = 0.0;
    assert_eq!(heights, want);
    assert_eq!(p.styles_computed, 21, "{p:?}");
    assert_eq!(p.divider_parent_lookups, 1, "{p:?}");
}

fn durations(p: &FrameProfile) -> [f64; 6] {
    [p.walk, p.style, p.build, p.layout, p.paint, p.present]
}

#[gpui::test]
fn profile_durations_are_finite_and_non_negative(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    // A second frame attaches GPUI's numbers to the first.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty());
    for p in &profiles {
        assert!(durations(p).iter().all(|d| d.is_finite() && *d >= 0.0), "{p:?}");
    }
    // The frames' own work took some time.
    assert!(profiles.iter().any(|p| p.walk + p.style + p.build > 0.0), "{profiles:?}");
    assert!(profiles.iter().any(|p| p.layout + p.paint > 0.0), "{profiles:?}");
}

#[gpui::test]
fn idle_window_adds_no_profiles(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    // Drop the frames that drew the page.
    view.update(cx, |v, _| v.take_frame_profiles());
    for _ in 0..10 {
        cx.run_until_parked();
    }
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(profiles.is_empty(), "{profiles:?}");
}

fn wheel(view: &Entity<WindowView>, cx: &mut VisualTestContext, id: u64, dy: f32) {
    let at = view.read_with(cx, |v, _| v.bounds_of(id)).expect("laid out").center();
    cx.update(|window, app| {
        let event = gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: Default::default(),
        };
        window.dispatch_event(gpui::PlatformInput::Scroll(event), app);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn scroll_frame_makes_no_whole_tree_pass(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    // A wheel first, so the frames after it start from the same input state.
    wheel(&view, cx, 2, -10.);
    view.update(cx, |v, _| v.take_frame_profiles());
    wheel(&view, cx, 2, -110.);
    let top = view.read_with(cx, |v, _| v.bench_scroll_metrics(2)).map(|(top, _)| top);
    assert_eq!(top, Some(120.0), "the wheel scrolled the grid");
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty(), "the scroll drew a frame");
    assert!(profiles.iter().all(|p| p.whole_tree_passes == 0), "{profiles:?}");
    // The frame still knows the page: the element count comes from the reused list.
    assert!(profiles.iter().all(|p| p.elements == 50), "{profiles:?}");
    // The boxes moved with the scroll (the frame was really drawn, from the reused data).
    let y = view.read_with(cx, |v, _| f32::from(v.bounds_of(3).unwrap().top()));
    let scroller = view.read_with(cx, |v, _| f32::from(v.bounds_of(2).unwrap().top()));
    assert_eq!(y, scroller - 120.0);
}

/// A view on `batch` with a page that commits more batches, its window active (focus works).
struct Rig<'a> {
    view: Entity<WindowView>,
    cx: &'a mut VisualTestContext,
    core: Rc<RefCell<HostCore>>,
}

struct NoWindows;

impl karui_host::commands::WindowBackend for NoWindows {
    fn node_focus(&mut self, _: u32, _: karui_host::commands::NodeFocus) {}
    fn create(&mut self, _: u32, _: u32, _: &serde_json::Value) {}
    fn op(&mut self, _: u32, _: karui_electron::WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
}

impl Rig<'_> {
    fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> Rig<'a> {
        let core = core_with(styles(), batch);
        let page = core.clone();
        let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        Rig { view, cx, core: page }
    }

    /// One frame (and whatever it asks for).
    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    /// Delivers the platform's next frame (tests have no frame loop): runs what the view asked
    /// for with `on_next_frame`.
    fn next_frame(&mut self) -> usize {
        let ran = self.cx.update(|window, app| window.simulate_next_frame(app));
        self.cx.run_until_parked();
        ran
    }

    fn width(&mut self, id: u64) -> f32 {
        let b = self.view.read_with(self.cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} not laid out"));
        f32::from(b.size.width)
    }

    fn passes(&mut self) -> Vec<u32> {
        self.view.update(self.cx, |v, _| v.take_frame_profiles()).iter().map(|p| p.whole_tree_passes).collect()
    }

    fn focus(&mut self, op: karui_host::commands::NodeFocus) {
        let view = self.view.clone();
        self.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        self.cx.run_until_parked();
    }

    fn click(&mut self, id: u64) {
        let at = self.view.read_with(self.cx, |v, _| v.bounds_of(id)).expect("laid out").center();
        self.cx.simulate_click(at, gpui::Modifiers::none());
        self.cx.run_until_parked();
    }
}

#[gpui::test]
fn focus_change_recomputes_node_states(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"group"}],["c",4,"button",{"className":"small"}],["c",5,"div",{"className":"small group-focus-within:wide"}],
        ["a",3,4],["a",3,5],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    assert_eq!(rig.width(5), 10.0);
    rig.passes();
    rig.focus(karui_host::commands::NodeFocus::Focus(4));
    rig.frame();
    assert_eq!(rig.width(5), 50.0, "focus moved into the group, with no tree change");
    assert!(rig.passes().iter().any(|&n| n > 0), "the focus change recomputed the node states");
    // Nothing changed since: the frame reuses the states, and the style still applies.
    rig.frame();
    assert_eq!(rig.passes(), [0]);
    assert_eq!(rig.width(5), 50.0);
    rig.focus(karui_host::commands::NodeFocus::Blur(4));
    rig.frame();
    assert_eq!(rig.width(5), 10.0, "focus left the group");
}

#[gpui::test]
fn checkbox_click_restyles_its_peer_without_a_tree_change(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"checkbox","className":"peer"}],["c",4,"div",{"className":"small peer-checked:wide"}],["a",0,3],["a",0,4]]"#;
    let mut rig = Rig::open(cx, batch);
    rig.frame();
    assert_eq!(rig.width(4), 10.0);
    // The page never answers (a static page): only the shown state changes.
    rig.click(3);
    assert_eq!(rig.width(4), 50.0, "the click checked the peer");
    rig.click(3);
    assert_eq!(rig.width(4), 10.0, "and unchecked it");
}

#[gpui::test]
fn summary_click_restyles_its_details_without_a_tree_change(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"details",{"className":"small [&[open]]:wide"}],["c",4,"summary",{"className":"small"}],["a",3,4],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    rig.frame();
    assert_eq!(rig.width(3), 10.0);
    rig.click(4);
    assert_eq!(rig.width(3), 50.0, "the click opened the details");
    rig.click(4);
    assert_eq!(rig.width(3), 10.0, "and closed it");
}

/// A control's shown state follows its new prop before the frame's node states are worked out
/// (`Controls::sync_props`), so the peer restyles in that frame, not a later one. (A control in a
/// cached piece syncs only when the piece renders, after the root render's check that asks for
/// another frame.)
#[gpui::test]
fn checked_prop_change_restyles_its_peer_without_waiting(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"checkbox","className":"peer"}],["c",4,"div",{"className":"small peer-checked:wide"}],["a",0,3],["a",0,4]]"#;
    let mut rig = Rig::open(cx, batch);
    rig.frame();
    assert_eq!(rig.width(4), 10.0);
    rig.core
        .borrow_mut()
        .on_renderer_output(karui_host::commands::PageKey::static_page(1), karui_renderer::RendererOutput::Batch(r#"[["p",3,{"checked":true},[]]]"#.into()), &mut NoWindows);
    rig.frame();
    assert_eq!(rig.width(4), 50.0, "in the frame that drew the batch");
    assert_eq!(rig.next_frame(), 0, "with no frame after it");
    assert_eq!(rig.width(4), 50.0);
}
