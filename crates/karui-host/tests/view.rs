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

// State and width variants (Task 5). Each variant here widens a 10 px box to 50 px, so the box's
// laid-out width says whether it applied.

fn variant_styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"display":"block","width":{"px":10},"height":{"px":10}}},
            "peer":{"variant":"base","order":0,"decl":{},"peer":true},
            "group":{"variant":"base","order":0,"decl":{},"group":true},
            "peer-checked:wide":{"variant":"peer-checked","order":10,"decl":{"width":{"px":50}}},
            "has-[:checked]:wide":{"variant":"has-checked","order":11,"decl":{"width":{"px":50}}},
            "has-[:disabled]:wide":{"variant":"has-disabled","order":12,"decl":{"width":{"px":50}}},
            "[&[open]]:wide":{"variant":"open","order":13,"decl":{"width":{"px":50}}},
            "[[open]>&]:wide":{"variant":"parent-open","order":14,"decl":{"width":{"px":50}}},
            "last:wide":{"variant":"last","order":15,"decl":{"width":{"px":50}}},
            "not-last:wide":{"variant":"not-last","order":16,"decl":{"width":{"px":50}}},
            "max-[1000px]:sr-only":{"variant":"max-w:1000","order":17,"decl":{"display":"none"}},
            "md:wide":{"variant":"min-w:768","order":18,"decl":{"width":{"px":50}}},
            "[:root[data-game-colors]_&]:wide":{"variant":"root-attr:data-game-colors","order":19,"decl":{"width":{"px":50}}},
            "group-focus-within:wide":{"variant":"group-focus-within","order":20,"decl":{"width":{"px":50}}},
            "last:w-30":{"variant":"last","order":21,"decl":{"width":{"px":30}}},
            "[&[open]]:w-40":{"variant":"open","order":22,"decl":{"width":{"px":40}}},
            "group-focus-visible:wide":{"variant":"group-focus-visible","order":23,"decl":{"width":{"px":50}}},
            "has-[:focus-visible]:wide":{"variant":"has-focus-visible","order":24,"decl":{"width":{"px":50}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

#[derive(Default)]
struct NoWindows;

impl karui_host::commands::WindowBackend for NoWindows {
    fn node_focus(&mut self, _: u32, _: karui_host::commands::NodeFocus) {}
    fn create(&mut self, _: u32, _: u32, _: &serde_json::Value) {}
    fn op(&mut self, _: u32, _: karui_electron::WindowOp) {}
    fn batch_applied(&mut self, _: u32) {}
    fn quit(&mut self, _: i32) {}
}

struct VariantRig<'a> {
    view: gpui::Entity<WindowView>,
    cx: &'a mut gpui::VisualTestContext,
    core: Rc<RefCell<HostCore>>,
}

impl VariantRig<'_> {
    fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> VariantRig<'a> {
        let core = core_with(variant_styles(), batch);
        let page = core.clone();
        let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        VariantRig { view, cx, core: page }
    }

    /// The page sends another batch; the view draws it.
    fn batch(&mut self, json: &str) {
        self.core
            .borrow_mut()
            .on_renderer_output(1, karui_renderer::RendererOutput::Batch(json.into()), &mut NoWindows);
        self.redraw();
    }

    fn redraw(&mut self) {
        for _ in 0..2 {
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    fn width(&mut self, id: u64) -> f32 {
        let b = self.view.read_with(self.cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} not laid out"));
        f32::from(b.size.width)
    }
}

#[gpui::test]
fn peer_checked_applies_when_previous_peer_input_checked(cx: &mut TestAppContext) {
    // Two rows: a checked peer radio then a dot, an unchecked peer radio then a dot. The dot
    // after a plain (non-peer) checked input does not count either.
    let batch = r#"[["c",3,"div",{}],
        ["c",4,"input",{"type":"radio","className":"peer","checked":true}],["c",5,"div",{"className":"box peer-checked:wide"}],
        ["c",6,"div",{}],
        ["c",7,"input",{"type":"radio","className":"peer"}],["c",8,"div",{"className":"box peer-checked:wide"}],
        ["c",9,"div",{}],
        ["c",10,"input",{"type":"radio","checked":true}],["c",11,"div",{"className":"box peer-checked:wide"}],
        ["a",3,4],["a",3,5],["a",6,7],["a",6,8],["a",9,10],["a",9,11],["a",0,3],["a",0,6],["a",0,9]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!((rig.width(5), rig.width(8), rig.width(11)), (50.0, 10.0, 10.0));
    // Checking the second radio and unchecking the first moves the style.
    rig.batch(r#"[["p",4,{},["checked"]],["p",7,{"checked":true},[]]]"#);
    assert_eq!((rig.width(5), rig.width(8)), (10.0, 50.0));
}

#[gpui::test]
fn has_checked_applies_to_label_wrapping_checked_radio(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"label",{"className":"box has-[:checked]:wide"}],["c",4,"span",{}],["c",5,"input",{"type":"radio","checked":true}],["a",4,5],["a",3,4],
        ["c",6,"label",{"className":"box has-[:checked]:wide"}],["c",7,"input",{"type":"radio"}],["a",6,7],
        ["a",0,3],["a",0,6]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!((rig.width(3), rig.width(6)), (50.0, 10.0));
    rig.batch(r#"[["p",5,{"checked":false},[]],["p",7,{"checked":true},[]]]"#);
    assert_eq!((rig.width(3), rig.width(6)), (10.0, 50.0));
}

#[gpui::test]
fn has_disabled_applies_to_an_ancestor_of_a_disabled_input(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"label",{"className":"box has-[:disabled]:wide"}],["c",4,"input",{"type":"checkbox","disabled":true}],["a",3,4],["a",0,3]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!(rig.width(3), 50.0);
    rig.batch(r#"[["p",4,{},["disabled"]]]"#);
    assert_eq!(rig.width(3), 10.0);
}

#[gpui::test]
fn max_width_variant_toggles_on_resize(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box max-[1000px]:sr-only"}],["c",4,"div",{"className":"box md:wide"}],["a",0,3],["a",0,4]]"#;
    let mut rig = VariantRig::open(cx, batch);
    rig.cx.simulate_resize(gpui::size(px(1200.), px(700.)));
    rig.redraw();
    assert_eq!(rig.width(3), 10.0, "1200 px wide: max-[1000px]: does not apply");
    assert_eq!(rig.width(4), 50.0, "1200 px wide: md: (>= 768) applies");
    rig.cx.simulate_resize(gpui::size(px(900.), px(700.)));
    rig.redraw();
    assert_eq!(rig.width(3), 0.0, "900 px wide: sr-only applies (display: none)");
    assert_eq!(rig.width(4), 50.0);
    rig.cx.simulate_resize(gpui::size(px(700.), px(700.)));
    rig.redraw();
    assert_eq!(rig.width(4), 10.0, "700 px wide: md: does not apply");
}

#[gpui::test]
fn open_variant_follows_open_prop(cx: &mut TestAppContext) {
    // `[&[open]]:` on the details itself, `[[open]>&]:` on its summary child.
    let batch = r#"[["c",3,"details",{"className":"box [&[open]]:wide","open":true}],["c",4,"summary",{"className":"box [[open]>&]:wide"}],["a",3,4],["a",0,3]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!((rig.width(3), rig.width(4)), (50.0, 50.0));
    rig.batch(r#"[["p",3,{},["open"]]]"#);
    assert_eq!((rig.width(3), rig.width(4)), (10.0, 10.0));
    rig.batch(r#"[["p",3,{"open":true},[]]]"#);
    assert_eq!((rig.width(3), rig.width(4)), (50.0, 50.0));
}

#[gpui::test]
fn last_and_not_last_follow_element_children(cx: &mut TestAppContext) {
    // A trailing text node does not make the last element any less last.
    let batch = r#"[["c",3,"div",{}],["c",4,"div",{"className":"box last:wide"}],["c",5,"div",{"className":"box last:wide"}],["c",6,"div",{"className":"box not-last:wide"}],["t",7," "],
        ["a",3,4],["a",3,5],["a",3,6],["a",3,7],["a",0,3]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!((rig.width(4), rig.width(5), rig.width(6)), (10.0, 10.0, 10.0));
    rig.batch(r#"[["r",3,6]]"#);
    assert_eq!((rig.width(4), rig.width(5)), (10.0, 50.0));
    rig.batch(r#"[["c",8,"div",{"className":"box not-last:wide"}],["i",3,8,4]]"#);
    assert_eq!((rig.width(8), rig.width(5)), (50.0, 50.0));
}

#[gpui::test]
fn root_attribute_variant_follows_rattr_ops(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box [:root[data-game-colors]_&]:wide"}],["a",0,3]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!(rig.width(3), 10.0);
    rig.batch(r#"[["rattr","data-game-colors",""]]"#);
    assert_eq!(rig.width(3), 50.0);
    rig.batch(r#"[["rattr","data-other","1"],["rattr","data-game-colors",null]]"#);
    assert_eq!(rig.width(3), 10.0);
}

#[gpui::test]
fn group_focus_within_follows_focus(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"group"}],["c",4,"button",{"className":"box"}],["c",5,"div",{"className":"box group-focus-within:wide"}],
        ["a",3,4],["a",3,5],["c",6,"div",{"className":"box group-focus-within:wide"}],["a",0,3],["a",0,6]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!(rig.width(5), 10.0);
    let view = rig.view.clone();
    rig.cx.update(|window, app| {
        view.update(app, |v, cx| v.node_focus(karui_host::commands::NodeFocus::Focus(4), window, cx))
    });
    rig.redraw();
    assert_eq!(rig.width(5), 50.0, "focus inside the group");
    assert_eq!(rig.width(6), 10.0, "outside the group");
    rig.cx.update(|window, app| {
        view.update(app, |v, cx| v.node_focus(karui_host::commands::NodeFocus::Blur(4), window, cx))
    });
    rig.redraw();
    assert_eq!(rig.width(5), 10.0, "focus left");
}

#[gpui::test]
fn later_variant_classes_win(cx: &mut TestAppContext) {
    // Both states hold: the class later in table order wins, whatever the className order.
    let batch = r#"[["c",3,"details",{"open":true}],["c",4,"div",{"className":"box [&[open]]:w-40 last:w-30","open":true}],["a",3,4],["a",0,3]]"#;
    let mut rig = VariantRig::open(cx, batch);
    assert_eq!(rig.width(4), 40.0);
}

#[gpui::test]
fn focus_visible_variants_follow_keyboard_focus(cx: &mut TestAppContext) {
    // A group button with a label inside it, and a box wrapping the button.
    let batch = r#"[["c",2,"div",{"className":"box has-[:focus-visible]:wide"}],["c",3,"button",{"className":"group"}],["c",4,"div",{"className":"box group-focus-visible:wide"}],
        ["a",3,4],["a",2,3],["a",0,2]]"#;
    let mut rig = VariantRig::open(cx, batch);
    let view = rig.view.clone();
    rig.cx.update(|window, app| {
        view.update(app, |v, cx| v.node_focus(karui_host::commands::NodeFocus::Focus(3), window, cx))
    });
    rig.redraw();
    assert_eq!((rig.width(2), rig.width(4)), (10.0, 10.0), "focused, but not from the keyboard");
    rig.cx.simulate_keystrokes("shift");
    rig.redraw();
    assert_eq!((rig.width(2), rig.width(4)), (50.0, 50.0), "the last input was the keyboard");
    rig.cx.simulate_mouse_move(gpui::point(px(500.), px(500.)), None, gpui::Modifiers::none());
    rig.redraw();
    assert_eq!((rig.width(2), rig.width(4)), (10.0, 10.0), "the mouse moved");
}
