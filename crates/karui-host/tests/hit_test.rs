//! Paint order and hit testing: which node the page hears from when boxes overlap. Each test
//! moves and clicks the pointer through GPUI (not `topmost_at` alone) and reads the event sink:
//! the node on top gets the event, the covered one gets none. Lists have 24 or more items, so
//! they are cached pieces (`PiecePolicy::Auto`) and the frames reuse them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, PageKey, WindowBackend};
use karui_host::view::{EventSink, WindowView};
use karui_renderer::RendererOutput;
use karui_tree::{Cascade, StyleTable, Tree, decode_batch};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "col":{"variant":"base","order":23,"decl":{"display":"flex","flexDirection":"column"}},
            "tall":{"variant":"base","order":22,"decl":{"width":{"px":200},"height":{"px":90}}},
            "row":{"variant":"base","order":1,"decl":{"width":{"px":400},"height":{"px":30}}},
            "bar":{"variant":"base","order":2,"decl":{"position":"relative","width":{"px":400},"height":{"px":30}}},
            "menu":{"variant":"base","order":3,"decl":{"position":"absolute","zIndex":20,"top":{"px":30},"left":{"px":0},"width":{"px":200}}},
            "menu-z-50":{"variant":"base","order":4,"decl":{"position":"absolute","zIndex":50,"top":{"px":0},"left":{"px":0},"width":{"px":200},"height":{"px":100}}},
            "relative":{"variant":"base","order":5,"decl":{"position":"relative"}},
            "relative-z-10":{"variant":"base","order":6,"decl":{"position":"relative","zIndex":10,"width":{"px":200},"height":{"px":100}}},
            "over-z-20":{"variant":"base","order":7,"decl":{"position":"absolute","zIndex":20,"top":{"px":0},"left":{"px":0},"width":{"px":200},"height":{"px":100}}},
            "card":{"variant":"base","order":8,"decl":{"position":"relative","width":{"px":200},"height":{"px":30}}},
            "cover":{"variant":"base","order":9,"decl":{"width":{"px":200},"height":{"px":30}}},
            "badge":{"variant":"base","order":10,"decl":{"position":"absolute","top":{"px":0},"left":{"px":0},"width":{"px":40},"height":{"px":20}}},
            "z-10":{"variant":"base","order":11,"decl":{"zIndex":10}},
            "hover:bg-on":{"variant":"hover","order":12,"decl":{"background":{"color":[0,1,0,1]}}},
            "backdrop":{"variant":"base","order":13,"decl":{"position":"fixed","zIndex":55,"top":{"px":0},"left":{"px":0},"right":{"px":0},"bottom":{"px":0}}},
            "dialog":{"variant":"base","order":14,"decl":{"position":"relative","marginTop":{"px":100},"marginLeft":{"px":20},"width":{"px":300},"height":{"px":300}}},
            "select":{"variant":"base","order":15,"decl":{"width":{"px":160},"height":{"px":30}}},
            "sticky":{"variant":"base","order":16,"decl":{"position":"absolute","zIndex":10,"top":{"px":30},"left":{"px":0},"width":{"px":300},"height":{"px":150}}},
            "toasts":{"variant":"base","order":17,"decl":{"position":"fixed","zIndex":80,"top":{"px":150},"left":{"px":0},"width":{"px":250},"pointerEventsNone":true}},
            "toast":{"variant":"base","order":18,"decl":{"width":{"px":250},"height":{"px":50},"pointerEventsNone":false}},
            "icon":{"variant":"base","order":19,"decl":{"position":"absolute","top":{"px":7},"left":{"px":8},"width":{"px":16},"height":{"px":16}}},
            "field":{"variant":"base","order":20,"decl":{"width":{"px":200},"height":{"px":30},"paddingLeft":{"px":32}}},
            "dot":{"variant":"base","order":21,"decl":{"width":{"px":10},"height":{"px":10},"background":{"color":[1,0,0,1]},"animation":{"name":"pulse","ms":2000,"iterations":"infinite","ease":"linear"}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

#[derive(Default)]
struct Backend {
    touched: Vec<(Vec<u64>, Cascade)>,
    focus: Vec<NodeFocus>,
}

impl WindowBackend for Backend {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, touched: &[u64], cascade: Cascade) {
        self.touched.push((touched.to_vec(), cascade));
    }
    fn quit(&mut self, _: i32) {}
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: NodeFocus) {
        self.focus.push(op);
    }
}

