//! The per-frame profile (`frame_profile`): what each frame of the view cost, on GPUI's test
//! platform (no GPU).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, MouseButton, Modifiers, TestAppContext, VisualTestContext, point, px};
use karui_host::commands::HostCore;
use karui_host::frame_profile::FrameProfile;
use karui_host::view::{EventSink, WindowView};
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
            "[&[open]]:wide":{"variant":"open","order":22,"decl":{"width":{"px":50}}},
            "animate-pulse":{"variant":"base","order":30,"decl":{"animation":{"name":"pulse","ms":2000,"iterations":"infinite","ease":"linear"}}},
            "transition-colors":{"variant":"base","order":31,"decl":{"transition":{"props":["color","backgroundColor","borderColor"],"ms":150,"ease":"linear"}}},
            "bg-line":{"variant":"base","order":32,"decl":{"background":{"color":[0,0,0,1]}}},
            "hover:bg-raised":{"variant":"hover","order":33,"decl":{"background":{"color":[1,1,1,1]}}},
            "group-hover:bg-on":{"variant":"group-hover","order":34,"decl":{"background":{"color":[0,1,0,1]}}}
        },"root":{"fontSize":14},
        "keyframes":{"pulse":[{"at":0.5,"opacity":0.5}]}}"#,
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
    fn node_focus(&mut self, _: karui_host::commands::PageKey, _: karui_host::commands::NodeFocus) {}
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
/// (`Controls::sync_props`), so the peer restyles in the frame that draws the batch.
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
}

