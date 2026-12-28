//! The GPUI view, drawn on GPUI's test platform (no GPU).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Bounds, Modifiers, MouseButton, Pixels, TestAppContext, px};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, PageKey, WindowBackend};
use karui_host::view::{EventSink, WindowView, warnings};
use karui_renderer::RendererOutput;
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
    // Taffy works the column count out in the layout (`grid_cols_auto_fill`), so the resize
    // frame itself has it, with no frame after it.
    cx.simulate_resize(gpui::size(px(812.), px(600.)));
    cx.run_until_parked();
    let (got, want, cols) = track(cx, 812.0);
    assert_eq!(cols, 5);
    assert!((got - want).abs() < 0.5, "812px, the resize frame: cell is {got}, want {want}");
    let scheduled = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(scheduled, 0, "no correction frame");
}

fn flow_styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "block":{"variant":"base","order":1,"decl":{"display":"block"}},
            "text-center":{"variant":"base","order":2,"decl":{"textAlign":"center"}},
            "text-left":{"variant":"base","order":3,"decl":{"textAlign":"left"}},
            "h-40":{"variant":"base","order":4,"decl":{"height":{"px":40}}},
            "w-200":{"variant":"base","order":5,"decl":{"width":{"px":200}}},
            "flex":{"variant":"base","order":6,"decl":{"display":"flex"}},
            "w-300":{"variant":"base","order":7,"decl":{"width":{"px":300}}},
            "gap-3":{"variant":"base","order":8,"decl":{"rowGap":{"px":12},"columnGap":{"px":12}}},
            "flex-1":{"variant":"base","order":9,"decl":{"flexGrow":1,"flexShrink":1,"flexBasis":{"pct":0}}},
            "shrink-0":{"variant":"base","order":10,"decl":{"flexShrink":0}},
            "w-100":{"variant":"base","order":11,"decl":{"width":{"px":100}}},
            "aspect-[3/4]":{"variant":"base","order":12,"decl":{"aspectRatio":0.75}},
            "size-full":{"variant":"base","order":13,"decl":{"width":{"pct":100},"height":{"pct":100}}},
            "relative":{"variant":"base","order":14,"decl":{"position":"relative"}},
            "badge":{"variant":"base","order":15,"decl":{"position":"absolute","top":{"px":8},"left":{"px":8},"width":{"px":24},"height":{"px":24}}}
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

/// HML's settings hint: `<span class="block"><button>Find it…</button></span>`. An explicit
/// `display: block` lines its inline children up as a default block does: the button
/// shrink-wraps at the left instead of filling the line (and centring its text in it).
#[gpui::test]
fn explicit_block_shrink_wraps_its_inline_button(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"w-300"}],["c",4,"span",{"className":"block"}],["c",5,"button",{}],["t",6,"Find it"],["a",5,6],["a",4,5],["a",3,4],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 5]);
    assert_eq!(b[0].size.width, px(300.), "the block span fills its parent");
    assert!(b[1].size.width < px(150.), "the button is {:?} in a {:?} block", b[1].size, b[0].size);
    assert_eq!(b[1].origin.x, b[0].origin.x);
}

/// HML's game card: `<button class="relative block aspect-[3/4]"><img class="size-full">` (and
/// an absolute badge). The picture's 100% sizes resolve against the button, as a browser's do
/// (against the block, not the line box it sits in).
#[gpui::test]
fn size_full_img_in_a_block_button_fills_it(cx: &mut TestAppContext) {
    for (badge, class) in [(false, "relative block aspect-[3/4]"), (true, "relative block aspect-[3/4]")] {
        let extra = if badge { r#",["c",6,"span",{"className":"badge"}],["a",4,6]"# } else { "" };
        let batch = format!(
            r#"[["c",3,"div",{{"className":"w-200"}}],["c",4,"button",{{"className":"{class}"}}],["c",5,"img",{{"className":"size-full"}}],["a",4,5]{extra},["a",3,4],["a",0,3]]"#
        );
        let b = laid_out(cx, &batch, &[4, 5]);
        assert_eq!(b[0].size.width, px(200.), "{class} badge {badge}: the button");
        assert!((b[0].size.height - px(200. / 0.75)).abs() < px(1.), "{class} badge {badge}: the button is {:?}", b[0].size);
        assert_eq!(b[1], b[0], "{class} badge {badge}: the picture fills the button");
    }
}

#[gpui::test]
fn text_center_centres_the_row(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"text-center"}],["t",4,"a"],["c",5,"span",{}],["t",6,"b"],["a",5,6],["a",3,4],["a",3,5],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[3, 4, 5]);
    let left = b[1].origin.x - b[0].origin.x;
    let right = (b[0].origin.x + b[0].size.width) - (b[2].origin.x + b[2].size.width);
    assert!(left > px(50.) && (left - right).abs() < px(1.), "left gap {left:?}, right gap {right:?}");
}

fn centre_y(b: Bounds<Pixels>) -> f32 {
    f32::from(b.origin.y) + f32::from(b.size.height) / 2.0
}

fn centre_x(b: Bounds<Pixels>) -> f32 {
    f32::from(b.origin.x) + f32::from(b.size.width) / 2.0
}

#[gpui::test]
fn button_centres_its_content(cx: &mut TestAppContext) {
    // A browser's button lines its content up in the middle, both ways (text-align: center).
    let batch = r#"[["c",3,"div",{}],["c",4,"button",{"className":"h-40 w-200"}],["c",5,"span",{}],["t",6,"Thunderstore"],["a",5,6],["a",4,5],["a",3,4],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 5]);
    assert!((centre_y(b[0]) - centre_y(b[1])).abs() < 1.0, "button {:?}, content {:?}", b[0], b[1]);
    assert!((centre_x(b[0]) - centre_x(b[1])).abs() < 1.0, "button {:?}, content {:?}", b[0], b[1]);
}

