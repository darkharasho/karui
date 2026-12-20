//! Pointer, key and focus events, hover styles and the text field, on GPUI's test platform.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
use karui_renderer::RendererOutput;
use karui_host::text_input;
use karui_host::view::{EventSink, WindowView};
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":120},"height":{"px":40}}},
            "bg-panel":{"variant":"base","order":2,"decl":{"background":{"color":[0,0,1,1]}}},
            "hover:bg-raised":{"variant":"hover","order":3,"decl":{"background":{"color":[1,0,0,1]}}},
            "none":{"variant":"base","order":4,"decl":{"pointerEventsNone":true}},
            "abs":{"variant":"base","order":7,"decl":{"position":"absolute","top":{"px":0},"left":{"px":0}}},
            "auto":{"variant":"base","order":5,"decl":{"pointerEventsNone":false}},
            "focus:border":{"variant":"focus","order":6,"decl":{"borderColor":[1,1,0,1]}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

struct Rig {
    sent: Rc<RefCell<Vec<Value>>>,
    core: Rc<RefCell<HostCore>>,
}

#[derive(Default)]
struct NoWindows(Vec<NodeFocus>);

impl WindowBackend for NoWindows {
    fn node_focus(&mut self, _: u32, op: NodeFocus) {
        self.0.push(op);
    }
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32) {}
    fn quit(&mut self, _: i32) {}
}

impl Rig {
    /// The page sends a batch (what a commit after an event looks like); the focus and value
    /// requests in it go to the view, as the real backend does.
    fn batch(&self, json: &str) -> Vec<NodeFocus> {
        let mut backend = NoWindows::default();
        self.core.borrow_mut().on_renderer_output(1, RendererOutput::Batch(json.into()), &mut backend);
        backend.0
    }
}

impl Rig {
    fn events(&self, kind: &str) -> Vec<Value> {
        self.sent.borrow().iter().filter(|e| e["type"] == kind).cloned().collect()
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    batch: &str,
) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext, Rig) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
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
    cx.update(text_input::bind_keys);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1).with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    // The test platform has no frame loop: draw again so deferred work (autoFocus) lands.
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    (view, cx, Rig { sent, core: page })
}

#[gpui::test]
fn click_on_node_sends_click_json(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box bg-panel","onClick":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let bounds = view.read_with(cx, |v, _| v.bounds_of(3)).expect("node 3 laid out");
    cx.simulate_click(bounds.center(), Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    let click = &clicks[0];
    assert_eq!(click["target"], 3);
    assert_eq!(click["button"], 0);
    assert_eq!(click["ctrlKey"], false);
    let x = click["clientX"].as_f64().unwrap() as f32;
    assert!((x - f32::from(bounds.center().x)).abs() < 0.5);
    // The press and release are reported too, to the same node.
    assert_eq!(rig.events("mousedown")[0]["target"], 3);
    assert_eq!(rig.events("mouseup")[0]["target"], 3);
}

#[gpui::test]
fn only_the_topmost_node_gets_the_pointer_event(cx: &mut TestAppContext) {
    // Node 4 sits in node 3: one mousedown, for 4; and the click is for 4 too (the page bubbles
    // it to node 3's handler).
    let batch = r#"[["c",4,"div",{"className":"box"}],["c",3,"div",{"className":"box","onClick":true}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let bounds = view.read_with(cx, |v, _| v.bounds_of(4)).expect("node 4 laid out");
    cx.simulate_click(bounds.center(), Modifiers::none());
    let down = rig.events("mousedown");
    assert_eq!(down.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(down[0]["target"], 4);
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1);
    assert_eq!(clicks[0]["target"], 4);
}

#[gpui::test]
fn click_inside_a_modal_is_not_a_backdrop_click(cx: &mut TestAppContext) {
    // HML's Modal closes when `e.target === e.currentTarget`: the backdrop (3, onClick) must see
    // the inner dialog node (4) as the target of a click on the dialog, and itself for its own.
    let batch = r#"[["c",4,"div",{"className":"box"}],["c",3,"div",{"className":"box abs","onClick":true}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let inner = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(inner, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 4);
}

#[gpui::test]
fn a_disabled_node_takes_the_click_from_its_clickable_parent(cx: &mut TestAppContext) {
    let batch = r#"[["c",4,"button",{"className":"box","disabled":true}],["c",3,"div",{"className":"box","onClick":true}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    assert!(rig.events("click").is_empty(), "{:?}", rig.sent.borrow());
    assert!(rig.events("mousedown").is_empty());
}

#[gpui::test]
fn right_button_sends_contextmenu(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    let menu = rig.events("contextmenu");
    assert_eq!(menu.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(menu[0]["target"], 3);
    assert_eq!(menu[0]["button"], 2);
}

#[gpui::test]
fn pointer_events_none_passes_the_pointer_through(cx: &mut TestAppContext) {
    // Node 4 (pointer-events: none, onClick) lies over node 3 at the same place: 3 gets the click.
    let batch = r#"[["c",3,"div",{"className":"box","onClick":true}],
        ["c",4,"div",{"className":"box abs none","onClick":true}],
        ["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 3);
}

#[gpui::test]
fn pointer_events_auto_child_of_a_none_parent_is_hit(cx: &mut TestAppContext) {
    // As HML's toast list: a none container over node 3, with an auto child (5).
    let batch = r#"[["c",3,"div",{"className":"box","onClick":true}],
        ["c",5,"div",{"className":"box auto","onClick":true}],
        ["c",4,"div",{"className":"box abs none"}],
        ["a",4,5],["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(5)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 5);
}

#[gpui::test]
fn hover_style_applies(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box bg-panel hover:bg-raised"}],["a",0,3]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(gpui::point(gpui::px(600.), gpui::px(500.)), None, Modifiers::none());
    cx.run_until_parked();
    assert!(!view.read_with(cx, |v, _| v.is_hovered(3)));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.is_hovered(3)), "the pointer is over node 3");
    let hover = view.read_with(cx, |v, _| v.hover_background(3)).expect("a hover refinement was built");
    assert_eq!(hover, gpui::Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }.into());
}

#[gpui::test]
fn typing_in_an_input_sends_input_and_key_events(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box bg-panel focus:border","value":"","placeholder":"Search games","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    assert_eq!(rig.events("focus").len(), 1, "autoFocus focuses on mount: {:?}", rig.sent.borrow());
    assert_eq!(rig.events("focus")[0]["target"], 3);
    cx.simulate_input("le");
    let inputs = rig.events("input");
    assert_eq!(inputs.last().expect("an input event")["value"], "le", "{:?}", rig.sent.borrow());
    assert_eq!(inputs.last().unwrap()["target"], 3);
    let keys = rig.events("keydown");
    assert_eq!(keys.iter().map(|k| k["key"].as_str().unwrap()).collect::<Vec<_>>(), ["l", "e"]);
    assert!(keys.iter().all(|k| k["target"] == 3), "keys go to the focused node");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("le"));

    // Backspace is a keybinding of the field; the page still hears the key.
    cx.simulate_keystrokes("backspace");
    assert_eq!(rig.events("keydown").last().unwrap()["key"], "Backspace");
    assert_eq!(rig.events("input").last().unwrap()["value"], "l");
}