/// Outside the window: moving there leaves every box, so the next move enters afresh.
fn away() -> Point<Pixels> {
    point(px(-10.), px(-10.))
}

struct Rig<'a> {
    view: gpui::Entity<WindowView>,
    cx: &'a mut VisualTestContext,
    core: Rc<RefCell<HostCore>>,
    sent: Rc<RefCell<Vec<Value>>>,
}

fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> Rig<'a> {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let page = core.clone();
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    cx.update(karui_host::text_input::bind_keys);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1).with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let mut rig = Rig { view, cx, core: page, sent };
    rig.settle();
    rig
}

impl Rig<'_> {
    /// One frame, as a notify draws it (cached pieces stay cached).
    fn frame(&mut self) {
        self.view.update(self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
    }

    /// Frames until one renders no piece.
    fn settle(&mut self) {
        for _ in 0..10 {
            let before = self.renders();
            self.frame();
            if self.renders() == before {
                return;
            }
        }
        panic!("pieces never settled");
    }

    fn renders(&mut self) -> u64 {
        self.view.read_with(self.cx, |v, _| v.piece_roots().iter().map(|r| v.piece_renders(*r)).sum())
    }

    fn piece_renders(&mut self, root: u64) -> u64 {
        self.view.read_with(self.cx, |v, _| v.piece_renders(root))
    }

    fn batch(&mut self, json: &str) {
        let mut backend = Backend::default();
        self.core.borrow_mut().on_renderer_output(PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut backend);
        for (touched, cascade) in backend.touched {
            self.view.update(self.cx, |v, cx| v.batch_applied(&touched, cascade, cx));
        }
        for op in backend.focus {
            let view = self.view.clone();
            self.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        }
        self.cx.run_until_parked();
    }

    fn centre(&mut self, id: u64) -> Point<Pixels> {
        self.view.read_with(self.cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} not laid out")).center()
    }

    /// Forgets the events so far, moves the pointer to `at` and clicks there.
    fn point_and_click(&mut self, at: Point<Pixels>) {
        // Arrive from the bare page, so a box the pointer started in is not already entered.
        self.cx.simulate_mouse_move(away(), None, Modifiers::none());
        self.cx.run_until_parked();
        self.sent.borrow_mut().clear();
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.cx.simulate_click(at, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn targets(&self, kind: &str) -> Vec<u64> {
        self.sent.borrow().iter().filter(|e| e["type"] == kind).map(|e| e["target"].as_u64().unwrap()).collect()
    }

    /// No pointer or click event at all for any of `covered`.
    fn assert_nothing_for(&self, covered: impl IntoIterator<Item = u64>) {
        let covered: Vec<u64> = covered.into_iter().collect();
        for event in self.sent.borrow().iter() {
            let target = event["target"].as_u64().unwrap_or(u64::MAX);
            let kind = event["type"].as_str().unwrap();
            assert!(
                !(covered.contains(&target) && matches!(kind, "click" | "mousedown" | "mouseup" | "mouseenter")),
                "covered node {target} got {kind}: {:?}",
                self.sent.borrow()
            );
        }
    }

    fn hovered(&mut self) -> Vec<u64> {
        self.view.read_with(self.cx, |v, _| v.hovered_nodes())
    }
}

/// `n` rows in a list (node 10), each a button (`100 + i`) that hears clicks and hovers and has a
/// `hover:` style: with 24 or more, each is a cached piece.
fn list(n: u64) -> String {
    let mut ops = String::from(r#"["c",10,"div",{"className":"col"}]"#);
    for id in 100..100 + n {
        ops += &format!(r#",["c",{id},"button",{{"className":"row hover:bg-on","onClick":true,"onMouseEnter":true}}],["a",10,{id}]"#);
    }
    ops += r#",["a",0,10]"#;
    ops
}

const ROWS: std::ops::Range<u64> = 100..130;

#[gpui::test]
fn menu_over_page_receives_click_not_page(cx: &mut TestAppContext) {
    // A bar (3) over the list; its menu (5, z-20) with an item (6) comes with a later batch.
    let batch = format!(r#"[["c",3,"div",{{"className":"bar"}}],["a",0,3],{}]"#, list(30));
    let mut rig = open(cx, &batch);
    let at = rig.centre(101);
    rig.point_and_click(at);
    assert_eq!(rig.targets("click"), [101], "the row takes the click before the menu is open");
    rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
    rig.settle();
    let renders: Vec<u64> = ROWS.map(|id| rig.piece_renders(id)).collect();
    assert!(renders.iter().all(|&r| r > 0), "the rows are pieces: {renders:?}");

    rig.batch(r#"[["c",5,"div",{"className":"menu"}],["c",6,"button",{"className":"row","onClick":true,"onMouseEnter":true}],["a",5,6],["a",3,5]]"#);
    rig.frame();
    let item = rig.centre(6);
    // Before the click (GPUI draws every view again for one): the rows were replayed.
    assert_eq!(ROWS.map(|id| rig.piece_renders(id)).collect::<Vec<_>>(), renders, "the rows were reused");
    rig.point_and_click(item);
    assert_eq!(rig.targets("click"), [6], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [6]);
    rig.assert_nothing_for(ROWS);
    assert!(rig.hovered().is_empty(), "no row under the menu is hovered: {:?}", rig.hovered());

    // Closed again: nothing of it is left to take the click.
    rig.batch(r#"[["r",3,5]]"#);
    rig.frame();
    rig.point_and_click(item);
    assert_eq!(rig.targets("click"), [100], "{:?}", rig.sent.borrow());
}

/// A menu raised from inside a list item (a cached piece that is reused) is over the items
/// after it.
#[gpui::test]
fn menu_inside_a_reused_piece_takes_the_click(cx: &mut TestAppContext) {
    let mut ops = list(30);
    ops += r#",["c",5,"div",{"className":"menu-z-50"}],["c",6,"button",{"className":"tall","onClick":true,"onMouseEnter":true}],["a",5,6],["a",101,5]"#;
    // A dot outside the list that never stops pulsing: its frames splice the root.
    ops += r#",["c",7,"div",{"className":"dot"}],["a",0,7]"#;
    let mut rig = open_animated(cx, &format!("[{ops}]"));
    let item = rig.centre(6);
    let covered = 102..105;
    assert!(rig.view.read_with(rig.cx, |v, _| v.bounds_of(103)).unwrap().contains(&item) || rig.view.read_with(rig.cx, |v, _| v.bounds_of(102)).unwrap().contains(&item));
    let renders = rig.piece_renders(101);
    let splices = rig.cx.update(|window, _| window.karui_draws()).1;
    for _ in 0..5 {
        rig.tick();
    }
    assert!(rig.cx.update(|window, _| window.karui_draws()).1 > splices, "the pulse spliced frames");
    assert_eq!(rig.piece_renders(101), renders, "the piece with the menu was reused");
    rig.point_and_click(item);
    assert_eq!(rig.targets("click"), [6], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [6]);
    rig.assert_nothing_for(covered);
}

fn open_animated<'a>(cx: &'a mut TestAppContext, batch: &str) -> Rig<'a> {
    let mut rig = open(cx, batch);
    rig.tick();
    rig.tick();
    rig
}

impl Rig<'_> {
    /// Lets an animation's next frame draw.
    fn tick(&mut self) {
        self.cx.background_executor.advance_clock(Duration::from_millis(16));
        self.cx.update(|window, cx| window.simulate_next_frame(cx));
        self.cx.run_until_parked();
    }
}

/// HML's badges sit on their cover button. A badge beside (not inside) what it covers, raised or
/// not, is all that hovers.
#[gpui::test]
fn hover_over_overlapping_badge_hovers_badge_only(cx: &mut TestAppContext) {
    // 30 cards (pieces), each a wrapper holding a cover button (`200+i`) and a badge (`300+i`)
    // over its corner: card 1's badge has a z-index.
    let mut ops = String::from(r#"["c",10,"div",{}]"#);
    for i in 0..30u64 {
        let (card, cover, badge) = (100 + i, 200 + i, 300 + i);
        let z = if i == 1 { " z-10" } else { "" };
        ops += &format!(
            r#",["c",{card},"div",{{"className":"card"}}],["c",{cover},"button",{{"className":"cover hover:bg-on","onClick":true,"onMouseEnter":true}}],["c",{badge},"span",{{"className":"badge hover:bg-on{z}","onClick":true,"onMouseEnter":true}}],["a",{card},{cover}],["a",{card},{badge}],["a",10,{card}]"#
        );
    }
    ops += r#",["a",0,10]"#;
    let mut rig = open(cx, &format!("[{ops}]"));
    rig.settle();
    let renders = rig.piece_renders(101);
    for (cover, badge) in [(201, 301), (202, 302)] {
        let at = rig.centre(badge);
        rig.sent.borrow_mut().clear();
        rig.cx.simulate_mouse_move(at, None, Modifiers::none());
        rig.cx.run_until_parked();
        assert_eq!(rig.targets("mouseenter"), [badge], "{:?}", rig.sent.borrow());
        assert_eq!(rig.hovered(), [badge], "only the badge has its hover style");
        rig.point_and_click(at);
        assert_eq!(rig.targets("click"), [badge], "{:?}", rig.sent.borrow());
        rig.assert_nothing_for([cover]);
        rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
        rig.cx.run_until_parked();
    }
    assert!(renders > 0);
}

/// The page under a modal hears nothing: neither a click nor a hover.
#[gpui::test]
fn modal_backdrop_blocks_clicks_and_hover_to_page(cx: &mut TestAppContext) {
    let mut rig = open(cx, &format!("[{}]", list(30)));
    let at = rig.centre(102);
    rig.sent.borrow_mut().clear();
    rig.cx.simulate_mouse_move(at, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.targets("mouseenter"), [102]);
    rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
    rig.settle();
    let renders = rig.piece_renders(120);
    rig.batch(r#"[["c",5,"div",{"className":"backdrop","onClick":true,"onMouseEnter":true}],["c",6,"div",{"className":"dialog"}],["a",5,6],["a",0,5]]"#);
    rig.frame();
    assert_eq!(rig.piece_renders(120), renders, "the page's pieces were reused under the modal");
    // Outside the dialog: the backdrop's own. Inside it: the dialog's.
    let outside = point(px(380.), rig.centre(102).y);
    rig.point_and_click(outside);
    assert_eq!(rig.targets("click"), [5], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [5]);
    rig.assert_nothing_for(ROWS);
    assert!(rig.hovered().is_empty(), "{:?}", rig.hovered());
    let inside = point(px(100.), rig.centre(104).y);
    rig.point_and_click(inside);
    assert_eq!(rig.targets("click"), [6], "{:?}", rig.sent.borrow());
    rig.assert_nothing_for(ROWS);
}

/// A select inside a modal opens its list over the dialog, its raised boxes too.
#[gpui::test]
fn select_popup_over_modal_receives_click(cx: &mut TestAppContext) {
    let mut ops = list(30);
    // Backdrop 5 holds dialog 6: a select (7) and, below it, a sticky raised box (8).
    ops += r#",["c",5,"div",{"className":"backdrop","onClick":true}],["c",6,"div",{"className":"dialog"}]"#;
    ops += r#",["c",7,"select",{"className":"select","value":"a"}]"#;
    for (n, value) in [(20, "a"), (22, "b"), (24, "c")] {
        ops += &format!(r#",["c",{n},"option",{{"value":"{value}"}}],["t",{},"{value}"],["a",{n},{}],["a",7,{n}]"#, n + 1, n + 1);
    }
    ops += r#",["c",8,"div",{"className":"sticky","onClick":true,"onMouseEnter":true}],["a",6,7],["a",6,8],["a",5,6],["a",0,5]"#;
    let mut rig = open(cx, &format!("[{ops}]"));
    let select = rig.centre(7);
    rig.point_and_click(select);
    assert!(rig.view.read_with(rig.cx, |v, _| v.select_is_open(7)), "{:?}", rig.sent.borrow());
    rig.frame();
    let option = rig.view.read_with(rig.cx, |v, _| v.select_option_center(1)).expect("the popup is drawn");
    let sticky = rig.view.read_with(rig.cx, |v, _| v.bounds_of(8)).unwrap();
    assert!(sticky.contains(&option), "the option is over the sticky box: {sticky:?} {option:?}");
    rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
    rig.sent.borrow_mut().clear();
    rig.cx.simulate_mouse_move(option, None, Modifiers::none());
    rig.cx.run_until_parked();
    rig.assert_nothing_for(ROWS.chain([5, 6, 8]));
    rig.cx.simulate_click(option, Modifiers::none());
    rig.cx.run_until_parked();
    // Once it has closed, what was under it is under the pointer (a browser hovers it too).
    rig.sent.borrow_mut().retain(|e| e["type"] != "mouseenter");
    let changes: Vec<Value> = rig.sent.borrow().iter().filter(|e| e["type"] == "change").cloned().collect();
    assert_eq!(changes, [json!({"type":"change","target":7,"value":"b"})], "{:?}", rig.sent.borrow());
    rig.assert_nothing_for(ROWS.chain([5, 6, 8]));
}

/// HML's toast list takes no pointer, its toasts do; over a modal with a raised box in it, the
/// toast still takes its click.
#[gpui::test]
fn toast_over_modal_takes_its_own_click(cx: &mut TestAppContext) {
    let mut ops = list(30);
    ops += r#",["c",5,"div",{"className":"backdrop","onClick":true}],["c",6,"div",{"className":"dialog"}]"#;
    ops += r#",["c",8,"div",{"className":"sticky","onClick":true,"onMouseEnter":true}],["a",6,8],["a",5,6],["a",0,5]"#;
    ops += r#",["c",9,"div",{"className":"toasts"}],["c",11,"div",{"className":"toast","onClick":true,"onMouseEnter":true}],["a",9,11],["a",0,9]"#;
    let mut rig = open(cx, &format!("[{ops}]"));
    let toast = rig.centre(11);
    let sticky = rig.view.read_with(rig.cx, |v, _| v.bounds_of(8)).unwrap();
    assert!(sticky.contains(&toast), "the toast is over the raised box: {sticky:?} {toast:?}");
    rig.point_and_click(toast);
    assert_eq!(rig.targets("click"), [11], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [11]);
    rig.assert_nothing_for(ROWS.chain([5, 6, 8]));
}

/// HML's search boxes draw an icon over the field, before it in the tree. A click on the icon is
/// the icon's; a click on the field's text focuses the field.
#[gpui::test]
fn absolute_icon_over_input_takes_click_input_keeps_focus_on_text_area(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"bar"}],["c",4,"svg",{"className":"icon","onClick":true,"onMouseEnter":true}],
        ["c",5,"input",{"className":"field","onClick":true,"onMouseEnter":true,"value":""}],["a",3,4],["a",3,5],["a",0,3]]"#;
    let mut rig = open(cx, &batch.lines().map(str::trim).collect::<String>());
    let icon = rig.centre(4);
    rig.point_and_click(icon);
    assert_eq!(rig.targets("click"), [4], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [4]);
    rig.assert_nothing_for([5]);
    let focused = rig.cx.update(|window, cx| rig.view.read(cx).focused(window, cx));
    assert_ne!(focused, Some(5), "a press on the icon does not focus the field under it");

    let text = point(px(150.), rig.centre(5).y);
    rig.point_and_click(text);
    assert_eq!(rig.targets("click"), [5], "{:?}", rig.sent.borrow());
    rig.frame();
    let focused = rig.cx.update(|window, cx| rig.view.read(cx).focused(window, cx));
    assert_eq!(focused, Some(5));
    rig.cx.simulate_input("ab");
    let typed: Vec<Value> = rig.sent.borrow().iter().filter(|e| e["type"] == "input").map(|e| e["value"].clone()).collect();
    assert_eq!(typed.last(), Some(&json!("ab")), "{:?}", rig.sent.borrow());
}

/// A z-50 box inside a z-10 context is under a z-20 box beside that context: it is painted so,
/// and hit so.
#[gpui::test]
fn raised_box_in_lower_context_stays_under_higher_sibling_context(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"relative-z-10"}],["c",4,"div",{"className":"menu-z-50","onClick":true,"onMouseEnter":true}],
        ["c",5,"div",{"className":"over-z-20","onClick":true,"onMouseEnter":true}],["a",3,4],["a",0,3],["a",0,5]]"#;
    let mut rig = open(cx, &batch.lines().map(str::trim).collect::<String>());
    let at = rig.centre(4);
    rig.point_and_click(at);
    assert_eq!(rig.targets("click"), [5], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [5]);
    rig.assert_nothing_for([4]);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(5), "topmost_at agrees");
}