#[gpui::test]
fn button_text_left_starts_its_content_at_the_left(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{}],["c",4,"button",{"className":"h-40 w-200 text-left"}],["c",5,"span",{}],["t",6,"Mods"],["a",5,6],["a",4,5],["a",3,4],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 5]);
    assert_eq!(b[0].origin.x, b[1].origin.x);
    assert!((centre_y(b[0]) - centre_y(b[1])).abs() < 1.0, "button {:?}, content {:?}", b[0], b[1]);
}

#[gpui::test]
fn flex_button_keeps_its_own_alignment(cx: &mut TestAppContext) {
    // `display: flex` without `items-center`: the content stretches and starts at the left.
    let batch = r#"[["c",3,"div",{}],["c",4,"button",{"className":"flex h-40 w-200"}],["c",5,"span",{}],["t",6,"Mods"],["a",5,6],["a",4,5],["a",3,4],["a",0,3]]"#;
    let b = laid_out(cx, batch, &[4, 5]);
    assert_eq!((b[0].origin.x, b[0].origin.y), (b[1].origin.x, b[1].origin.y));
}

/// HML's share dialog: `<div class="flex gap-3"><p class="flex-1">{long note}</p><button
/// class="shrink-0">`. The paragraph's automatic minimum width is its min-content width (its
/// longest word), so it shrinks and wraps and the button stays inside the row.
#[gpui::test]
fn flex_1_paragraph_wraps_to_leave_room_for_a_shrink_0_button(cx: &mut TestAppContext) {
    let note = "Anyone with the code can follow this profile and gets every change you make to it from now on";
    let batch = format!(
        r#"[["c",3,"div",{{"className":"flex gap-3 w-300"}}],["c",4,"p",{{"className":"flex-1"}}],["t",5,"{note}"],["c",6,"button",{{"className":"shrink-0 w-100"}}],["t",7,"Create"],["a",4,5],["a",6,7],["a",3,4],["a",3,6],["a",0,3]]"#
    );
    let b = laid_out(cx, &batch, &[3, 4, 6]);
    let (row, p, button) = (b[0], b[1], b[2]);
    assert!(button.right() <= row.right() + px(0.5), "the button sticks out of the row: row {row:?}, button {button:?}");
    assert!(p.size.width <= px(188.5), "the paragraph did not shrink: {p:?}");
    assert!(p.size.height > px(30.), "the paragraph did not wrap: {p:?}");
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
    fn node_focus(&mut self, _: karui_host::commands::PageKey, _: karui_host::commands::NodeFocus) {}
    fn create(&mut self, _: u32, _: u32, _: &serde_json::Value) {}
    fn op(&mut self, _: u32, _: karui_electron::WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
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
            .on_renderer_output(karui_host::commands::PageKey::static_page(1), karui_renderer::RendererOutput::Batch(json.into()), &mut NoWindows);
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
    assert_eq!((rig.width(2), rig.width(4)), (50.0, 50.0), "moving the mouse keeps it");
    rig.cx.simulate_click(gpui::point(px(500.), px(500.)), gpui::Modifiers::none());
    rig.redraw();
    assert_eq!((rig.width(2), rig.width(4)), (10.0, 10.0), "a press ends it");
}

// Task 6: lengths, inherited text-align, CSS order across the GPUI-state slots, divide, grid
// stacking, fit sizes and list markers.

fn task6_styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "w-full":{"variant":"base","order":1,"decl":{"width":{"pct":100}}},
            "max-w-[calc(100vw-2rem)]":{"variant":"base","order":2,"decl":{"maxWidth":{"calc":[{"px":-32},{"vw":100}]}}},
            "h-4":{"variant":"base","order":3,"decl":{"height":{"px":16}}},
            "text-center":{"variant":"base","order":4,"decl":{"textAlign":"center"}},
            "flex":{"variant":"base","order":5,"decl":{"display":"flex"}},
            "flex-col":{"variant":"base","order":6,"decl":{"flexDirection":"column"}},
            "grid":{"variant":"base","order":7,"decl":{"display":"grid"}},
            "[grid-area:1/1]":{"variant":"base","order":8,"decl":{"gridRow":1,"gridColumn":1}},
            "w-fit":{"variant":"base","order":9,"decl":{"width":"fit"}},
            "divide-y":{"variant":"base","order":10,"decl":{"divideY":1}},
            "divide-line":{"variant":"base","order":11,"decl":{"divideColor":[0.16,0.25,0.29,1]}},
            "list-disc":{"variant":"base","order":12,"decl":{"listStyle":"disc"}},
            "w-10":{"variant":"base","order":13,"decl":{"width":{"px":40}}},
            "w-20":{"variant":"base","order":14,"decl":{"width":{"px":80}}},
            "hover:bg-raised":{"variant":"hover","order":30,"decl":{"background":{"color":[0.1,0.1,0.12,1.0]}}},
            "has-[:checked]:bg-ember/[0.07]":{"variant":"has-checked","order":40,"decl":{"background":{"color":[1.0,0.6,0.24,0.07]}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

struct Rig<'a> {
    view: gpui::Entity<WindowView>,
    cx: &'a mut gpui::VisualTestContext,
    core: Rc<RefCell<HostCore>>,
}

impl Rig<'_> {
    fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> Rig<'a> {
        let core = core_with(task6_styles(), batch);
        let page = core.clone();
        let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
        cx.run_until_parked();
        Rig { view, cx, core: page }
    }

    fn batch(&mut self, json: &str) {
        self.core
            .borrow_mut()
            .on_renderer_output(karui_host::commands::PageKey::static_page(1), karui_renderer::RendererOutput::Batch(json.into()), &mut NoWindows);
        self.redraw();
    }

    fn redraw(&mut self) {
        for _ in 0..2 {
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    fn bounds(&mut self, id: u64) -> Bounds<Pixels> {
        self.view.read_with(self.cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} not laid out"))
    }
}

#[gpui::test]
fn calc_vw_resolves_against_viewport(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"w-full max-w-[calc(100vw-2rem)] h-4"}],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    rig.cx.simulate_resize(gpui::size(px(1000.), px(700.)));
    rig.redraw();
    assert_eq!(size(rig.bounds(3)), (968.0, 16.0));
    rig.cx.simulate_resize(gpui::size(px(800.), px(700.)));
    rig.redraw();
    assert_eq!(size(rig.bounds(3)).0, 768.0, "the viewport length follows a resize");
}

