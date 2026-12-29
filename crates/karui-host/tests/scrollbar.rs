//! The scrollbars: drawing them and using them with the mouse, on GPUI's test platform. The
//! pointer goes through GPUI, as in `hit_test.rs`. Boxes are 100 px wide and high at the window's
//! corner, so with 400 px of content a thumb is 25 px long and 1 px of it is 4 px of content.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Axis, Bounds, Hsla, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, PageKey, WindowBackend};
use karui_host::view::{EventSink, WindowView};
use karui_renderer::RendererOutput;
use karui_tree::{Cascade, StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

mod places;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r##"{"classes":{
            "auto-y":{"variant":"base","order":1,"decl":{"width":{"px":100},"height":{"px":100},"overflowY":"auto"}},
            "auto-x":{"variant":"base","order":2,"decl":{"width":{"px":100},"height":{"px":100},"overflowX":"auto"}},
            "auto":{"variant":"base","order":3,"decl":{"width":{"px":100},"height":{"px":100},"overflowX":"auto","overflowY":"auto"}},
            "scroll-y":{"variant":"base","order":4,"decl":{"width":{"px":100},"height":{"px":100},"overflowY":"scroll"}},
            "clip-x":{"variant":"base","order":5,"decl":{"overflowX":"hidden"}},
            "border-1":{"variant":"base","order":6,"decl":{"borderTopWidth":1,"borderRightWidth":1,"borderBottomWidth":1,"borderLeftWidth":1}},
            "h-20":{"variant":"base","order":7,"decl":{"height":{"px":20}}},
            "h-101":{"variant":"base","order":8,"decl":{"height":{"px":101}}},
            "h-200":{"variant":"base","order":9,"decl":{"height":{"px":200}}},
            "h-400":{"variant":"base","order":10,"decl":{"height":{"px":400}}},
            "h-1000":{"variant":"base","order":25,"decl":{"height":{"px":1000}}},
            "w-150":{"variant":"base","order":22,"decl":{"width":{"px":150}}},
            "w-400":{"variant":"base","order":20,"decl":{"width":{"px":400}}},
            "w-90":{"variant":"base","order":24,"decl":{"width":{"px":90}}},
            "w-80":{"variant":"base","order":21,"decl":{"width":{"px":80}}},
            "beside":{"variant":"base","order":26,"decl":{"position":"absolute","top":{"px":0},"left":{"px":200},"width":{"px":100},"height":{"px":100}}},
            "aside":{"variant":"base","order":27,"decl":{"position":"absolute","top":{"px":0},"left":{"px":350},"width":{"px":100},"height":{"px":100}}},
            "select-text":{"variant":"base","order":14,"decl":{"selectText":true}},
            "dialog":{"variant":"base","order":15,"decl":{"position":"fixed","zIndex":50,"top":{"px":0},"left":{"px":0},"width":{"px":300},"height":{"px":300}}},
            "low":{"variant":"base","order":16,"decl":{"width":{"px":100},"height":{"px":30},"marginTop":{"px":200}}},
            "field":{"variant":"base","order":17,"decl":{"width":{"px":100},"height":{"px":100}}},
            "clip-y":{"variant":"base","order":23,"decl":{"overflowY":"hidden"}},
            "none":{"variant":"base","order":18,"decl":{"pointerEventsNone":true}},
            "hover:bg-on":{"variant":"hover","order":19,"decl":{"background":{"color":[0,1,0,1]}}}
        },"root":{"fontSize":14,"selectText":false},
        "scrollbar":{"width":10,"height":10,"thumbInset":3,
            "thumb":{"background":{"color":{"var":"--color-line","fallback":"#ff0000ff"}},"borderRadius":999}}}"##,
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
    fn node_focus(&mut self, _: PageKey, op: NodeFocus) {
        self.focus.push(op);
    }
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
    let mut rig = Rig { view, cx, core: page, sent };
    rig.frame();
    rig.frame();
    rig
}

const LEFT: Option<MouseButton> = Some(MouseButton::Left);

