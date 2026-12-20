//! The GPUI view, drawn on GPUI's test platform (no GPU).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Bounds, Pixels, TestAppContext, px};
use karui_host::commands::HostCore;
use karui_host::view::{WindowView, warnings};
use karui_tree::{StyleTable, Tree, decode_batch};
use tokio::sync::mpsc::unbounded_channel;

/// The exact batch from react-dom's `first_render_is_one_batch`.
const FIRST_RENDER: &str = r#"[["c",4,"div",{"className":"flex"}],["c",3,"span",{}],["t",2,"hi"],["a",3,2],["a",4,3],["a",0,4]]"#;

fn core_with(styles: StyleTable, batch: &str) -> Rc<RefCell<HostCore>> {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles);
    Rc::new(RefCell::new(core))
}

fn grid_styles() -> StyleTable {
    StyleTable::from_json(include_str!("../../karui-tree/tests/fixtures/hml-grid.json")).unwrap()
}

fn size(b: Bounds<Pixels>) -> (f32, f32) {
    (f32::from(b.size.width), f32::from(b.size.height))
}

#[gpui::test]
fn renders_tree_without_panic(cx: &mut TestAppContext) {
    let core = core_with(grid_styles(), FIRST_RENDER);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    let (w, h) = view.read_with(cx, |v, _| size(v.bounds_of(4).expect("node 4 was laid out")));
    assert!(w > 0.0 && h > 0.0, "node 4 is {w}x{h}");
}

#[gpui::test]
fn fixed_node_renders_in_overlay(cx: &mut TestAppContext) {
    let styles = StyleTable::from_json(
        r#"{"classes":{
            "p-8":{"variant":"base","order":1,"decl":{"paddingLeft":{"px":32},"paddingTop":{"px":32}}},
            "fixed":{"variant":"base","order":2,"decl":{"position":"fixed"}},
            "right-4":{"variant":"base","order":3,"decl":{"right":{"px":16}}},
            "bottom-4":{"variant":"base","order":4,"decl":{"bottom":{"px":16}}},
            "box":{"variant":"base","order":5,"decl":{"width":{"px":120},"height":{"px":40}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap();
    // Node 2 (padded) holds node 3 (fixed), 120 x 40.
    let batch = r#"[["c",2,"div",{"className":"p-8"}],["c",3,"div",{"className":"fixed right-4 bottom-4 box"}],["a",2,3],["a",0,2]]"#;
    let core = core_with(styles, batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    let window = cx.update(|window, _| window.viewport_size());
    let b = view.read_with(cx, |v, _| v.bounds_of(3)).expect("node 3 was laid out");
    assert_eq!(size(b), (120.0, 40.0));
    assert_eq!(b.origin.x, window.width - px(16.) - px(120.));
    assert_eq!(b.origin.y, window.height - px(16.) - px(40.));
}

#[gpui::test]
fn unknown_tag_renders_as_div(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"marquee",{}],["t",2,"scroll"],["a",3,2],["a",0,3]]"#;
    let core = core_with(grid_styles(), batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    let (w, h) = view.read_with(cx, |v, _| size(v.bounds_of(3).expect("marquee was laid out")));
    assert!(w > 0.0 && h > 0.0, "marquee is {w}x{h}");
    // A second render of the same tree must not warn again.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let seen = warnings().iter().filter(|w| w.contains("unknown tag marquee")).count();
    assert_eq!(seen, 1);
}

#[gpui::test]
fn autofill_grid_follows_the_window_width(cx: &mut TestAppContext) {
    let class = "grid-cols-[repeat(auto-fill,minmax(148px,1fr))]";
    let batch = format!(
        r#"[["c",3,"div",{{"className":"grid {class} gap-4"}}],["c",4,"div",{{}}],["a",3,4],["a",0,3]]"#
    );
    let core = core_with(grid_styles(), &batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    // One cell is one track wide: (width - gaps) / columns, with the columns that fit.
    let track = |cx: &mut gpui::VisualTestContext, width: f32| {
        let w = f32::from(view.read_with(cx, |v, _| v.bounds_of(4)).expect("cell laid out").size.width);
        let cols = karui_host::style_map::autofill_columns(width, 148.0, 16.0);
        (w, (width - 16.0 * (cols as f32 - 1.0)) / cols as f32, cols)
    };
    let width = cx.update(|window, _| f32::from(window.viewport_size().width));
    let (got, want, cols) = track(cx, width);
    assert!(cols >= 2, "the test window is {width}px wide");
    assert!((got - want).abs() < 0.5, "{width}px: cell is {got}, want {want} ({cols} columns)");

    // Narrower: the count drops to 5 (5 x 148 + 4 x 16 = 804 <= 812).
    cx.simulate_resize(gpui::size(px(812.), px(600.)));
    cx.run_until_parked();
    // The resize frame found the column count stale and asked for another frame with
    // `on_next_frame`; the test platform has no frame loop, so deliver that frame here.
    let scheduled = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(scheduled, 1, "the stale column count must schedule one next-frame callback");
    cx.run_until_parked();
    let (got, want, cols) = track(cx, 812.0);
    assert_eq!(cols, 5);
    assert!((got - want).abs() < 0.5, "812px: cell is {got}, want {want}");
}

fn flow_styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "block":{"variant":"base","order":1,"decl":{"display":"block"}},
            "text-center":{"variant":"base","order":2,"decl":{"textAlign":"center"}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

/// Draws `batch` and returns each asked node's bounds.
fn laid_out(cx: &mut TestAppContext, batch: &str, ids: &[u64]) -> Vec<Bounds<Pixels>> {
    let core = core_with(flow_styles(), batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    ids.iter()
        .map(|id| view.read_with(cx, |v, _| v.bounds_of(*id)).unwrap_or_else(|| panic!("node {id} not laid out")))
        .collect()
}

#[gpui::test]
fn block_spans_stack(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{}],["c",4,"span",{"className":"block"}],["t",5,"one"],["c",6,"span",{"className":"block"}],["t",7,"two"],["a",4,5],["a",6,7],["a",3,4],["a",3,6],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 6]);
    assert_eq!(b[0].origin.x, b[1].origin.x);
    assert!(b[1].origin.y >= b[0].origin.y + b[0].size.height, "second block span sits below the first");
}

#[gpui::test]
fn text_and_button_share_a_row(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{}],["t",4,"Saved"],["c",5,"button",{}],["t",6,"Undo"],["a",5,6],["a",3,4],["a",3,5],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 5]);
    assert!(b[1].origin.x >= b[0].origin.x + b[0].size.width, "button is right of the text");
    assert!(b[1].origin.y < b[0].origin.y + b[0].size.height, "same line");
}

#[gpui::test]
fn lone_button_is_shrink_wrapped(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{}],["c",4,"button",{}],["t",5,"Undo"],["a",4,5],["a",3,4],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[3, 4]);
    assert!(b[1].size.width < b[0].size.width / 2.0, "button is {:?} in a {:?} parent", b[1].size, b[0].size);
}

#[gpui::test]
fn text_center_centres_the_row(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"text-center"}],["t",4,"a"],["c",5,"span",{}],["t",6,"b"],["a",5,6],["a",3,4],["a",3,5],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[3, 4, 5]);
    let left = b[1].origin.x - b[0].origin.x;
    let right = (b[0].origin.x + b[0].size.width) - (b[2].origin.x + b[2].size.width);
    assert!(left > px(50.) && (left - right).abs() < px(1.), "left gap {left:?}, right gap {right:?}");
}