#[gpui::test]
fn text_align_inherits_into_nested_rows(cx: &mut TestAppContext) {
    // The centred block holds a plain block whose inline run must be centred too.
    let batch = r#"[["c",3,"div",{"className":"text-center"}],["c",4,"div",{}],["t",5,"a"],["c",6,"span",{}],["t",7,"b"],
        ["a",6,7],["a",4,5],["a",4,6],["a",3,4],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    let (outer, first, last) = (rig.bounds(4), rig.bounds(5), rig.bounds(6));
    let left = first.origin.x - outer.origin.x;
    let right = (outer.origin.x + outer.size.width) - (last.origin.x + last.size.width);
    assert!(left > px(50.) && (left - right).abs() < px(1.), "left gap {left:?}, right gap {right:?}");
}

#[gpui::test]
fn later_has_checked_keeps_its_tint_on_hover(cx: &mut TestAppContext) {
    // HML GithubDialog.tsx:17: hovering a checked option keeps the ember tint.
    let batch = r#"[["c",3,"label",{"className":"hover:bg-raised has-[:checked]:bg-ember/[0.07]"}],["c",4,"input",{"type":"radio"}],["a",3,4],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    let raised = karui_host::style_map::color(karui_tree::Rgba([0.1, 0.1, 0.12, 1.0]));
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.hover_background(3)), Some(raised), "unchecked: hover paints");
    rig.batch(r#"[["p",4,{"checked":true},[]]]"#);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.hover_background(3)), None, "checked: the later variant wins");
    rig.batch(r#"[["p",4,{},["checked"]]]"#);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.hover_background(3)), Some(raised));
}

#[gpui::test]
fn divide_y_borders_every_child_but_the_first(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"ul",{"className":"divide-y divide-line"}],
        ["c",4,"li",{}],["c",5,"div",{"className":"h-4"}],["a",4,5],
        ["c",6,"li",{}],["c",7,"div",{"className":"h-4"}],["a",6,7],
        ["c",8,"li",{}],["c",9,"div",{"className":"h-4"}],["a",8,9],
        ["a",3,4],["a",3,6],["a",3,8],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    let heights: Vec<f32> = [4, 6, 8].iter().map(|id| size(rig.bounds(*id)).1).collect();
    assert_eq!(heights, [16.0, 17.0, 17.0]);
}

#[gpui::test]
fn grid_area_children_share_one_cell(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"span",{"className":"grid"}],["c",4,"span",{"className":"[grid-area:1/1] w-10 h-4"}],["c",5,"span",{"className":"[grid-area:1/1] w-20 h-4"}],
        ["a",3,4],["a",3,5],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    let (a, b) = (rig.bounds(4), rig.bounds(5));
    assert_eq!(a.origin, b.origin, "both labels sit in the one cell");
}

#[gpui::test]
fn fit_width_shrink_wraps_in_a_column(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"flex flex-col"}],["c",4,"label",{"className":"flex w-fit"}],["c",5,"div",{"className":"w-10 h-4"}],
        ["a",4,5],["a",3,4],["a",0,3]]"#;
    let mut rig = Rig::open(cx, batch);
    assert_eq!(size(rig.bounds(4)).0, 40.0);
}

#[gpui::test]
fn list_disc_items_get_a_marker(cx: &mut TestAppContext) {
    // In a row, each item is as wide as its text; the marked one is wider.
    let batch = r#"[["c",3,"ul",{"className":"flex"}],["c",4,"li",{}],["t",5,"x"],["a",4,5],["a",3,4],
        ["c",6,"ul",{"className":"flex list-disc"}],["c",7,"li",{}],["t",8,"x"],["a",7,8],["a",6,7],
        ["a",0,3],["a",0,6]]"#;
    let mut rig = Rig::open(cx, batch);
    let (plain, marked) = (size(rig.bounds(4)).0, size(rig.bounds(7)).0);
    assert!(marked > plain + 2.0, "plain {plain}, marked {marked}");
}

// Task 7: live CSS variables, color-mix and gradients.

const INK_VAR: &str = r##"{"var":"--color-ink","fallback":"#0f191dff"}"##;