impl Rig<'_> {
    fn frame(&mut self) {
        self.view.update(self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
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

    fn down(&mut self, x: f32, y: f32) {
        self.cx.simulate_mouse_move(at(x, y), None, Modifiers::none());
        self.cx.simulate_mouse_down(at(x, y), MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// A move with the left button down.
    fn drag(&mut self, x: f32, y: f32) {
        self.cx.simulate_mouse_move(at(x, y), LEFT, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn up(&mut self, x: f32, y: f32) {
        self.cx.simulate_mouse_up(at(x, y), MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.down(x, y);
        self.up(x, y);
    }

    /// A wheel step that moves the content by `dy`.
    fn wheel(&mut self, x: f32, y: f32, dy: f32) {
        self.cx.simulate_event(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(at(0.0, dy)), ..Default::default() });
        self.cx.run_until_parked();
    }

    fn wait(&mut self, ms: u64) {
        self.cx.background_executor.advance_clock(Duration::from_millis(ms));
        self.cx.run_until_parked();
    }

    /// How far the content `child` is scrolled, given where it is unscrolled.
    fn scrolled(&mut self, child: u64, axis: Axis) -> f32 {
        let origin = self.view.read_with(self.cx, |v, _| v.bounds_of(child)).expect("laid out").origin;
        -f32::from(match axis {
            Axis::Vertical => origin.y,
            Axis::Horizontal => origin.x,
        })
    }

    fn top(&mut self, child: u64) -> f32 {
        self.scrolled(child, Axis::Vertical)
    }

    fn painted(&mut self, id: u64, axis: Axis) -> Option<(Bounds<Pixels>, Hsla)> {
        self.view.read_with(self.cx, |v, _| v.scrollbar_thumb(id, axis))
    }

    /// The vertical thumb as painted: (left, top, right, bottom).
    fn thumb(&mut self, id: u64) -> Option<[f32; 4]> {
        self.painted(id, Axis::Vertical).map(|(b, _)| [b.left(), b.top(), b.right(), b.bottom()].map(f32::from))
    }

    fn draws(&mut self) -> u64 {
        self.cx.update(|window, _| window.karui_draws()).0
    }

    fn kinds(&self) -> Vec<String> {
        self.sent.borrow().iter().map(|e| e["type"].as_str().unwrap().to_owned()).collect()
    }

    /// The mouse events the page heard since the last call, as "type button target".
    fn heard(&mut self) -> Vec<String> {
        let events = self.sent.borrow_mut().split_off(0);
        let mouse = events.iter().filter(|e| e.get("button").is_some());
        mouse.map(|e| format!("{} {} {}", e["type"].as_str().unwrap(), e["button"], e["target"])).collect()
    }

    fn hovered(&mut self) -> Vec<u64> {
        let mut nodes = self.view.read_with(self.cx, |v, _| v.hovered_nodes());
        nodes.sort();
        nodes
    }

    fn scroll_tops(&self, id: u64) -> Vec<f64> {
        let sent = self.sent.borrow();
        sent.iter().filter(|e| e["type"] == "scroll" && e["target"] == id).map(|e| e["scrollTop"].as_f64().unwrap()).collect()
    }
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.6, "{a} is not {b}");
}

/// Box 3 with 400 px of content (node 4).
const BOX: &str = r#"[["c",3,"div",{"className":"auto-y","onScroll":true}],["c",4,"div",{"className":"h-400"}],["a",3,4],["a",0,3]]"#;

#[gpui::test]
fn the_thumb_drags_and_the_page_hears_scroll_events(cx: &mut TestAppContext) {
    let mut rig = open(cx, BOX);
    // 4 px wide in the middle of a 10 px track, 25 px long less the space around it.
    assert_eq!(rig.thumb(3), Some([93.0, 3.0, 97.0, 22.0]));
    rig.down(95.0, 10.0);
    near(rig.top(4), 0.0);
    rig.drag(95.0, 40.0);
    near(rig.top(4), 120.0);
    assert_eq!(rig.thumb(3), Some([93.0, 33.0, 97.0, 52.0]));
    assert_eq!(rig.scroll_tops(3), [120.0]);
    rig.drag(95.0, 25.0);
    assert_eq!(rig.scroll_tops(3), [120.0, 60.0]);
    rig.up(95.0, 25.0);
    rig.cx.simulate_mouse_move(at(95.0, 60.0), None, Modifiers::none());
    rig.cx.run_until_parked();
    near(rig.top(4), 60.0);
    // The wheel works over the scrollbar too.
    rig.wheel(95.0, 60.0, -20.0);
    near(rig.top(4), 80.0);
}

#[gpui::test]
fn a_drag_goes_on_outside_the_box_and_ends_on_release_outside_the_window(cx: &mut TestAppContext) {
    let mut rig = open(cx, BOX);
    rig.down(95.0, 10.0);
    rig.drag(500.0, 40.0);
    near(rig.top(4), 120.0);
    rig.drag(-30.0, 5000.0);
    near(rig.top(4), 300.0);
    rig.drag(-30.0, -5000.0);
    near(rig.top(4), 0.0);
    rig.up(-30.0, -50.0);
    rig.drag(95.0, 40.0);
    near(rig.top(4), 0.0);

    // A release the window never heard of: the next move has no button.
    rig.down(95.0, 10.0);
    rig.cx.simulate_mouse_move(at(95.0, 40.0), None, Modifiers::none());
    rig.drag(95.0, 50.0);
    near(rig.top(4), 0.0);
}

#[gpui::test]
fn a_click_in_the_track_moves_one_page_towards_it(cx: &mut TestAppContext) {
    let mut rig = open(cx, BOX);
    for expected in [100.0, 200.0, 300.0] {
        rig.click(95.0, 99.0);
        near(rig.top(4), expected);
    }
    for expected in [200.0, 100.0, 0.0, 0.0] {
        rig.click(95.0, 1.0);
        near(rig.top(4), expected);
    }
    // The other buttons don't scroll.
    rig.cx.simulate_mouse_down(at(95.0, 99.0), MouseButton::Right, Modifiers::none());
    rig.cx.run_until_parked();
    near(rig.top(4), 0.0);
}

#[gpui::test]
fn a_held_track_repeats_and_stops_at_the_pointer(cx: &mut TestAppContext) {
    let batch = BOX.replace("h-400", "h-1000");
    let mut rig = open(cx, &batch);
    // The thumb has its smallest length, 20 px; 100 px of content move it by 8.9.
    rig.down(95.0, 60.0);
    near(rig.top(4), 100.0);
    rig.wait(249);
    near(rig.top(4), 100.0);
    rig.wait(1);
    near(rig.top(4), 200.0);
    rig.wait(49);
    near(rig.top(4), 200.0);
    for expected in [300.0, 400.0, 500.0] {
        rig.wait(if expected == 300.0 { 1 } else { 50 });
        near(rig.top(4), expected);
    }
    // The thumb is at 44 to 64, under the pointer.
    let draws = rig.draws();
    rig.wait(1000);
    near(rig.top(4), 500.0);
    assert_eq!(rig.draws(), draws, "nothing is drawn once it is there");
    rig.up(95.0, 60.0);

    // A release ends it before it gets there.
    rig.down(95.0, 1.0);
    near(rig.top(4), 400.0);
    rig.up(95.0, 1.0);
    let draws = rig.draws();
    rig.wait(1000);
    near(rig.top(4), 400.0);
    assert_eq!(rig.draws(), draws);
}

#[gpui::test]
fn the_horizontal_one_does_the_same(cx: &mut TestAppContext) {
    let wide = r#"[["c",3,"div",{"className":"auto-x"}],["c",4,"div",{"className":"w-400 h-20"}],["a",3,4],["a",0,3]]"#;
    let mut rig = open(cx, wide);
    assert_eq!(rig.painted(3, Axis::Vertical), None);
    let (thumb, _) = rig.painted(3, Axis::Horizontal).expect("a thumb");
    assert_eq!((thumb.left(), thumb.top(), thumb.right(), thumb.bottom()), (px(3.), px(93.), px(22.), px(97.)));
    rig.down(10.0, 95.0);
    rig.drag(40.0, 300.0);
    near(rig.scrolled(4, Axis::Horizontal), 120.0);
    rig.up(40.0, 300.0);
    rig.click(99.0, 95.0);
    near(rig.scrolled(4, Axis::Horizontal), 220.0);
    rig.down(1.0, 95.0);
    near(rig.scrolled(4, Axis::Horizontal), 120.0);
    rig.wait(250);
    near(rig.scrolled(4, Axis::Horizontal), 20.0);
    rig.up(1.0, 95.0);
}

#[gpui::test]
fn the_corner_between_two_scrollbars_is_neithers(cx: &mut TestAppContext) {
    let big = r#"[["c",3,"div",{"className":"auto"}],["c",4,"div",{"className":"w-400 h-400"}],["a",3,4],["a",0,3]]"#;
    let mut rig = open(cx, big);
    rig.click(95.0, 95.0);
    near(rig.top(4), 0.0);
    near(rig.scrolled(4, Axis::Horizontal), 0.0);
    // Dragged to the end, both stop at the corner.
    rig.down(95.0, 10.0);
    rig.drag(95.0, 300.0);
    rig.up(95.0, 300.0);
    rig.down(10.0, 95.0);
    rig.drag(300.0, 95.0);
    rig.up(300.0, 95.0);
    near(rig.top(4), 310.0);
    near(rig.scrolled(4, Axis::Horizontal), 310.0);
    near(rig.thumb(3).unwrap()[3], 87.0);
    near(f32::from(rig.painted(3, Axis::Horizontal).unwrap().0.right()), 87.0);
}

#[gpui::test]
fn a_scrollbar_without_overflow_has_no_thumb(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"div",{"className":"scroll-y","onClick":true}],["c",4,"div",{"className":"h-20"}],["a",3,4],["a",0,3],
        ["c",5,"div",{"className":"auto-y"}],["c",6,"div",{"className":"h-20"}],["a",5,6],["a",0,5],
        ["c",7,"div",{"className":"auto-y border-1"}],["c",8,"div",{"className":"h-101"}],["a",7,8],["a",0,7]]"#;
    let mut rig = open(cx, batch);
    assert_eq!(rig.thumb(3), None);
    assert_eq!(rig.thumb(5), None);
    // 3 px of overflow: a thumb nearly as long as the 98 px inside the borders.
    let [left, top, right, bottom] = rig.thumb(7).expect("a thumb");
    assert_eq!([left, top, right], [92.0, 204.0, 96.0]);
    assert!((290.0..296.0).contains(&bottom), "{bottom}");
    // The empty track is still the scrollbar's.
    rig.click(95.0, 50.0);
    assert!(!rig.kinds().contains(&"click".to_owned()), "{:?}", rig.kinds());
    rig.click(50.0, 50.0);
    assert!(rig.kinds().contains(&"click".to_owned()));
}

#[gpui::test]
fn the_scrollbar_takes_no_focus_selects_no_text_and_passes_no_click(cx: &mut TestAppContext) {
    // Button 5 is 150 px wide and so goes on under the scrollbar; the box's text can be selected.
    let batch = r#"[
        ["c",3,"div",{"className":"auto-y clip-x select-text hover:bg-on","onClick":true,"onFocus":true}],
        ["c",4,"div",{"className":"h-400"}],["t",9,"some words to select"],["a",4,9],
        ["c",5,"button",{"className":"w-150 h-200 hover:bg-on","onClick":true,"onMouseDown":true,"onMouseEnter":true,"onFocus":true}],
        ["a",3,5],["a",3,4],["a",0,3],
        ["c",7,"textarea",{"className":"low","autoFocus":true}],["a",0,7]]"#;
    let mut rig = open(cx, batch);
    let focused = |rig: &mut Rig| {
        let view = rig.view.clone();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    assert_eq!(focused(&mut rig), Some(7));
    rig.sent.borrow_mut().clear();
    rig.down(95.0, 5.0);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.hovered_nodes()), [3], "the box is hovered, the button isn't");
    rig.drag(50.0, 60.0);
    rig.up(50.0, 60.0);
    rig.click(95.0, 99.0);
    rig.click(95.0, 99.0);
    assert_eq!(rig.heard(), ["mousedown 0 3", "mouseup 0 3"].repeat(3));
    assert_eq!(focused(&mut rig), Some(7));
    // The content itself still takes all of it.
    rig.click(50.0, 80.0);
    assert!(rig.kinds().contains(&"click".to_owned()), "{:?}", rig.kinds());
}

