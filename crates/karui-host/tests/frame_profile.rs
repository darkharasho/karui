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
            "fixed":{"variant":"base","order":4,"decl":{"position":"fixed"}}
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

#[gpui::test]
fn scroll_frame_records_whole_tree_passes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.take_frame_profiles());
    let at = view.read_with(cx, |v, _| v.bounds_of(2)).expect("the scroller was laid out").center();
    cx.update(|window, app| {
        let event = gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: Default::default(),
        };
        window.dispatch_event(gpui::PlatformInput::Scroll(event), app);
    });
    cx.run_until_parked();
    let top = view.read_with(cx, |v, _| v.bench_scroll_metrics(2)).map(|(top, _)| top);
    assert_eq!(top, Some(120.0), "the wheel scrolled the grid");
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty(), "the scroll drew a frame");
    // Today a scroll frame walks the whole tree (Task 6 makes this 0).
    assert!(profiles.iter().any(|p| p.whole_tree_passes >= 1), "{profiles:?}");
}