#[gpui::test]
fn keys_without_focus_go_to_the_window(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    cx.simulate_keystrokes("ctrl-f");
    let keys = rig.events("keydown");
    assert_eq!(keys.len(), 1, "{:?}", rig.sent.borrow());
    assert!(keys[0]["target"].is_null());
    assert_eq!(keys[0]["key"], "f");
    assert_eq!(keys[0]["ctrlKey"], true);
}

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn input_follows_the_value_prop_but_not_its_own_echo(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let text = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |v, cx| v.input_text(3, cx)).unwrap()
    };
    cx.simulate_input("le");
    // The page answers the first keystroke late; the field is already ahead and must not step back.
    rig.batch(r#"[["p",3,{"value":"l"},[]]]"#);
    redraw(cx);
    assert_eq!(text(&view, cx), "le");
    rig.batch(r#"[["p",3,{"value":"le"},[]]]"#);
    redraw(cx);
    assert_eq!(text(&view, cx), "le");
    // A value the user never typed (the page cleared it) replaces the text.
    rig.batch(r#"[["p",3,{"value":"zz"},[]]]"#);
    redraw(cx);
    assert_eq!(text(&view, cx), "zz");
}

#[gpui::test]
fn focus_request_for_a_missing_node_is_ignored(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.update(|window, app| {
        view.update(app, |view, cx| {
            view.node_focus(karui_host::commands::NodeFocus::Blur(99), window, cx);
            view.node_focus(karui_host::commands::NodeFocus::Select(99), window, cx);
        })
    });
    cx.run_until_parked();
    assert!(rig.sent.borrow().is_empty());
    // A node that exists takes focus, and the page hears about it.
    cx.update(|window, app| {
        view.update(app, |view, cx| view.node_focus(karui_host::commands::NodeFocus::Focus(3), window, cx))
    });
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    assert_eq!(rig.events("focus")[0]["target"], 3);
}

#[gpui::test]
fn a_rejected_input_is_put_back(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"value":"ab","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("c");
    let text = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.input_text(3, cx)).unwrap();
    assert_eq!(text(&view, cx), "abc");
    // The page's handler refused (a length limit): it sends the restore pseudo-op, no `value` prop.
    for op in rig.batch(r#"[["p",3,{"__restoreValue":"ab"},[]]]"#) {
        cx.update(|window, app| view.update(app, |view, cx| view.node_focus(op, window, cx)));
    }
    redraw(cx);
    assert_eq!(text(&view, cx), "ab");
    // And a later echo of "abc" must not bring the rejected text back.
    rig.batch(r#"[["p",3,{"value":"ab"},[]]]"#);
    redraw(cx);
    assert_eq!(text(&view, cx), "ab");
}