fn task7_styles() -> StyleTable {
    let ink = INK_VAR;
    let launch_bar_top = format!(
        r##"{{"angle":90,"space":"srgb","stops":[{{"color":{ink},"at":0}},{{"color":{{"var":"--color-ink","fallback":"#0f191dff","alpha":0.65}},"at":45}},{{"color":[0,0,0,0],"at":90}}]}}"##
    );
    let launch_bar_bottom = format!(r##"{{"angle":0,"space":"srgb","stops":[{{"color":{ink},"at":0}},{{"color":[0,0,0,0],"at":75}}]}}"##);
    StyleTable::from_json(&format!(
        r##"{{"classes":{{
            "box":{{"variant":"base","order":1,"decl":{{"width":{{"px":200}},"height":{{"px":40}}}}}},
            "bg-ember":{{"variant":"base","order":2,"decl":{{"background":{{"color":{{"var":"--color-ember","fallback":"#ff9a3cff"}}}}}}}},
            "bg-ember-hover":{{"variant":"base","order":3,"decl":{{"background":{{"color":{{"mix":[{{"var":"--color-ember","fallback":"#ff9a3cff"}},[1,1,1,1],50],"space":"srgb"}}}}}}}},
            "three-stops":{{"variant":"base","order":4,"decl":{{"backgroundImage":[{launch_bar_top}]}}}},
            "launch-bar":{{"variant":"base","order":5,"decl":{{"backgroundImage":[{launch_bar_top},{launch_bar_bottom}]}}}},
            "bg-gradient-to-b":{{"variant":"base","order":6,"decl":{{"backgroundImage":[{{"angle":180,"space":"oklab","stops":"tw"}}]}}}},
            "from-panel/30":{{"variant":"base","order":7,"decl":{{"gradientFrom":{{"var":"--color-panel","fallback":"#15232aff","alpha":0.3}}}}}},
            "to-panel":{{"variant":"base","order":8,"decl":{{"gradientTo":{{"var":"--color-panel","fallback":"#15232aff"}}}}}},
            "hover:bg-raised":{{"variant":"hover","order":9,"decl":{{"background":{{"color":[0.1,0.1,0.12,1.0]}}}}}}
        }},"root":{{"fontSize":14}}}}"##
    ))
    .unwrap()
}

fn hex(s: &str) -> gpui::Hsla {
    karui_host::style_map::color(karui_tree::parse_css_color(s).unwrap())
}

fn near_hsla(got: gpui::Hsla, want: gpui::Hsla) {
    let (g, w) = (gpui::Rgba::from(got), gpui::Rgba::from(want));
    let close = [(g.r, w.r), (g.g, w.g), (g.b, w.b), (g.a, w.a)].iter().all(|(a, b)| (a - b).abs() < 0.003);
    assert!(close, "{g:?} != {w:?}");
}

impl Rig<'_> {
    fn open_with<'a>(cx: &'a mut TestAppContext, styles: StyleTable, batch: &str) -> Rig<'a> {
        let core = core_with(styles, batch);
        let page = core.clone();
        let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
        cx.run_until_parked();
        Rig { view, cx, core: page }
    }

    fn solid_background(&mut self, id: u64) -> Option<gpui::Hsla> {
        let fill = self.view.read_with(self.cx, |v, _| v.background_of(id))?;
        let gpui::Fill::Color(background) = fill;
        background.as_solid()
    }

    fn bands(&mut self, id: u64) -> Vec<karui_host::gradient::PaintedBand> {
        self.view.read_with(self.cx, |v, _| v.painted_gradients(id))
    }
}

#[gpui::test]
fn setting_var_restyles_bg(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box bg-ember"}],["c",4,"div",{"className":"box bg-ember-hover"}],["a",0,3],["a",0,4]]"#;
    let mut rig = Rig::open_with(cx, task7_styles(), batch);
    assert_eq!(rig.solid_background(3), Some(hex("#ff9a3c")), "the build-time value until the page sets the token");
    rig.batch(r##"[["v","--color-ember","#00ff00"]]"##);
    assert_eq!(rig.solid_background(3), Some(hex("#00ff00")), "the next frame paints the page's colour");
    near_hsla(rig.solid_background(4).unwrap(), hex("#80ff80"));
    rig.batch(r#"[["v","--color-ember",null]]"#);
    assert_eq!(rig.solid_background(3), Some(hex("#ff9a3c")), "removing the variable brings the fallback back");
    // A value karui cannot draw keeps the fallback, with one warning per variable.
    rig.batch(r#"[["v","--color-ember","hsl(10 50% 50%)"],["v","--color-ember","rebeccapurple"]]"#);
    assert_eq!(rig.solid_background(3), Some(hex("#ff9a3c")));
    let seen = warnings().iter().filter(|w| w.contains("--color-ember") && w.contains("not a colour")).count();
    assert_eq!(seen, 1);
}

#[gpui::test]
fn three_stop_gradient_has_its_middle_colour_at_45_percent(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box three-stops"}],["a",0,3]]"#;
    let mut rig = Rig::open_with(cx, task7_styles(), batch);
    let node = rig.bounds(3);
    let bands = rig.bands(3);
    assert_eq!(bands.len(), 2, "three stops paint as two two-stop bands: {bands:?}");
    let middle = hex("#0f191d").opacity(0.65);
    // The first band ends, and the second starts, 45% along (90 of 200 px), in the middle colour.
    assert_eq!(bands[0].bounds.origin, node.origin);
    assert_eq!(bands[0].bounds.size.width, px(90.));
    assert_eq!(bands[1].bounds.origin.x, node.origin.x + px(90.));
    assert_eq!(bands[1].bounds.size.width, px(110.));
    near_hsla(bands[0].to, middle);
    near_hsla(bands[1].from, middle);
    near_hsla(bands[0].from, hex("#0f191d"));
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(3)), None, "the overlay paints it, not the node's background");
}

#[gpui::test]
fn two_gradient_layers_both_paint(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box launch-bar"}],["c",4,"div",{"className":"box"}],["a",3,4],["a",0,3]]"#;
    let mut rig = Rig::open_with(cx, task7_styles(), batch);
    let node = rig.bounds(3);
    let bands = rig.bands(3);
    assert_eq!(bands.len(), 3, "the bottom layer's band, then the top layer's two: {bands:?}");
    // The last layer is painted first, over the whole box.
    assert_eq!(bands[0].bounds, node);
    near_hsla(bands[0].from, hex("#0f191d"));
    near_hsla(bands[0].to, hex("transparent"));
    assert_eq!(bands[1].bounds.size.width, px(90.));
    // The overlay sits behind the children: the child still lays out at the box's origin.
    assert_eq!(rig.bounds(4).origin, node.origin);
}

#[gpui::test]
fn var_gradient_stop_restyles_after_the_var_changes(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box launch-bar"}],["c",5,"div",{"className":"box bg-gradient-to-b from-panel/30 to-panel"}],["a",0,3],["a",0,5]]"#;
    let mut rig = Rig::open_with(cx, task7_styles(), batch);
    // Bands: the bottom layer's, then the top layer's two (0-45%, 45-100%).
    near_hsla(rig.bands(3)[1].from, hex("#0f191d"));
    rig.batch(r##"[["v","--color-ink","#ff0000"],["v","--color-panel","#0000ff"]]"##);
    let bands = rig.bands(3);
    near_hsla(bands[0].from, hex("#ff0000"));
    near_hsla(bands[1].from, hex("#ff0000"));
    near_hsla(bands[2].from, hex("#ff0000").opacity(0.65));
    // A two-stop Tailwind gradient is the node's own GPUI background, and follows the variable too.
    let fill = rig.view.read_with(rig.cx, |v, _| v.background_of(5)).expect("a gradient background");
    let gpui::Fill::Color(background) = fill;
    assert_eq!(background.as_solid(), None, "a gradient, not a solid colour");
    assert!(rig.bands(5).is_empty(), "no overlay for a two-stop gradient");
    let want = gpui::linear_gradient(
        180.0,
        gpui::linear_color_stop(hex("#0000ff").opacity(0.3), 0.0),
        gpui::linear_color_stop(hex("#0000ff"), 1.0),
    )
    .color_space(gpui::ColorSpace::Oklab);
    assert_eq!(background, want);
}

#[gpui::test]
fn hover_colour_goes_under_a_gradient_background(cx: &mut TestAppContext) {
    // In CSS `hover:bg-*` changes the colour under the image; it must not replace the gradient.
    let batch = r#"[["c",3,"div",{"className":"box bg-gradient-to-b from-panel/30 to-panel hover:bg-raised"}],["a",0,3]]"#;
    let mut rig = Rig::open_with(cx, task7_styles(), batch);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(3)), None, "the gradient is not the node's own background");
    let bands = rig.bands(3);
    assert_eq!(bands.len(), 1, "the overlay paints the gradient: {bands:?}");
    near_hsla(bands[0].to, hex("#15232a"));
    let raised = karui_host::style_map::color(karui_tree::Rgba([0.1, 0.1, 0.12, 1.0]));
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.hover_background(3)), Some(raised));
}