/// 300 elements with no long list (so no piece but the animated node): a wrapper (node 2) holding
/// 15 sections of 19 children, the first 18 (sections 3..=17, children from 100 on), one of which, `special`
/// (node 500, in the second section, so in view), has the `special` classes.
fn busy_page(special: &str, tag: &str) -> String {
    let mut ops = vec![r#"["c",2,"div",{}]"#.to_string()];
    let mut child = 100;
    for section in 3..=17u64 {
        ops.push(format!(r#"["c",{section},"div",{{}}],["a",2,{section}]"#));
        for i in 0..(if section == 3 { 18 } else { 19 }) {
            if section == 4 && i == 7 {
                ops.push(format!(r#"["c",500,"{tag}",{{"className":"{special}"}}],["a",{section},500]"#));
                continue;
            }
            ops.push(format!(r#"["c",{child},"div",{{"className":"small"}}],["a",{section},{child}]"#));
            child += 1;
        }
    }
    ops.push(r#"["a",0,2]"#.to_string());
    format!("[{}]", ops.join(","))
}

fn tick(cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(std::time::Duration::from_millis(16));
    let n = cx.update(|window, app| window.simulate_next_frame(app));
    cx.run_until_parked();
    n
}

#[gpui::test]
fn pulse_frame_rebuilds_only_the_animated_node(cx: &mut TestAppContext) {
    let (view, cx) = open_batch(cx, &busy_page("small animate-pulse", "div"));
    let first = view.read_with(cx, |v, _| v.last_frame_profile()).expect("the first frame was profiled");
    assert_eq!(first.elements, 300, "{first:?}");
    // The first frame measures the dot's piece; the next places it cached at that size.
    assert!(tick(cx) >= 1, "the pulse asked for a frame");
    view.update(cx, |v, _| v.take_frame_profiles());
    let opacity = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.opacity_of(500)).expect("the dot has an opacity");
    let (_, splices_before) = cx.update(|window, _| window.karui_draws());
    let before = opacity(cx);
    for _ in 0..30 {
        assert!(tick(cx) >= 1, "an infinite pulse keeps asking for frames");
    }
    let after = opacity(cx);
    assert!((before - after).abs() > 0.05, "the dot pulsed: {before} then {after}");
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty(), "the animation frames were profiled");
    assert_eq!(profiles.len(), 30, "one profile per frame: {profiles:?}");
    for p in &profiles {
        assert!(p.nodes_built <= 2 && p.whole_tree_passes == 0, "{p:?}");
    }
    let (_, splices) = cx.update(|window, _| window.karui_draws());
    assert_eq!(splices - splices_before, 30, "every frame drew only the dot's piece");
}

#[gpui::test]
fn transition_on_hover_repaints_only_the_hovered_node(cx: &mut TestAppContext) {
    let (view, cx) = open_batch(cx, &busy_page("small bg-line hover:bg-raised transition-colors", "button"));
    assert_eq!(tick(cx), 0, "nothing runs before the hover");
    view.update(cx, |v, _| v.take_frame_profiles());
    let at = view.read_with(cx, |v, _| v.bounds_of(500)).expect("laid out").center();
    cx.simulate_mouse_move(at, None, gpui::Modifiers::default());
    cx.run_until_parked();
    let mut frames = 0;
    while tick(cx) > 0 {
        frames += 1;
        assert!(frames < 30, "the 150 ms transition never ended");
    }
    let background = view.read_with(cx, |v, _| v.background_of(500));
    let Some(gpui::Fill::Color(b)) = background else { panic!("no background: {background:?}") };
    assert!(b.as_solid().unwrap().to_rgb().r > 0.99, "the hovered colour was reached: {b:?} after {frames} frames, hovered {}", view.read_with(cx, |v, _| v.is_hovered(500)));
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty(), "the transition's frames were profiled");
    // The hover's frame starts the transition (the page builds the button), the next makes the
    // button a piece and measures it, the third places it cached; every frame after builds the
    // button alone.
    let whole = profiles.iter().filter(|p| p.nodes_built > 2).count();
    let own = profiles.iter().filter(|p| p.nodes_built <= 2 && p.whole_tree_passes == 0).count();
    assert!(whole <= 3, "{profiles:?}");
    assert!(own >= 4, "{profiles:?}");
}

/// `busy_page` with node 500 a `group` holding a transitioning button (501, white on hover) that
/// holds a span (502) green on `group-hover:`.
fn group_page() -> String {
    busy_page("group", "div").replace(
        r#"["a",4,500]"#,
        r#"["a",4,500],["c",501,"button",{"className":"small bg-line hover:bg-raised transition-colors","onClick":true}],["a",500,501],["c",502,"span",{"className":"small group-hover:bg-on"}],["a",501,502]"#,
    )
}

/// Whether the frame painted node `id` green (`bg-on`).
fn painted_green(view: &Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> bool {
    let b = view.read_with(cx, |v, _| v.bounds_of(id)).expect("laid out");
    cx.update(|window, _| {
        let s = window.scale_factor();
        window.painted_quads().iter().any(|q| {
            let same = |a: gpui::ScaledPixels, b: gpui::Pixels| (a.0 - f32::from(b) * s).abs() < 0.01;
            same(q.bounds.origin.x, b.origin.x)
                && same(q.bounds.origin.y, b.origin.y)
                && q.background.as_solid().is_some_and(|c| {
                    let c = c.to_rgb();
                    c.g > 0.99 && c.r < 0.01
                })
        })
    })
}

#[gpui::test]
fn group_hover_shows_in_spliced_frames(cx: &mut TestAppContext) {
    // The pointer over the span: the group (outside the button's piece) is hovered, and the
    // button's hover starts its colour transition, whose frames draw the button's piece alone.
    let (view, cx) = open_batch(cx, &group_page());
    let at = view.read_with(cx, |v, _| v.bounds_of(502)).expect("laid out").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    let (_, splices_before) = cx.update(|window, _| window.karui_draws());
    let mut frames = 0;
    while tick(cx) > 0 {
        frames += 1;
        assert!(frames < 30, "the 150 ms transition never ended");
        assert!(painted_green(&view, cx, 502), "frame {frames} drew the span without its group-hover style");
    }
    let (_, splices) = cx.update(|window, _| window.karui_draws());
    assert!(splices - splices_before >= 4, "the transition's frames were spliced: {}", splices - splices_before);
    assert!(painted_green(&view, cx, 502), "the last frame keeps the group-hover style");
}

#[gpui::test]
fn click_pressed_while_a_transition_starts_is_delivered(cx: &mut TestAppContext) {
    // The press lands as the hover starts the button's transition; the transition's frames run
    // before the release (they would make the button a piece, changing its GPUI ids).
    let (view, cx, sent) = open_with_sink(cx, &group_page());
    let at = view.read_with(cx, |v, _| v.bounds_of(502)).expect("laid out").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    for _ in 0..4 {
        tick(cx);
    }
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let clicks: Vec<_> = sent.borrow().iter().filter(|e| e["type"] == "click").cloned().collect();
    assert_eq!(clicks.len(), 1, "{:?}", sent.borrow());
    while tick(cx) > 0 {}
    // Released, the transition's frames can draw the button alone again.
    cx.simulate_mouse_move(at + point(px(0.), px(200.)), None, Modifiers::default());
    cx.run_until_parked();
    let (_, before) = cx.update(|window, _| window.karui_draws());
    while tick(cx) > 0 {}
    let (_, after) = cx.update(|window, _| window.karui_draws());
    assert!(after > before, "the hover-out transition was spliced");
}

type Sent = Rc<RefCell<Vec<serde_json::Value>>>;

/// `open_batch`, with the events the view sends to the page collected.
fn open_with_sink<'a>(cx: &'a mut TestAppContext, batch: &str) -> (Entity<WindowView>, &'a mut VisualTestContext, Sent) {
    let sent: Sent = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    let core = core_with(styles(), batch);
    let (view, cx) = cx.add_window_view(move |_, _| WindowView::new(core, 1).with_sink(sink));
    cx.run_until_parked();
    (view, cx, sent)
}

fn count(sent: &Sent, kind: &str) -> usize {
    sent.borrow().iter().filter(|e| e["type"] == kind).count()
}

#[gpui::test]
fn hover_events_once_per_hover_across_piece_changes(cx: &mut TestAppContext) {
    // A button with a hover colour transition and enter/leave listeners: hovering it in and out
    // makes it a piece and, idle again, inline; the page hears each hover once.
    let page = busy_page("small bg-line hover:bg-raised transition-colors", "button").replace(
        r#"transition-colors"}"#,
        r#"transition-colors","onMouseEnter":true,"onMouseLeave":true}"#,
    );
    let (view, cx, sent) = open_with_sink(cx, &page);
    let at = view.read_with(cx, |v, _| v.bounds_of(500)).expect("laid out").center();
    let away = at + point(px(0.), px(400.));
    let settle = |cx: &mut VisualTestContext| {
        let mut frames = 0;
        while tick(cx) > 0 {
            frames += 1;
            assert!(frames < 60, "the transition never ended");
        }
    };
    for cycle in 1..=2 {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.run_until_parked();
        // The transition ends with the pointer still inside; the page then draws again later
        // (a root render), past the time a piece stays after its run.
        settle(cx);
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        settle(cx);
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.run_until_parked();
        settle(cx);
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        settle(cx);
        assert_eq!(
            (count(&sent, "mouseenter"), count(&sent, "mouseleave")),
            (cycle, cycle),
            "after {cycle} hover cycles: {:?}",
            sent.borrow().iter().map(|e| e["type"].clone()).collect::<Vec<_>>()
        );
    }
}