/// A positioned badge or icon takes the pointer from the sibling under it, not from the boxes
/// around it: they stay hovered, as CSS keeps them. Also in cached pieces replayed at a new place.
#[gpui::test]
fn positioned_box_leaves_the_boxes_around_it_hovered(cx: &mut TestAppContext) {
    // 30 cards (pieces): a card (`100+i`) with a `hover:` style holding a cover button (`200+i`)
    // and a badge (`300+i`), and a button (`400+i`) holding a positioned icon (`500+i`).
    let mut ops = String::from(r#"["c",10,"div",{}]"#);
    for i in 0..30u64 {
        let (card, cover, badge, button, icon) = (100 + i, 200 + i, 300 + i, 400 + i, 500 + i);
        if i == 1 {
            ops += &format!(
                r#",["c",{button},"button",{{"className":"bar hover:bg-on","onMouseEnter":true}}],["c",{icon},"svg",{{"className":"icon hover:bg-on","onClick":true,"onMouseEnter":true}}],["a",{button},{icon}]"#
            );
        }
        ops += &format!(
            r#",["c",{card},"div",{{"className":"relative hover:bg-on","onMouseEnter":true}}],["c",{cover},"button",{{"className":"cover hover:bg-on","onMouseEnter":true}}],["c",{badge},"span",{{"className":"badge hover:bg-on","onClick":true,"onMouseEnter":true}}],["a",{card},{cover}],["a",{card},{badge}],["a",10,{card}]"#
        );
        if i == 1 {
            ops += &format!(r#",["a",{card},{button}]"#);
        }
    }
    ops += r#",["a",0,10]"#;
    let mut rig = open(cx, &format!("[{ops}]"));
    // The node pointed at, what is around it, and what is under it.
    let check = |rig: &mut Rig, cases: &[(u64, &[u64], u64)]| {
        for &(top, around, under) in cases {
            let point = rig.centre(top);
            rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
            rig.cx.run_until_parked();
            rig.sent.borrow_mut().clear();
            rig.cx.simulate_mouse_move(point, None, Modifiers::none());
            rig.cx.run_until_parked();
            let mut want = around.to_vec();
            want.push(top);
            want.sort_unstable();
            let mut entered = rig.targets("mouseenter");
            entered.sort_unstable();
            assert_eq!(entered, want, "{:?}", rig.sent.borrow());
            assert_eq!(rig.hovered(), want, "the hover styles");
            rig.point_and_click(point);
            assert_eq!(rig.targets("click"), [top], "{:?}", rig.sent.borrow());
            rig.assert_nothing_for([under]);
        }
    };
    check(&mut rig, &[(301, &[101], 201), (501, &[101, 401], 201)]);
    // Something above the list moves the cards: their pieces are replayed, moved (with the
    // pointer off them).
    rig.cx.simulate_mouse_move(away(), None, Modifiers::none());
    rig.settle();
    let renders = rig.piece_renders(102);
    let before = rig.centre(302);
    rig.batch(r#"[["c",9,"div",{"className":"row"}],["i",0,9,10]]"#);
    rig.frame();
    assert_eq!(rig.piece_renders(102), renders, "the piece was replayed");
    assert_ne!(rig.centre(302), before, "and moved");
    check(&mut rig, &[(302, &[102], 202)]);
}

/// Chromium keeps the boxes around a dropdown hovered while the pointer is in it: `:hover` stays
/// and they get no `mouseleave`.
#[gpui::test]
#[ignore = "raised box hover drops ancestors, see stacking.rs"]
fn raised_menu_keeps_its_ancestors_hovered(cx: &mut TestAppContext) {
    // A row (3) holding its dropdown (4, z-20), which hangs below it.
    let batch = r#"[["c",3,"div",{"className":"bar hover:bg-on","onMouseEnter":true,"onMouseLeave":true}],
        ["c",4,"div",{"className":"menu hover:bg-on","onMouseEnter":true}],["c",5,"div",{"className":"tall"}],
        ["a",4,5],["a",3,4],["a",0,3]]"#;
    let mut rig = open(cx, &batch.lines().map(str::trim).collect::<String>());
    let row = point(px(300.), rig.centre(3).y);
    rig.cx.simulate_mouse_move(row, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.targets("mouseenter"), [3]);
    rig.sent.borrow_mut().clear();
    let menu = rig.centre(4);
    rig.cx.simulate_mouse_move(menu, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.targets("mouseenter"), [4], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseleave"), Vec::<u64>::new(), "{:?}", rig.sent.borrow());
    assert_eq!(rig.hovered(), [3, 4]);
}

/// CSS paints a positioned box above the in-flow, non-positioned content of its context, also
/// content that comes after it in the tree.
#[gpui::test]
#[ignore = "positioned z-auto paints under later in-flow content, see stacking.rs"]
fn positioned_box_before_flow_content_paints_and_hits_above_it(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"card"}],["c",4,"div",{"className":"badge","onClick":true,"onMouseEnter":true}],
        ["c",5,"button",{"className":"cover","onClick":true,"onMouseEnter":true}],["a",3,4],["a",3,5],["a",0,3]]"#;
    let mut rig = open(cx, &batch.lines().map(str::trim).collect::<String>());
    let at = rig.centre(4);
    rig.point_and_click(at);
    assert_eq!(rig.targets("click"), [4], "{:?}", rig.sent.borrow());
    assert_eq!(rig.targets("mouseenter"), [4]);
    rig.assert_nothing_for([5]);
}