#[gpui::test]
fn blur_classes_reach_the_element(cx: &mut TestAppContext) {
    let styles = StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":100},"height":{"px":40}}},
            "backdrop-blur-sm":{"variant":"base","order":2,"decl":{"backdropBlur":8}},
            "blur-2xl":{"variant":"base","order":3,"decl":{"blur":40}},
            "blur-none":{"variant":"base","order":4,"decl":{"blur":0}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap();
    let batch = r#"[["c",3,"div",{"className":"box backdrop-blur-sm"}],["c",4,"div",{"className":"box blur-2xl"}],["c",5,"div",{"className":"box blur-2xl blur-none"}],["c",6,"div",{"className":"box"}],["a",0,3],["a",0,4],["a",0,5],["a",0,6]]"#;
    let mut rig = Rig::open_with(cx, styles, batch);
    let blur = |rig: &mut Rig, id| rig.view.read_with(rig.cx, |v, _| v.blur_of(id));
    assert_eq!(blur(&mut rig, 3), (Some(8.0), None), "backdrop-blur-sm is a backdrop blur of sigma 8");
    assert_eq!(blur(&mut rig, 4), (None, Some(40.0)), "blur-2xl is a layer blur of sigma 40");
    assert_eq!(blur(&mut rig, 5), (None, Some(0.0)), "a later blur-none wins (zero draws nothing)");
    assert_eq!(blur(&mut rig, 6), (None, None));
}

/// GPUI's min-content measure for text (patched in vendor/gpui): the longest word, and wrapping
/// at that width breaks only between words.
#[gpui::test]
fn text_min_content_is_the_longest_word(cx: &mut TestAppContext) {
    cx.update(|app| {
        let mut wrapper = app.text_system().line_wrapper(gpui::font("Noto Sans"), px(14.));
        let text = "aaa bbbbbb cc dddd";
        let width = wrapper.min_content_width(text);
        assert_eq!(width, wrapper.min_content_width("bbbbbb "));
        assert!(width > wrapper.min_content_width("dddd"));
        let starts: Vec<usize> = wrapper
            .wrap_line(&[gpui::LineFragment::text(text)], width, gpui::IndentAdjustment::NoIndent)
            .map(|b| b.ix)
            .collect();
        assert!(!starts.is_empty(), "nothing wrapped at {width:?}");
        for ix in &starts {
            assert_eq!(text.as_bytes()[ix - 1], b' ', "a break inside a word at {ix}: {starts:?}");
        }
        assert_eq!(wrapper.min_content_width("one\nlonger"), wrapper.min_content_width("longer"));
    });
}

// Focus rings (Task 21): outlines painted outside the box.

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

fn ring_styles() -> StyleTable {
    StyleTable::from_json(
        r##"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":120},"height":{"px":40},"marginTop":{"px":20},"marginLeft":{"px":20}}},
            "overflow-hidden":{"variant":"base","order":2,"decl":{"overflowX":"hidden","overflowY":"hidden"}},
            "rounded":{"variant":"base","order":3,"decl":{"radius":8}},
            "focus-visible:ring-2":{"variant":"focus-visible","order":10,"decl":{"ringWidth":2,"ringColor":[1,0,0,1]}},
            "focus-visible:outline-2":{"variant":"focus-visible","order":11,"decl":{"outlineStyle":"solid","outlineWidth":2,"outlineColor":[1,0,0,1]}},
            "focus-visible:outline-offset-2":{"variant":"focus-visible","order":12,"decl":{"outlineOffset":2}}
        },"root":{"fontSize":14}}"##,
    )
    .unwrap()
}