/// Box 3 (a thumb) and box 5 (an empty track, from y = 100), their content (4 and 6) wider than
/// they are, and 7 beside them.
const HOVER: &str = r#"[
    ["c",3,"div",{"className":"auto-y clip-x hover:bg-on","onMouseEnter":true,"onMouseLeave":true}],
    ["c",4,"button",{"className":"w-150 h-1000 hover:bg-on","onClick":true,"onMouseEnter":true,"onMouseLeave":true}],["a",3,4],["a",0,3],
    ["c",5,"div",{"className":"scroll-y clip-x hover:bg-on","onClick":true,"onMouseEnter":true,"onMouseLeave":true}],
    ["c",6,"button",{"className":"w-150 h-20 hover:bg-on","onMouseEnter":true,"onMouseLeave":true}],["a",5,6],["a",0,5],
    ["c",7,"div",{"className":"beside hover:bg-on","onMouseEnter":true,"onMouseLeave":true}],["a",0,7]]"#;

#[gpui::test]
fn only_the_scrolling_box_is_hovered_while_its_scrollbar_is_held(cx: &mut TestAppContext) {
    let mut rig = open(cx, HOVER);
    // The thumb, the track and an empty track: (where to press, the box, its content).
    for (y, node, content) in [(10.0, 3, 4), (95.0, 3, 4), (150.0, 5, 6)] {
        rig.batch(r#"[["p",3,{"__scrollTop":0},[]]]"#);
        rig.down(95.0, y);
        rig.sent.borrow_mut().clear();
        // Over the content, which stays under the pointer however far it scrolls, and beside the box.
        let inside = if node == 3 { 40.0 } else { 110.0 };
        for (x, y) in [(50.0, inside), (50.0, inside + 5.0), (250.0, 50.0), (50.0, inside)] {
            rig.drag(x, y);
            rig.frame();
            assert_eq!(rig.hovered(), [node], "at {x}, {y}");
            assert_eq!(rig.heard(), Vec::<String>::new(), "at {x}, {y}");
        }
        rig.up(50.0, inside);
        assert_eq!(rig.hovered(), [node, content], "hovered again without a move");
        assert_eq!(rig.heard(), [format!("mouseup 0 {node}"), format!("mouseenter 0 {content}")]);
        rig.cx.simulate_mouse_move(at(250.0, 250.0), None, Modifiers::none());
        rig.cx.run_until_parked();
        assert_eq!(rig.hovered(), Vec::<u64>::new());
    }
    // A release the window never heard of.
    rig.down(95.0, 150.0);
    rig.cx.simulate_mouse_move(at(250.0, 50.0), None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.hovered(), [7]);
}

/// What Electron 44 sends for the same presses.
#[gpui::test]
fn the_page_hears_a_press_on_the_scrollbar_as_the_boxs_own(cx: &mut TestAppContext) {
    let mut rig = open(cx, HOVER);
    for (y, node, content) in [(10.0, 3, 4), (95.0, 3, 4), (150.0, 5, 6)] {
        let inside = if node == 3 { 40.0 } else { 110.0 };
        // Released on the bar, over the content and beside the box. The left button holds the bar,
        // so its release is the box's; the right one's is for what is under the pointer.
        for (to, under) in [(at(95.0, y), node), (at(50.0, inside), content), (at(250.0, 50.0), 7)] {
            for (button, press) in [
                (MouseButton::Left, vec![format!("mousedown 0 {node}"), format!("mouseup 0 {node}")]),
                (MouseButton::Right, vec![
                    format!("mousedown 2 {node}"),
                    format!("contextmenu 2 {node}"),
                    format!("mouseup 2 {under}"),
                ]),
            ] {
                rig.batch(r#"[["p",3,{"__scrollTop":0},[]]]"#);
                rig.cx.simulate_mouse_move(at(95.0, y), None, Modifiers::none());
                rig.cx.simulate_mouse_down(at(95.0, y), button, Modifiers::none());
                rig.cx.simulate_mouse_move(to, Some(button), Modifiers::none());
                rig.cx.simulate_mouse_up(to, button, Modifiers::none());
                rig.cx.run_until_parked();
                let heard: Vec<_> = rig.heard().into_iter().filter(|e| !e.starts_with("mouseenter") && !e.starts_with("mouseleave")).collect();
                assert_eq!(heard, press, "{button:?} at {y}, released at {to:?}");
            }
        }
    }
}

#[gpui::test]
fn a_held_track_goes_on_when_the_pointer_moves_further(cx: &mut TestAppContext) {
    let batch = BOX.replace("h-400", "h-1000");
    let mut rig = open(cx, &batch);
    rig.down(95.0, 40.0);
    rig.wait(1000);
    // The thumb is at 26.7 to 46.7, under the pointer.
    near(rig.top(4), 300.0);
    // On the thumb, and before it: nothing.
    for y in [45.0, 5.0] {
        rig.drag(95.0, y);
        let draws = rig.draws();
        rig.wait(1000);
        near(rig.top(4), 300.0);
        assert_eq!(rig.draws(), draws);
    }
    // Past it again: at the pace of the repeat, however often the pointer moves.
    rig.drag(95.0, 80.0);
    near(rig.top(4), 300.0);
    rig.wait(49);
    rig.drag(95.0, 81.0);
    near(rig.top(4), 300.0);
    rig.wait(1);
    near(rig.top(4), 400.0);
    rig.wait(1000);
    near(rig.top(4), 700.0);
    // At the end there is nowhere to go.
    rig.drag(95.0, 500.0);
    rig.wait(1000);
    near(rig.top(4), 900.0);
    rig.up(95.0, 500.0);
    rig.drag(95.0, 5.0);
    rig.wait(1000);
    near(rig.top(4), 900.0);
}

#[gpui::test]
fn the_scrollbar_of_a_box_that_takes_no_pointer_does_nothing(cx: &mut TestAppContext) {
    let mut rig = open(cx, &BOX.replace("auto-y", "auto-y none"));
    rig.click(95.0, 99.0);
    near(rig.top(4), 0.0);
}

#[gpui::test]
fn a_box_inside_another_moves_alone(cx: &mut TestAppContext) {
    // Box 5 (80 px wide, 400 px of content) at the top of box 3, which has 100 + 400 px.
    let batch = r#"[
        ["c",3,"div",{"className":"auto-y","onScroll":true}],["c",5,"div",{"className":"auto-y w-80","onScroll":true}],
        ["c",6,"div",{"className":"h-400"}],["c",4,"div",{"className":"h-400"}],
        ["a",5,6],["a",3,5],["a",3,4],["a",0,3]]"#;
    let mut rig = open(cx, batch);
    rig.down(75.0, 10.0);
    rig.drag(75.0, 40.0);
    rig.up(75.0, 40.0);
    near(rig.top(6), 120.0);
    near(rig.top(5), 0.0);
    assert_eq!((rig.scroll_tops(3).len(), rig.scroll_tops(5).len()), (0, 1));
    // The outer one takes the inner one with it, which stays where it was.
    rig.click(95.0, 99.0);
    near(rig.top(5), 100.0);
    near(rig.top(6), 220.0);
    assert_eq!((rig.scroll_tops(3).len(), rig.scroll_tops(5).len()), (1, 1));
}

#[gpui::test]
fn content_that_grows_or_shrinks_during_a_drag_keeps_the_thumb_in_the_track(cx: &mut TestAppContext) {
    let mut rig = open(cx, BOX);
    rig.down(95.0, 20.0);
    rig.drag(95.0, 90.0);
    for class in ["h-1000", "h-200", "h-400", "h-1000"] {
        rig.batch(&format!(r#"[["p",4,{{"className":"{class}"}},[]]]"#));
        for y in [90.0, 99.0, 0.0, 60.0] {
            rig.drag(95.0, y);
            let [_, top, _, bottom] = rig.thumb(3).expect("a thumb");
            assert!(top >= 3.0 && bottom <= 97.0 && bottom - top >= 13.9, "{class} at {y}: {top} to {bottom}");
        }
        rig.drag(95.0, 130.0);
        let end = class[2..].parse::<f32>().unwrap() - 100.0;
        near(rig.top(4), end);
    }
    // No overflow at all for a while.
    rig.batch(r#"[["p",4,{"className":"h-20"},[]]]"#);
    rig.drag(95.0, 50.0);
    assert_eq!(rig.thumb(3), None);
    near(rig.top(4), 0.0);
    rig.batch(r#"[["p",4,{"className":"h-400"},[]]]"#);
    rig.drag(95.0, 99.0);
    near(rig.top(4), 300.0);
    // Let go while there is no scrollbar: it is still the box's.
    rig.batch(r#"[["p",4,{"className":"h-20"},[]]]"#);
    rig.sent.borrow_mut().clear();
    rig.up(500.0, 500.0);
    assert_eq!(rig.heard(), ["mouseup 0 3"]);
}

#[gpui::test]
fn a_box_removed_during_a_drag_ends_it(cx: &mut TestAppContext) {
    let moves = BOX.replace(r#"["a",0,3]]"#, r#"["c",7,"div",{"className":"low","onMouseMove":true}],["a",0,3],["a",0,7]]"#);
    let mut rig = open(cx, &moves);
    rig.down(95.0, 10.0);
    rig.drag(95.0, 40.0);
    near(rig.top(4), 120.0);
    rig.sent.borrow_mut().clear();
    rig.batch(r#"[["r",0,3]]"#);
    let y = f32::from(rig.view.read_with(rig.cx, |v, _| v.bounds_of(7)).unwrap().center().y);
    rig.drag(50.0, y);
    assert!(rig.kinds().contains(&"mousemove".to_owned()), "the page hears the pointer again: {:?}", rig.kinds());
    // Back while the button is still down, it isn't held.
    rig.batch(r#"[["c",13,"div",{"className":"auto-y"}],["c",14,"div",{"className":"h-400"}],["a",13,14],["i",0,13,7]]"#);
    rig.drag(95.0, 40.0);
    near(rig.top(14), 0.0);
    rig.up(95.0, 40.0);

    // A held track ends too: nothing runs on.
    rig.down(95.0, 99.0);
    rig.batch(r#"[["r",0,13]]"#);
    rig.frame();
    let draws = rig.draws();
    rig.wait(1000);
    assert_eq!(rig.draws(), draws);
}

#[gpui::test]
fn a_box_in_a_dialog_has_one(cx: &mut TestAppContext) {
    // 9 is on the page beside the dialog.
    let dialog = BOX.replace("h-400", "h-400 hover:bg-on").replace("auto-y", "auto-y hover:bg-on").replace(
        r#"["a",0,3]]"#,
        r#"["c",9,"div",{"className":"aside hover:bg-on"}],["a",0,9],["c",2,"div",{"className":"dialog hover:bg-on"}],["a",2,3],["a",0,2]]"#,
    );
    let mut rig = open(cx, &dialog);
    assert_eq!(rig.thumb(3), Some([93.0, 3.0, 97.0, 22.0]));
    rig.down(95.0, 10.0);
    for x in [50.0, 400.0] {
        rig.drag(x, 40.0);
        rig.frame();
        assert_eq!(rig.hovered(), [2, 3], "at {x}");
    }
    near(rig.top(4), 120.0);
    assert_eq!(rig.thumb(3), Some([93.0, 33.0, 97.0, 52.0]));
    rig.up(400.0, 40.0);
    assert_eq!(rig.hovered(), [9]);
    rig.click(95.0, 99.0);
    near(rig.top(4), 220.0);
}

/// A box in a list item. When the list scrolls, GPUI draws the item from its cache in its new
/// place, and its listeners are those of the old one.
#[gpui::test]
fn a_box_in_a_cached_piece_that_moved_is_used_where_it_is(cx: &mut TestAppContext) {
    let mut ops = String::from(r#"["c",3,"div",{"className":"auto-y w-400 h-1000"}]"#);
    for i in 0..30 {
        let (item, inner, content) = (100 + i, 200 + i, 300 + i);
        ops += &format!(
            r#",["c",{item},"div",{{"className":"h-200"}}],["c",{inner},"div",{{"className":"auto-y"}}],["c",{content},"div",{{"className":"h-400 hover:bg-on"}}],
                ["a",{inner},{content}],["a",{item},{inner}],["a",3,{item}]"#
        );
    }
    let mut rig = open(cx, &format!(r#"[{ops},["a",0,3]]"#));
    for _ in 0..5 {
        rig.frame();
    }
    let renders = |rig: &mut Rig| rig.view.read_with(rig.cx, |v, _| v.piece_renders(103));
    let before = renders(&mut rig);
    assert!(before > 0, "the items are pieces");
    rig.wheel(300.0, 50.0, -100.0);
    rig.frame();
    let top = f32::from(rig.view.read_with(rig.cx, |v, _| v.bounds_of(203)).unwrap().top());
    near(top, 500.0);
    rig.cx.simulate_mouse_move(at(95.0, top + 10.0), None, Modifiers::none());
    assert_eq!(renders(&mut rig), before, "the item was moved, not built again");
    rig.down(95.0, top + 10.0);
    rig.drag(95.0, top + 40.0);
    near(rig.top(303), 120.0 - top);
    // Over the next item, another cached piece.
    rig.drag(50.0, top + 220.0);
    rig.frame();
    assert_eq!(rig.hovered(), Vec::<u64>::new());
    rig.up(50.0, top + 220.0);
    assert_eq!(rig.hovered(), [304]);
}

#[gpui::test]
fn a_textarea_and_a_select_list_have_one(cx: &mut TestAppContext) {
    let lines = vec!["words"; 40].join("\\n");
    let mut ops = format!(r#"["c",3,"textarea",{{"className":"field","value":"{lines}"}}],["a",0,3],["c",5,"select",{{"className":"low","onChange":true}}]"#);
    for i in 0..40 {
        ops += &format!(r#",["c",{0},"option",{{"value":"{i}"}}],["t",{1},"option {i}"],["a",{0},{1}],["a",5,{0}]"#, 100 + i, 200 + i);
    }
    let mut rig = open(cx, &format!(r#"[{ops},["a",0,5]]"#));
    let scroll_top = |rig: &mut Rig| rig.view.read_with(rig.cx, |v, cx| f32::from(v.input_field(3).unwrap().read(cx).scroll_top()));

    let [left, top, right, bottom] = rig.thumb(3).expect("the textarea's thumb");
    assert_eq!([left, top, right], [93.0, 3.0, 97.0]);
    assert!(bottom < 50.0, "{bottom}");
    let caret = rig.view.read_with(rig.cx, |v, cx| v.input_caret(3, cx));
    rig.sent.borrow_mut().clear();
    rig.click(95.0, 99.0);
    near(scroll_top(&mut rig), 100.0);
    assert_eq!(rig.heard(), ["mousedown 0 3", "mouseup 0 3"]);
    let grab = middle(rig.thumb(3));
    rig.down(95.0, grab);
    rig.drag(95.0, 500.0);
    rig.up(95.0, 500.0);
    let end = scroll_top(&mut rig);
    assert!(end > 400.0, "{end}");
    near(rig.thumb(3).unwrap()[3], 97.0);
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_caret(3, cx)), caret, "the caret stays");
    // The wheel, over the text and over the scrollbar.
    for (x, expected) in [(50.0, end - 20.0), (95.0, end - 40.0)] {
        rig.wheel(x, 50.0, 20.0);
        near(scroll_top(&mut rig), expected);
    }

    let select = rig.view.read_with(rig.cx, |v, _| v.bounds_of(5)).unwrap().center();
    rig.click(select.x.into(), select.y.into());
    rig.frame();
    let popup = rig.view.read_with(rig.cx, |v, _| v.select_popup_bounds()).expect("the list is open");
    let [left, top, right, _] = rig.thumb(5).expect("the list's thumb");
    let inside = f32::from(popup.right()) - 1.0;
    assert_eq!([left, right], [inside - 7.0, inside - 3.0]);
    let first = rig.view.read_with(rig.cx, |v, _| v.select_option_center(0)).unwrap().y;
    rig.sent.borrow_mut().clear();
    rig.down(left + 2.0, top + 5.0);
    rig.drag(left + 2.0, top + 35.0);
    rig.up(left + 2.0, top + 35.0);
    assert_eq!(rig.heard(), Vec::<String>::new(), "the list is not the page's");
    assert!(rig.view.read_with(rig.cx, |v, _| v.select_is_open(5)), "the list stays open");
    let now = rig.view.read_with(rig.cx, |v, _| v.select_option_center(0)).unwrap().y;
    assert!(now < first - px(50.), "{first} to {now}");
    assert!(!rig.kinds().contains(&"change".to_owned()), "nothing is chosen");
}

fn middle(thumb: Option<[f32; 4]>) -> f32 {
    let [_, top, _, bottom] = thumb.expect("a thumb");
    (top + bottom) / 2.0
}

/// As in Chromium, a textarea's text wraps beside its scrollbar, which takes no space it doesn't
/// need.
#[gpui::test]
fn a_textarea_wraps_its_text_beside_the_scrollbar(cx: &mut TestAppContext) {
    // Long texts overflow, `few` fits. A field that clips has no scrollbar at any length.
    let (long, few) = ("a".repeat(1000), "a".repeat(43));
    let fields = [
        (3, "field", &long), (4, "field w-90 clip-y", &long), (5, "field clip-y", &long),
        (6, "field", &few), (7, "field clip-y", &few), (8, "field scroll-y", &few), (9, "field w-90 clip-y", &few),
    ];
    let ops: Vec<String> = fields
        .iter()
        .map(|(id, class, text)| format!(r#"["c",{id},"textarea",{{"className":"{class}","value":"{text}"}}],["a",0,{id}]"#))
        .collect();
    let mut rig = open(cx, &format!("[{}]", ops.join(",")));
    let [long_beside, long_90, long_100, few_auto, few_100, few_beside, few_90] =
        [3, 4, 5, 6, 7, 8, 9].map(|id| rig.view.read_with(rig.cx, |v, cx| v.input_field(id).unwrap().read(cx).content_height()));
    assert!(long_100 < long_90 && few_100 < few_90, "the widths wrap differently: {long_100} {long_90}, {few_100} {few_90}");
    assert_eq!(long_beside, long_90);
    assert_eq!(few_auto, few_100);
    assert_eq!(few_beside, few_90, "`scroll` always takes the space");
    let thumbs = [3, 4, 5, 6, 7, 8, 9].map(|id| rig.thumb(id).is_some());
    // Beside a scrollbar that is always there `few` takes a line more, and overflows.
    assert_eq!(thumbs, [true, false, false, false, false, true, false]);
}

#[gpui::test]
fn the_thumb_follows_a_theme_change(cx: &mut TestAppContext) {
    let mut rig = open(cx, BOX);
    let red: Hsla = gpui::rgb(0xff0000).into();
    let blue: Hsla = gpui::rgb(0x0000ff).into();
    assert_eq!(rig.painted(3, Axis::Vertical).unwrap().1, red);
    rig.batch(r##"[["v","--color-line","#0000ff"]]"##);
    assert_eq!(rig.painted(3, Axis::Vertical).unwrap().1, blue);
}

#[gpui::test]
fn the_page_hears_a_scrollbar_in_a_raised_box(cx: &mut TestAppContext) {
    for (place, put) in places::places(3) {
        let mut rig = open(cx, &BOX.replace(r#"["a",0,3]"#, &put));
        rig.frame();
        let origin = rig.view.read_with(rig.cx, |v, _| v.bounds_of(3)).unwrap().origin;
        let (x, y) = (f32::from(origin.x), f32::from(origin.y));
        rig.down(x + 95.0, y + 10.0);
        rig.drag(x + 95.0, y + 40.0);
        assert_eq!(rig.scroll_tops(3), [120.0], "{place}: a drag");
        rig.drag(x + 95.0, y + 25.0);
        rig.up(x + 95.0, y + 25.0);
        rig.frame();
        assert_eq!(rig.scroll_tops(3), [120.0, 60.0], "{place}: once a move");
        rig.click(x + 95.0, y + 95.0);
        assert_eq!(rig.scroll_tops(3), [120.0, 60.0, 160.0], "{place}: a page");
        let store = rig.core.borrow().layout_store(1).unwrap();
        let l = store.read(3, 0, Duration::ZERO).unwrap();
        assert_eq!((l.scroll_top, l.scroll_height, l.client_width, l.client_height), (160.0, 400.0, 90.0, 100.0), "{place}");
    }
}