/// Focuses the one button with Tab, as the user and the page's answer do.
fn tab_to_button<'a>(cx: &'a mut TestAppContext, class: &str) -> (gpui::Entity<WindowView>, &'a mut gpui::VisualTestContext) {
    let batch = format!(r#"[["c",3,"button",{{"className":"{class}"}}],["a",0,3]]"#);
    let core = core_with(ring_styles(), &batch);
    let page = core.clone();
    cx.update(karui_host::text_input::bind_keys);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(page, 1);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    let mut backend = Focus::default();
    core.borrow_mut().on_renderer_output(
        karui_host::commands::PageKey::static_page(1),
        karui_renderer::RendererOutput::Batch(r#"[["p",0,{"__focusNext":1},[]]]"#.into()),
        &mut backend,
    );
    cx.update(|window, app| view.update(app, |v, cx| backend.0.into_iter().for_each(|op| v.node_focus(op, window, cx))));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(cx.update(|window, app| view.read(app).focused(window, app)), Some(3));
    (view, cx)
}

#[derive(Default)]
struct Focus(Vec<karui_host::commands::NodeFocus>);

impl karui_host::commands::WindowBackend for Focus {
    fn create(&mut self, _: u32, _: u32, _: &serde_json::Value) {}
    fn op(&mut self, _: u32, _: karui_electron::WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: karui_host::commands::NodeFocus) {
        self.0.push(op);
    }
}

/// What shows of everything painted in `color`, as one ring: the union of the visible parts
/// (GPUI paints a border as strips, each the whole quad under a mask, or a plain rectangle).
struct Ring {
    bounds: (f32, f32, f32, f32),
    width: f32,
    radius: f32,
    /// The visible parts, to check what they leave uncovered.
    parts: Vec<Bounds<Pixels>>,
}

fn ring(cx: &mut gpui::VisualTestContext, color: [f32; 4]) -> Option<Ring> {
    let color = karui_host::style_map::color(karui_tree::Rgba(color));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let rect = |b: Bounds<gpui::ScaledPixels>| {
            Bounds::new(gpui::point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)), gpui::size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)))
        };
        let (mut parts, mut width, mut radius) = (Vec::new(), 0.0, 0.0);
        for q in window.painted_quads() {
            let bordered = q.border_color == color && q.border_widths.top.0 > 0.0;
            if !bordered && q.background != gpui::Background::from(color) {
                continue;
            }
            let part = rect(q.bounds).intersect(&rect(q.content_mask.bounds));
            if part.is_empty() {
                continue;
            }
            width = match bordered {
                true => q.border_widths.top.0 / scale,
                false => f32::from(part.size.width).min(f32::from(part.size.height)),
            };
            radius = q.corner_radii.top_left.0 / scale;
            parts.push(part);
        }
        let all = parts.iter().copied().reduce(|a, b| a.union(&b))?;
        let bounds = (f32::from(all.origin.x), f32::from(all.origin.y), f32::from(all.size.width), f32::from(all.size.height));
        Some(Ring { bounds, width, radius, parts })
    })
}

fn inflated(b: Bounds<Pixels>, by: f32) -> (f32, f32, f32, f32) {
    (f32::from(b.origin.x) - by, f32::from(b.origin.y) - by, f32::from(b.size.width) + 2.0 * by, f32::from(b.size.height) + 2.0 * by)
}

#[gpui::test]
fn ring_draws_outside_transparent_button_without_fill(cx: &mut TestAppContext) {
    let (view, cx) = tab_to_button(cx, "box focus-visible:ring-2");
    let button = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap();
    let painted = ring(cx, RED).expect("a ring");
    assert_eq!(painted.bounds, inflated(button, 2.0));
    assert_eq!(painted.width, 2.0);
    assert!(painted.parts.iter().all(|p| !p.intersects(&button)), "nothing over the button: {:?}", painted.parts);
    assert_eq!(view.read_with(cx, |v, _| v.background_of(3)), None, "the button stays transparent");
    let shadows = cx.update(|window, _| window.karui_painted_shadow_count());
    assert_eq!(shadows, 0, "no shadow fills the button");
}

#[gpui::test]
fn outline_offset_places_ring_outside(cx: &mut TestAppContext) {
    let (view, cx) = tab_to_button(cx, "box rounded focus-visible:outline-2 focus-visible:outline-offset-2");
    let button = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap();
    let painted = ring(cx, RED).expect("an outline");
    assert_eq!(painted.bounds, inflated(button, 4.0));
    assert_eq!(painted.width, 2.0, "the offset is a gap, not part of the ring");
    assert_eq!(painted.radius, 12.0);
}

#[gpui::test]
fn ring_on_overflow_hidden_button_is_not_clipped(cx: &mut TestAppContext) {
    let (view, cx) = tab_to_button(cx, "box rounded overflow-hidden focus-visible:outline-2 focus-visible:outline-offset-2");
    let button = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap();
    let painted = ring(cx, RED).expect("an outline outside the button's clip");
    assert_eq!(painted.bounds, inflated(button, 4.0), "all of it shows");
}

/// HML's title-bar game icon is `text-3xl … text-[8px]`: the later class sets the font size, and
/// `text-3xl`'s unitless line-height (a ratio, `{pct: 120}` as the compiler writes it) applies to
/// that size, 8 × 1.2 = 9.6 px, as in Chromium. A child inherits the ratio, not the px.
#[gpui::test]
fn unitless_line_height_follows_the_final_font_size(cx: &mut TestAppContext) {
    let styles = StyleTable::from_json(
        r#"{"classes":{
            "text-3xl":{"variant":"base","order":1,"decl":{"fontSize":30,"lineHeight":{"pct":120}}},
            "text-[8px]":{"variant":"base","order":2,"decl":{"fontSize":8}},
            "text-[20px]":{"variant":"base","order":3,"decl":{"fontSize":20}},
            "text-sm":{"variant":"base","order":4,"decl":{"fontSize":14,"lineHeight":{"pct":142.85714286}}}
        },"root":{"fontSize":14,"lineHeight":{"pct":145}}}"#,
    )
    .unwrap();
    // Node 2: the icon's text. Node 4 sets only text-3xl; its child 5 sets only a size.
    let batch = r#"[
        ["c",2,"div",{"className":"text-3xl text-[8px]"}],["t",3,"LC"],["a",2,3],["a",0,2],
        ["c",4,"div",{"className":"text-3xl"}],["c",5,"div",{"className":"text-[20px]"}],["t",6,"LC"],["a",5,6],["a",4,5],["a",0,4],
        ["c",7,"div",{"className":"text-sm"}],["t",8,"LC"],["a",7,8],["a",0,7]
    ]"#;
    let core = core_with(styles, batch);
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    for (node, font, line) in [(2, 8.0, 9.6), (5, 20.0, 24.0)] {
        let metrics = cx.update(|window, app| view.read(app).text_metrics_of(node, window));
        let (size_px, line_px) = metrics.expect("the node's text style");
        assert_eq!(size_px, font, "node {node}");
        assert!((line_px - line).abs() < 0.01, "node {node}: line height {line_px}, not {line}");
        // The line box drawn: the line height snapped to device pixels.
        let height = view.read_with(cx, |v, _| size(v.bounds_of(node).expect("laid out"))).1;
        assert!((height - line).abs() <= 0.5, "node {node}: line box {height}, not {line}");
    }
    // `text-sm`'s ratio (1.25 / 0.875) keeps enough digits to come out at exactly its 20 px.
    let metrics = cx.update(|window, app| view.read(app).text_metrics_of(7, window));
    assert_eq!(metrics, Some((14.0, 20.0)));
}

// ---- a reloaded page ----

fn reload_styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":120},"height":{"px":40}}},
            "scroller":{"variant":"base","order":2,"decl":{"height":{"px":40},"overflowY":"scroll","flexShrink":0}},
            "tall":{"variant":"base","order":3,"decl":{"height":{"px":200},"flexShrink":0}},
            "sel":{"variant":"base","order":4,"decl":{"selectText":true,"width":{"px":300}}},
            "faded":{"variant":"base","order":5,"decl":{"opacity":0.5}},
            "fades":{"variant":"base","order":6,"decl":{"transition":{"props":["opacity"],"ms":1000}}}
        },"root":{"fontSize":14,"selectText":false}}"#,
    )
    .unwrap()
}

/// What the backend does with a batch: what it asks of the view, in order.
#[derive(Default)]
struct Asked(Vec<u64>, Vec<NodeFocus>);

impl WindowBackend for Asked {
    fn batch_applied(&mut self, _: u32, touched: &[u64], _: karui_tree::Cascade) {
        self.0.extend_from_slice(touched);
    }
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: NodeFocus) {
        self.1.push(op);
    }
    fn create(&mut self, _: u32, _: u32, _: &serde_json::Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn quit(&mut self, _: i32) {}
}

/// The page commits `json`; the view hears of it as from the backend, all before the next frame.
fn commit(core: &Rc<RefCell<HostCore>>, view: &gpui::Entity<WindowView>, cx: &mut gpui::VisualTestContext, json: &str) {
    let mut asked = Asked::default();
    core.borrow_mut().on_renderer_output(PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut asked);
    cx.update(|window, app| {
        view.update(app, |view, cx| {
            view.batch_applied(&asked.0, Default::default(), cx);
            for op in asked.1 {
                view.node_focus(op, window, cx);
            }
        })
    });
}

fn draw(cx: &mut gpui::VisualTestContext) {
    // Twice: a request for a node the frame makes is run after it, and drawn by the next.
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn scroll_top(core: &Rc<RefCell<HostCore>>, id: u64) -> f32 {
    let store = core.borrow().layout_store(1).expect("the page has a layout store");
    store.read(id, 0, std::time::Duration::ZERO).unwrap_or_else(|| panic!("node {id} is published")).scroll_top
}

/// Scrollers 3 and 5 (child 4 and 6), scroller 8 with a spacer 9 above target 10, input 11 and
/// dialog 12.
const RELOADABLE: &str = r#"[["c",3,"div",{"className":"scroller","onScroll":true}],["c",4,"div",{"className":"tall"}],["a",3,4],
    ["c",5,"div",{"className":"scroller","onScroll":true}],["c",6,"div",{"className":"tall"}],["a",5,6],
    ["c",8,"div",{"className":"scroller"}],["c",9,"div",{"className":"tall"}],["c",10,"div",{"className":"tall"}],["a",8,9],["a",8,10],
    ["c",11,"input",{"className":"box"}],["c",12,"dialog",{"className":"box"}],
    ["a",0,3],["a",0,5],["a",0,8],["a",0,11],["a",0,12]]"#;

#[gpui::test]
fn a_reloaded_pages_first_commit_keeps_its_focus_scroll_and_dialog(cx: &mut TestAppContext) {
    let core = core_with(reload_styles(), RELOADABLE);
    let page = core.clone();
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(page, 1));
    cx.update(|window, _| window.activate_window());
    draw(cx);
    commit(&core, &view, cx, r#"[["p",3,{"__scrollTop":30},[]],["p",5,{"__scrollTop":30},[]]]"#);
    draw(cx);
    assert_eq!((scroll_top(&core, 3), scroll_top(&core, 5)), (30.0, 30.0));

    // The reload: a new page, which numbers its nodes from the start again.
    core.borrow_mut().attach_static_page(1, 1, Tree::new(), reload_styles());
    let mut first: Vec<serde_json::Value> = serde_json::from_str(RELOADABLE).unwrap();
    first.extend(
        serde_json::from_str::<Vec<serde_json::Value>>(
            r#"[["p",12,{"__open":true},[]],["p",11,{"__focus":true},[]],["p",3,{"__scrollTop":40},[]],["p",10,{"__scrollIntoView":true},[]]]"#,
        )
        .unwrap(),
    );
    commit(&core, &view, cx, &serde_json::to_string(&first).unwrap());
    draw(cx);
    assert_eq!(cx.update(|window, app| view.read(app).focused(window, app)), Some(11), "focus()");
    assert_eq!(scroll_top(&core, 3), 40.0, "scrollTop = 40");
    assert_eq!(scroll_top(&core, 8), 200.0, "scrollIntoView()");
    assert_eq!(view.read_with(cx, |v, _| v.disclosure_open(12)), Some(true), "dialog.show()");
    assert_eq!(scroll_top(&core, 5), 0.0, "the old page's offset is gone");
}

#[gpui::test]
fn a_reloaded_page_starts_without_the_old_pages_focus_selection_or_animations(cx: &mut TestAppContext) {
    let old = r#"[["c",3,"div",{"className":"scroller","onScroll":true}],["c",4,"div",{"className":"tall"}],["a",3,4],
        ["c",11,"input",{"className":"box"}],["c",13,"div",{"className":"sel"}],["t",14,"some words to select"],["a",13,14],
        ["c",15,"div",{"className":"box faded fades"}],["a",0,3],["a",0,11],["a",0,13],["a",0,15]]"#;
    let core = core_with(reload_styles(), old);
    let sent: Rc<RefCell<Vec<serde_json::Value>>> = Rc::default();
    let (page, seen) = (core.clone(), sent.clone());
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let sink: EventSink = Rc::new(move |json| seen.borrow_mut().push(serde_json::from_str(&json).unwrap()));
        let mut view = WindowView::new(page, 1).with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let text = view.read_with(cx, |v, _| v.bounds_of(13)).expect("the text block");
    let (from, to) = (text.origin + gpui::point(px(1.), px(5.)), text.origin + gpui::point(px(60.), px(5.)));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    commit(&core, &view, cx, r#"[["p",11,{"__focus":true},[]],["p",3,{"__scrollTop":30},[]]]"#);
    draw(cx);
    assert_eq!(cx.update(|window, app| view.read(app).focused(window, app)), Some(11));
    assert!(view.read_with(cx, |v, _| v.selection_rows_painted()) > 0, "selected");
    assert_eq!(view.read_with(cx, |v, _| v.opacity_of(15)), Some(0.5));

    core.borrow_mut().attach_static_page(1, 1, Tree::new(), reload_styles());
    sent.borrow_mut().clear();
    // The same nodes, node 15 no longer faded, and nothing asked for.
    commit(&core, &view, cx, &old.replace("box faded fades", "box fades"));
    draw(cx);
    assert_eq!(cx.update(|window, app| view.read(app).focused(window, app)), None);
    assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 0, "no selection");
    assert_eq!(view.read_with(cx, |v, _| v.opacity_of(15)), Some(1.0), "no transition from the old page's opacity");
    let news = sent.borrow().iter().filter(|e| e["type"] == "scroll" || e["type"] == "selectionchange").count();
    assert_eq!(news, 0, "a new page has not scrolled or selected: {:?}", sent.borrow());
    cx.simulate_keystrokes("a");
    let sent = sent.borrow();
    let key = sent.iter().find(|e| e["type"] == "keydown").expect("the page hears the key");
    assert_ne!(key["target"], 11, "no node has focus: {key}");
}

#[gpui::test]
fn a_reloaded_page_is_not_held_by_the_old_pages_open_select_or_range_drag(cx: &mut TestAppContext) {
    let old = r#"[["c",3,"select",{"className":"box"}],["c",4,"option",{"value":"a"}],["a",3,4],
        ["c",5,"input",{"className":"box","type":"range","onInput":true}],["a",0,3],["a",0,5]]"#;
    let core = core_with(reload_styles(), old);
    let sent: Rc<RefCell<Vec<serde_json::Value>>> = Rc::default();
    let (page, seen) = (core.clone(), sent.clone());
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let sink: EventSink = Rc::new(move |json| seen.borrow_mut().push(serde_json::from_str(&json).unwrap()));
        let mut view = WindowView::new(page, 1).with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let reload = |cx: &mut gpui::VisualTestContext| {
        core.borrow_mut().attach_static_page(1, 1, Tree::new(), reload_styles());
        commit(&core, &view, cx, old);
        draw(cx);
        sent.borrow_mut().clear();
    };
    let centre = |cx: &mut gpui::VisualTestContext, id: u64| view.read_with(cx, |v, _| v.bounds_of(id)).expect("laid out").center();

    let select = centre(cx, 3);
    cx.simulate_click(select, Modifiers::none());
    draw(cx);
    reload(cx);
    cx.simulate_keystrokes("escape");
    let keys = sent.borrow().iter().filter(|e| e["type"] == "keydown").count();
    assert_eq!(keys, 1, "the old page's popup is gone: {:?}", sent.borrow());

    let range = centre(cx, 5);
    cx.simulate_mouse_down(range, MouseButton::Left, Modifiers::none());
    reload(cx);
    cx.simulate_mouse_move(range + gpui::point(px(30.), px(0.)), Some(MouseButton::Left), Modifiers::none());
    let inputs = sent.borrow().iter().filter(|e| e["type"] == "input").count();
    assert_eq!(inputs, 0, "the drag was on the old page: {:?}", sent.borrow());
}
