//! Pointer, key and focus events, hover styles and the text field, on GPUI's test platform.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext as _, ClipboardItem, Modifiers, TestAppContext, VisualTestContext};
use karui_electron::{EditCommand, UiCommand, WindowOp};
use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
use karui_renderer::RendererOutput;
use karui_host::text_input;
use karui_host::view::{EventSink, WindowView};
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

mod places;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":120},"height":{"px":40}}},
            "bg-panel":{"variant":"base","order":2,"decl":{"background":{"color":[0,0,1,1]}}},
            "hover:bg-raised":{"variant":"hover","order":3,"decl":{"background":{"color":[1,0,0,1]}}},
            "none":{"variant":"base","order":4,"decl":{"pointerEventsNone":true}},
            "abs":{"variant":"base","order":7,"decl":{"position":"absolute","top":{"px":0},"left":{"px":0}}},
            "auto":{"variant":"base","order":5,"decl":{"pointerEventsNone":false}},
            "scroller":{"variant":"base","order":8,"decl":{"width":{"px":100},"height":{"px":100},"overflowY":"scroll"}},
            "tall":{"variant":"base","order":9,"decl":{"width":{"px":80},"height":{"px":1000}}},
            "big":{"variant":"base","order":30,"decl":{"fontSize":22}},
            "[&[open]]:bg-open":{"variant":"open","order":31,"decl":{"background":{"color":[0,1,0,1]}}},
            "[[open]>&]:bg-open":{"variant":"parent-open","order":32,"decl":{"background":{"color":[1,0,1,1]}}},
            "dis":{"variant":"disabled","order":10,"decl":{"width":{"px":77}}},
            "focus:border":{"variant":"focus","order":6,"decl":{"borderColor":[1,1,0,1]}},
            "bar":{"variant":"base","order":40,"decl":{"position":"relative","zIndex":60,"height":{"px":40}}},
            "menu":{"variant":"base","order":41,"decl":{"position":"absolute","zIndex":20,"top":{"px":30},"left":{"px":0},"width":{"px":120},"height":{"px":80}}},
            "badge":{"variant":"base","order":42,"decl":{"position":"absolute","top":{"px":50},"left":{"px":0},"width":{"px":120},"height":{"px":40}}},
            "backdrop":{"variant":"base","order":43,"decl":{"position":"fixed","zIndex":55,"top":{"px":0},"left":{"px":0},"right":{"px":0},"bottom":{"px":0}}},
            "hidden":{"variant":"base","order":44,"decl":{"display":"none"}},
            "spacer":{"variant":"base","order":45,"decl":{"width":{"px":120},"height":{"px":200}}},
            "invisible":{"variant":"base","order":46,"decl":{"visibilityHidden":true}},
            "focus-visible:wide":{"variant":"focus-visible","order":47,"decl":{"width":{"px":200}}},
            "item":{"variant":"base","order":48,"decl":{"width":{"px":40},"height":{"px":40},"flexShrink":0}},
            "gap-200":{"variant":"base","order":49,"decl":{"width":{"px":200},"height":{"px":200},"flexShrink":0}},
            "gap-60":{"variant":"base","order":50,"decl":{"width":{"px":60},"height":{"px":60},"flexShrink":0}},
            "scroller-x":{"variant":"base","order":51,"decl":{"display":"flex","width":{"px":100},"height":{"px":100},"overflowX":"scroll"}},
            "bordered":{"variant":"base","order":52,"decl":{"borderTopWidth":10,"borderRightWidth":10,"borderBottomWidth":10,"borderLeftWidth":10}},
            "fades":{"variant":"base","order":53,"decl":{"transition":{"props":["backgroundColor"],"ms":150,"ease":"linear"}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

struct Rig {
    /// The store's `scroll_top` for the target of each `scroll` event, read as the event was sent.
    store_at_send: Rc<RefCell<Vec<f32>>>,
    /// Whether node 5 (a details' body in the tests) is laid out in the store as each `toggle` is sent.
    body_visible: Rc<RefCell<Vec<bool>>>,
    sent: Rc<RefCell<Vec<Value>>>,
    core: Rc<RefCell<HostCore>>,
}

#[derive(Default)]
struct NoWindows(Vec<NodeFocus>, Vec<(u32, EditCommand)>, Vec<u64>);

impl WindowBackend for NoWindows {
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: NodeFocus) {
        self.0.push(op);
    }
    fn edit(&mut self, wc: u32, command: EditCommand) {
        self.1.push((wc, command));
    }
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, touched: &[u64], _: karui_tree::Cascade) {
        self.2.extend(touched);
    }
    fn quit(&mut self, _: i32) {}
}

impl Rig {
    /// The page sends a batch (what a commit after an event looks like); the focus and value
    /// requests in it go to the view, as the real backend does.
    fn batch(&self, json: &str) -> Vec<NodeFocus> {
        let mut backend = NoWindows::default();
        self.core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut backend);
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
    let store = core.layout_store(1).expect("page has a layout store");
    let core = Rc::new(RefCell::new(core));
    let page = core.clone();
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let store_at_send: Rc<RefCell<Vec<f32>>> = Rc::default();
    let body_visible: Rc<RefCell<Vec<bool>>> = Rc::default();
    let sink: EventSink = {
        let (sent, seen, body) = (sent.clone(), store_at_send.clone(), body_visible.clone());
        Rc::new(move |json| {
            let event: Value = serde_json::from_str(&json).unwrap();
            if event["type"] == "scroll" {
                let at = store.read(event["target"].as_u64().unwrap(), 0, std::time::Duration::ZERO);
                seen.borrow_mut().push(at.map_or(f32::NAN, |l| l.scroll_top));
            }
            if event["type"] == "toggle" {
                let at = store.read(5, 0, std::time::Duration::ZERO);
                body.borrow_mut().push(at.is_some_and(|l| l.visible));
            }
            sent.borrow_mut().push(event);
        })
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
    (view, cx, Rig { sent, core: page, store_at_send, body_visible })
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

#[gpui::test]
fn mousedown_reaches_document_without_onmousedown(cx: &mut TestAppContext) {
    // `document.addEventListener('mousedown')` makes the page send `l mousedown`.
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3],["l","mousedown",true]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
    let down = rig.events("mousedown");
    assert_eq!(down.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(down[0]["target"], 3);
    // The page listens for `mousedown`, so the press is numbered for its answer.
    assert!(down[0]["press"].is_u64());
}

#[gpui::test]
fn click_reaches_document_only_when_the_page_listens(cx: &mut TestAppContext) {
    let plain = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, plain);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    assert!(rig.events("click").is_empty(), "no handler and no listener: {:?}", rig.sent.borrow());
    // The page starts listening for clicks on `document`.
    rig.batch(r#"[["l","click",true]]"#);
    redraw(cx);
    cx.simulate_click(at, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 3);
    // And stops.
    rig.batch(r#"[["l","click",false]]"#);
    redraw(cx);
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(rig.events("click").len(), 1);
}

fn off_the_node() -> gpui::Point<gpui::Pixels> {
    gpui::point(gpui::px(600.), gpui::px(500.))
}

#[gpui::test]
fn mouse_enter_leave_fire_once_per_crossing(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onMouseEnter":true,"onMouseLeave":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap();
    // (The pointer starts over the node's corner: leaving it is the first crossing.)
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    rig.sent.borrow_mut().clear();
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    // Moving inside the node is not a crossing.
    cx.simulate_mouse_move(b.center() + gpui::point(gpui::px(3.), gpui::px(2.)), None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(rig.events("mouseenter")[0]["target"], 3);
    assert!(rig.events("mouseleave").is_empty());
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 1);
    assert_eq!(rig.events("mouseleave").len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(rig.events("mouseleave")[0]["target"], 3);
}

#[gpui::test]
fn enter_leave_share_the_hover_style_listener(cx: &mut TestAppContext) {
    // A node with a `hover:` class and `onMouseEnter` does both.
    let batch = r#"[["c",3,"div",{"className":"box bg-panel hover:bg-raised","onMouseEnter":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert!(view.read_with(cx, |v, _| v.is_hovered(3)));
    assert_eq!(rig.events("mouseenter").len(), 1);
    assert!(rig.events("mouseleave").is_empty(), "no onMouseLeave");
}

/// A frame boundary: the test platform has no frame loop, so deliver the next-frame callbacks
/// (the move throttle's) here.
fn next_frame(cx: &mut VisualTestContext) {
    cx.update(|window, app| window.simulate_next_frame(app));
    cx.run_until_parked();
}

#[gpui::test]
fn mousemove_is_throttled_to_one_per_frame_and_ends_on_the_last(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onMouseMove":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    let step = |n: f32| at + gpui::point(gpui::px(n), gpui::px(0.));
    cx.simulate_mouse_move(step(0.), None, Modifiers::none());
    cx.simulate_mouse_move(step(1.), None, Modifiers::none());
    cx.simulate_mouse_move(step(2.), None, Modifiers::none());
    let moves = rig.events("mousemove");
    assert_eq!(moves.len(), 1, "one per frame: {:?}", rig.sent.borrow());
    assert_eq!(moves[0]["target"], 3);
    next_frame(cx);
    // The next frame brings the latest of the dropped moves.
    let moves = rig.events("mousemove");
    assert_eq!(moves.len(), 2, "{:?}", rig.sent.borrow());
    let x = moves[1]["clientX"].as_f64().unwrap() as f32;
    assert!((x - f32::from(step(2.).x)).abs() < 0.5, "x = {x}");
    next_frame(cx);
    assert_eq!(rig.events("mousemove").len(), 2, "nothing more to send");
}

#[gpui::test]
fn mousemove_needs_a_handler_or_a_page_listener(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    next_frame(cx);
    assert!(rig.events("mousemove").is_empty(), "{:?}", rig.sent.borrow());
    rig.batch(r#"[["l","mousemove",true]]"#);
    redraw(cx);
    cx.simulate_mouse_move(at + gpui::point(gpui::px(2.), gpui::px(0.)), None, Modifiers::none());
    let moves = rig.events("mousemove");
    assert_eq!(moves.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(moves[0]["target"], 3, "the node under the pointer, handler or not");
}

#[gpui::test]
fn a_move_over_a_node_outside_the_handlers_subtree_is_not_sent(cx: &mut TestAppContext) {
    // Node 4 has the handler; node 3 (a sibling at the same place, on top) has none.
    let batch = r#"[["c",4,"div",{"className":"box","onMouseMove":true}],["c",3,"div",{"className":"box abs"}],["a",0,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert!(rig.events("mousemove").is_empty(), "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn keyup_sent_to_focused_node(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box","value":"","onKeyUp":true,"autoFocus":true}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    let stroke = gpui::Keystroke::parse("a").unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke: stroke });
    let ups = rig.events("keyup");
    assert_eq!(ups.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(ups[0]["target"], 3);
    assert_eq!(ups[0]["key"], "a");
    assert_eq!(ups[0]["code"], "KeyA");
    // A lone modifier's release is no key.
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("shift").unwrap() });
    assert_eq!(rig.events("keyup").len(), 1);
}

#[gpui::test]
fn keyup_is_not_sent_when_nobody_listens(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box","value":"","autoFocus":true}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("a").unwrap() });
    assert!(rig.events("keyup").is_empty());
    // A page listener turns it on.
    rig.batch(r#"[["l","keyup",true]]"#);
    redraw(cx);
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("a").unwrap() });
    assert_eq!(rig.events("keyup").len(), 1, "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn window_deactivate_sends_blur_and_visibility_hidden_on_minimize(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let window = cx.windows()[0];
    let focus_blur = |rig: &Rig| -> Vec<String> {
        rig.sent
            .borrow()
            .iter()
            .filter(|e| matches!(e["type"].as_str(), Some("focus" | "blur")) && e["target"].is_null())
            .map(|e| e["type"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(focus_blur(&rig).is_empty(), "{:?}", rig.sent.borrow());
    // Another window takes activation: this one is deactivated.
    cx.update(|_, app| {
        app.open_window(gpui::WindowOptions::default(), |_, app| app.new(|_| gpui::Empty)).detach();
    });
    cx.run_until_parked();
    let other = cx.windows().into_iter().find(|w| *w != window).expect("a second window");
    cx.update(|_, app| other.update(app, |_, window, _| window.activate_window()).unwrap());
    cx.run_until_parked();
    assert_eq!(focus_blur(&rig), ["blur"], "{:?}", rig.sent.borrow());
    cx.update(|_, app| view.update(app, |_, cx| cx.notify()));
    // Minimising: the platform reports the window no longer presented.
    cx.simulate_window_visibility_change(window, gpui::WindowVisibility::Hidden);
    cx.run_until_parked();
    let vis = rig.events("visibilitychange");
    assert_eq!(vis.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(vis[0]["state"], "hidden");
    cx.simulate_window_visibility_change(window, gpui::WindowVisibility::Visible);
    cx.run_until_parked();
    assert_eq!(rig.events("visibilitychange")[1]["state"], "visible");
    // Back in front.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(focus_blur(&rig), ["blur", "focus"]);
}

/// The `press` number of the last `mousedown` sent.
fn last_press(rig: &Rig) -> u64 {
    rig.events("mousedown").last().expect("a mousedown")["press"].as_u64().expect("numbered")
}

/// A field with focus, a menu item whose page listens for `mousedown`, plain content and a button.
const PRESSABLE: &str = r#"[["c",3,"input",{"className":"box","value":"","autoFocus":true,"onFocus":true,"onBlur":true}],
    ["c",4,"div",{"className":"box","onMouseDown":true,"onFocus":true,"onBlur":true}],["c",5,"div",{"className":"box bg-panel"}],["a",0,3],["a",0,4],["a",0,5]]"#;

#[gpui::test]
fn a_prevented_press_sends_no_focus_or_blur(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PRESSABLE);
    let focused = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| cx.update(|window, app| view.read(app).focused(window, app));
    let answer = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, op: NodeFocus| {
        cx.update(|window, app| view.update(app, |view, cx| view.node_focus(op, window, cx)));
        for _ in 0..2 {
            redraw(cx);
        }
    };
    // Another focusable node, and content that takes no focus: the field keeps it either way.
    for node in [4, 5] {
        let at = view.read_with(cx, |v, _| v.bounds_of(node)).unwrap().center();
        rig.sent.borrow_mut().clear();
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
        redraw(cx);
        assert_eq!(focused(&view, cx), Some(3), "held until the page answers (node {node})");
        let press = last_press(&rig);
        answer(&view, cx, NodeFocus::Press(press, true));
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::none());
        redraw(cx);
        assert_eq!(focused(&view, cx), Some(3), "node {node}");
        assert!(rig.events("blur").is_empty() && rig.events("focus").is_empty(), "node {node}: {:?}", rig.sent.borrow());
    }
}

#[gpui::test]
fn an_unprevented_press_moves_focus_when_the_page_answers(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PRESSABLE);
    let focused = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| cx.update(|window, app| view.read(app).focused(window, app));
    let answer = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, op: NodeFocus| {
        cx.update(|window, app| view.update(app, |view, cx| view.node_focus(op, window, cx)));
        for _ in 0..2 {
            redraw(cx);
        }
    };
    let press = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, node: u64| {
        let at = view.read_with(cx, |v, _| v.bounds_of(node)).unwrap().center();
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::none());
        redraw(cx);
    };
    press(&view, cx, 4);
    let first = last_press(&rig);
    answer(&view, cx, NodeFocus::Press(first, false));
    assert_eq!(focused(&view, cx), Some(4));
    assert_eq!(rig.events("blur").last().unwrap()["target"], 3);
    assert_eq!(rig.events("focus").last().unwrap()["target"], 4);
    // Back to the field, then plain content: the answer blurs it.
    press(&view, cx, 3);
    answer(&view, cx, NodeFocus::Press(last_press(&rig), false));
    assert_eq!(focused(&view, cx), Some(3));
    press(&view, cx, 5);
    // An older press's answer does nothing.
    answer(&view, cx, NodeFocus::Press(first, false));
    assert_eq!(focused(&view, cx), Some(3));
    answer(&view, cx, NodeFocus::Press(last_press(&rig), false));
    assert_eq!(focused(&view, cx), None);
    // Focus the page moved itself before answering stands (`el.focus()` in the handler).
    press(&view, cx, 3);
    answer(&view, cx, NodeFocus::Press(last_press(&rig), false));
    press(&view, cx, 5);
    let second = last_press(&rig);
    answer(&view, cx, NodeFocus::Focus(4));
    answer(&view, cx, NodeFocus::Press(second, false));
    assert_eq!(focused(&view, cx), Some(4));
}

#[gpui::test]
fn press_answer_op_reaches_the_view(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box"}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    let _ = cx;
    assert_eq!(rig.batch(r#"[["p",0,{"__press":2,"__prevented":true},[]]]"#), [NodeFocus::Press(2, true)]);
    assert_eq!(rig.batch(r#"[["p",0,{"__press":3,"__prevented":false},[]]]"#), [NodeFocus::Press(3, false)]);
}

/// A 100 px scroll container (node 3) holding a 1000 px child (node 4).
const SCROLLER: &str = r#"[["c",4,"div",{"className":"tall"}],["c",3,"div",{"className":"scroller","onScroll":true,"onWheel":true}],["a",3,4],["a",0,3]]"#;

/// Delivers a wheel step without drawing a frame after it (`simulate_event` draws).
fn wheel(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, dy: f32) {
    wheel_steps(cx, at, &[dy]);
}

/// Several wheel steps inside one frame.
fn wheel_steps(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, dys: &[f32]) {
    cx.update(|window, app| {
        for &dy in dys {
            let event = gpui::ScrollEvent {
                source: Default::default(),
                position: at,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-dy))),
                modifiers: Modifiers::none(),
                touch_phase: gpui::TouchPhase::Moved,
            };
            window.dispatch_event(gpui::PlatformInput::Scroll(event), app);
        }
    });
}

#[gpui::test]
fn scroll_event_carries_metrics(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SCROLLER);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    wheel(cx, at, 120.);
    redraw(cx);
    let scrolls = rig.events("scroll");
    assert_eq!(scrolls.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(scrolls[0]["target"], 3);
    assert_eq!(scrolls[0]["scrollTop"], 120.0);
    assert_eq!(scrolls[0]["clientHeight"], 100.0);
    assert_eq!(scrolls[0]["scrollHeight"], 1000.0);
    // The store held the new offset at the moment the event was sent, not just afterwards.
    assert_eq!(*rig.store_at_send.borrow(), vec![120.0]);
    let store = rig.core.borrow().layout_store(1).unwrap();
    let got = store.read(3, 0, std::time::Duration::ZERO).unwrap();
    assert_eq!((got.scroll_top, got.scroll_height, got.client_height), (120.0, 1000.0, 100.0));
    // The wheel itself was reported, bubbling to the node's onWheel.
    let wheels = rig.events("wheel");
    assert_eq!(wheels.len(), 1);
    // The topmost node under the pointer is the child; the page bubbles it to node 3's onWheel.
    assert_eq!(wheels[0]["target"], 4);
    assert_eq!(wheels[0]["deltaY"], 120.0);
    assert_eq!(wheels[0]["deltaX"], 0.0);
}

#[gpui::test]
fn scroll_events_coalesce_per_frame(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SCROLLER);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    wheel_steps(cx, at, &[40., 40., 40.]);
    redraw(cx);
    let scrolls = rig.events("scroll");
    assert_eq!(scrolls.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(scrolls[0]["scrollTop"], 120.0);
    // A frame with no movement sends nothing; the next movement is a new event.
    redraw(cx);
    assert_eq!(rig.events("scroll").len(), 1);
    wheel(cx, at, 40.);
    redraw(cx);
    assert_eq!(rig.events("scroll").len(), 2);
}

#[gpui::test]
fn scroll_needs_a_handler_or_a_page_listener(cx: &mut TestAppContext) {
    let plain = r#"[["c",4,"div",{"className":"tall"}],["c",3,"div",{"className":"scroller"}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, plain);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    wheel(cx, at, 50.);
    redraw(cx);
    assert!(rig.events("scroll").is_empty() && rig.events("wheel").is_empty(), "{:?}", rig.sent.borrow());
    rig.batch(r#"[["l","scroll",true],["l","wheel",true]]"#);
    redraw(cx);
    wheel(cx, at, 50.);
    redraw(cx);
    assert_eq!(rig.events("scroll").len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(rig.events("scroll")[0]["scrollTop"], 100.0);
    assert_eq!(rig.events("wheel").len(), 1);
}

#[gpui::test]
fn inert_subtree_ignores_clicks_and_focus(cx: &mut TestAppContext) {
    // Node 3 holds a clickable box (4) and a text field (5); 6 is a clickable box outside it.
    let batch = r#"[["c",4,"div",{"className":"box","onClick":true}],
        ["c",5,"input",{"className":"box","onChange":true,"onFocus":true,"onBlur":true}],
        ["c",3,"div",{"inert":true}],
        ["c",6,"div",{"className":"box","onClick":true}],
        ["a",3,4],["a",3,5],["a",0,3],["a",0,6]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = |cx: &mut VisualTestContext, id| view.read_with(cx, |v, _| v.bounds_of(id)).unwrap().center();
    let (inside, field) = (at(cx, 4), at(cx, 5));
    cx.simulate_click(inside, Modifiers::none());
    cx.simulate_click(field, Modifiers::none());
    assert!(rig.events("click").is_empty(), "{:?}", rig.sent.borrow());
    assert!(rig.events("mousedown").iter().all(|e| e["target"].as_u64().unwrap() < 3), "{:?}", rig.sent.borrow());
    assert!(rig.events("focus").is_empty(), "a click does not focus an inert field");
    // `el.focus()` is ignored too, and typing goes nowhere.
    cx.update(|window, app| {
        view.update(app, |view, cx| view.node_focus(karui_host::commands::NodeFocus::Focus(5), window, cx))
    });
    redraw(cx);
    cx.simulate_input("x");
    assert!(rig.events("focus").is_empty() && rig.events("input").is_empty(), "{:?}", rig.sent.borrow());
    // Nodes outside are not affected.
    let outside = at(cx, 6);
    cx.simulate_click(outside, Modifiers::none());
    assert_eq!(rig.events("click").len(), 1);

    // Turning `inert` off gives the subtree back; turning it on while a field in it has focus
    // moves focus to the body (the page hears a blur).
    rig.batch(r#"[["p",3,{},["inert"]]]"#);
    redraw(cx);
    cx.update(|window, app| {
        view.update(app, |view, cx| view.node_focus(karui_host::commands::NodeFocus::Focus(5), window, cx))
    });
    redraw(cx);
    assert_eq!(rig.events("focus").len(), 1, "{:?}", rig.sent.borrow());
    cx.simulate_input("y");
    assert_eq!(rig.events("input").len(), 1);
    rig.batch(r#"[["p",3,{"inert":true},[]]]"#);
    redraw(cx);
    redraw(cx);
    assert_eq!(rig.events("blur").len(), 1, "{:?}", rig.sent.borrow());
    cx.simulate_input("z");
    assert_eq!(rig.events("input").len(), 1, "typing into an inert field does nothing");
}

#[gpui::test]
fn fieldset_disabled_blocks_descendant_input(cx: &mut TestAppContext) {
    // A disabled fieldset (3) holds a text field (4), a button (5, onClick) and a plain box (6, onClick);
    // a field (7) outside it is untouched.
    let batch = r#"[["c",4,"input",{"className":"box dis","onFocus":true}],
        ["c",5,"button",{"className":"box dis","onClick":true}],
        ["c",6,"div",{"className":"box dis","onClick":true}],
        ["c",3,"fieldset",{"disabled":true}],
        ["c",7,"input",{"className":"box dis","onFocus":true}],
        ["a",3,4],["a",3,5],["a",3,6],["a",0,3],["a",0,7]]"#;
    let (view, cx, rig) = open(cx, batch);
    let bounds = |cx: &mut VisualTestContext, id| view.read_with(cx, |v, _| v.bounds_of(id)).unwrap();
    // `disabled:` variants apply to the controls inside, not to a div.
    assert_eq!(f32::from(bounds(cx, 4).size.width), 77.0);
    assert_eq!(f32::from(bounds(cx, 5).size.width), 77.0);
    assert_eq!(f32::from(bounds(cx, 6).size.width), 120.0, "a div is not a control");
    assert_eq!(f32::from(bounds(cx, 7).size.width), 120.0);

    let (field, button) = (bounds(cx, 4).center(), bounds(cx, 5).center());
    cx.simulate_click(field, Modifiers::none());
    cx.simulate_click(button, Modifiers::none());
    assert!(rig.events("focus").is_empty() && rig.events("click").is_empty(), "{:?}", rig.sent.borrow());
    cx.update(|window, app| {
        view.update(app, |view, cx| view.node_focus(karui_host::commands::NodeFocus::Focus(4), window, cx))
    });
    redraw(cx);
    cx.simulate_input("x");
    assert!(rig.events("focus").is_empty() && rig.events("input").is_empty(), "{:?}", rig.sent.borrow());
    // The field outside takes focus and input.
    let outside = bounds(cx, 7).center();
    cx.simulate_click(outside, Modifiers::none());
    assert_eq!(rig.events("focus").len(), 1);

    // Enabling the fieldset gives the controls back.
    rig.batch(r#"[["p",3,{},["disabled"]]]"#);
    redraw(cx);
    assert_eq!(f32::from(bounds(cx, 4).size.width), 120.0);
    let field = bounds(cx, 4).center();
    cx.simulate_click(field, Modifiers::none());
    assert_eq!(rig.events("focus").len(), 2, "{:?}", rig.sent.borrow());
}

#[derive(Default)]
struct Recorder {
    opened: Vec<String>,
}

impl WindowBackend for Recorder {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
    fn open_external(&mut self, url: &str) {
        self.opened.push(url.to_owned());
    }
}

#[test]
fn link_click_requests_open_external() {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
    core.attach_static_page(1, 1, Tree::new(), styles());
    let mut backend = Recorder::default();
    for url in ["https://example.com/a?b=c", "http://example.com", "mailto:me@example.com", "HTTPS://EXAMPLE.COM"] {
        core.on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::OpenExternal(url.into()), &mut backend);
    }
    assert_eq!(backend.opened.len(), 4, "{:?}", backend.opened);
    // Nothing happens for any other scheme: the page cannot make the host start a program.
    for url in ["file:///etc/passwd", "javascript:alert(1)", "ftp://example.com", "app://x", "/usr/bin/xterm", ""] {
        core.on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::OpenExternal(url.into()), &mut backend);
    }
    assert_eq!(backend.opened.len(), 4, "{:?}", backend.opened);
}

#[gpui::test]
fn pre_preserves_whitespace(cx: &mut TestAppContext) {
    // The same text in a `pre` and in a `div`: the div collapses it to one line, the pre keeps
    // its three lines (and does not wrap).
    let text = "a  b\\n\\n  c";
    let batch = format!(
        r#"[["t",10,"{text}"],["t",11,"{text}"],["c",3,"pre",{{}}],["c",4,"div",{{}}],["c",5,"code",{{}}],
            ["a",3,10],["a",4,11],["a",0,3],["a",0,4]]"#
    );
    let (view, cx, _rig) = open(cx, &batch);
    let height = |cx: &mut VisualTestContext, id| f32::from(view.read_with(cx, |v, _| v.bounds_of(id)).unwrap().size.height);
    let (pre, div) = (height(cx, 3), height(cx, 4));
    assert!(pre > div * 2.5, "pre {pre} vs div {div}");
}

/// The main process's `webContents.copy()` and friends, as the real backend runs them: the core
/// routes the command to the window's view.
fn edit(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig, command: EditCommand) {
    let mut backend = NoWindows::default();
    rig.core.borrow().edit(1, command, &mut backend);
    assert_eq!(backend.1, [(1, command)]);
    for (_, command) in backend.1 {
        cx.update(|window, app| view.update(app, |view, cx| view.edit(command, window, cx)));
    }
    cx.run_until_parked();
    redraw(cx);
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn set_clipboard(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

fn text_of(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> String {
    view.read_with(cx, |v, cx| v.input_text(id, cx)).expect("an input")
}

const FIELD: &str = r#"[["c",3,"input",{"className":"box","value":"hello","onChange":true,"autoFocus":true}],["a",0,3]]"#;

#[gpui::test]
fn edit_cut_removes_selection_and_fills_clipboard(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, FIELD);
    cx.simulate_keystrokes("shift-left shift-left");
    edit(&view, cx, &rig, EditCommand::Cut);
    assert_eq!(text_of(&view, cx, 3), "hel");
    assert_eq!(clipboard(cx).as_deref(), Some("lo"));
    assert_eq!(rig.events("input").last().unwrap()["value"], "hel");
}

#[gpui::test]
fn edit_paste_inserts_at_caret_and_sends_input(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, FIELD);
    cx.simulate_keystrokes("left left");
    set_clipboard(cx, "A\nB");
    edit(&view, cx, &rig, EditCommand::Paste);
    assert_eq!(text_of(&view, cx, 3), "helA Blo");
    let inputs = rig.events("input");
    assert_eq!(inputs.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(inputs[0]["value"], "helA Blo");
    assert_eq!((inputs[0]["selectionStart"].as_u64(), inputs[0]["selectionEnd"].as_u64()), (Some(6), Some(6)));
}

#[gpui::test]
fn select_all_then_copy_on_unfocused_page_is_noop(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box","value":"hello"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    set_clipboard(cx, "before");
    for command in [EditCommand::SelectAll, EditCommand::Copy, EditCommand::Cut, EditCommand::Paste] {
        edit(&view, cx, &rig, command);
    }
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
    assert_eq!(text_of(&view, cx, 3), "hello");
    assert!(rig.events("input").is_empty());
}

#[gpui::test]
fn main_process_edit_command_reaches_the_focused_field(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, FIELD);
    set_clipboard(cx, "before");
    // Web contents 1 lives in window 1; one that does not exist is ignored.
    let mut backend = NoWindows::default();
    for (web_contents_id, command) in [(1, EditCommand::SelectAll), (9, EditCommand::Cut), (1, EditCommand::Copy)] {
        let events = rig.core.borrow_mut().handle(UiCommand::EditCommand { web_contents_id, command }, &mut backend);
        assert!(events.is_empty());
    }
    assert_eq!(backend.1, [(1, EditCommand::SelectAll), (1, EditCommand::Copy)]);
    for (_, command) in backend.1 {
        cx.update(|window, app| view.update(app, |view, cx| view.edit(command, window, cx)));
    }
    assert_eq!(clipboard(cx).as_deref(), Some("hello"));
}

#[gpui::test]
fn edit_commands_respect_password_number_and_read_only(cx: &mut TestAppContext) {
    let password = r#"[["c",3,"input",{"className":"box","type":"password","value":"secret","autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, password);
    set_clipboard(cx, "before");
    for command in [EditCommand::SelectAll, EditCommand::Copy, EditCommand::Cut] {
        edit(&view, cx, &rig, command);
    }
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
    assert_eq!(text_of(&view, cx, 3), "secret");

    // Paste goes through the number filter, as typing does.
    rig.batch(r#"[["p",3,{"type":"number","value":"1"},[]]]"#);
    redraw(cx);
    set_clipboard(cx, "a2.5b");
    edit(&view, cx, &rig, EditCommand::Paste);
    assert_eq!(text_of(&view, cx, 3), "12.5");

    // Read-only: copy works; paste, cut, typing, deleting and undo change nothing.
    rig.batch(r#"[["p",3,{"type":"text","value":"fixed","readOnly":true},[]]]"#);
    redraw(cx);
    let sent = rig.events("input").len();
    set_clipboard(cx, "other");
    edit(&view, cx, &rig, EditCommand::SelectAll);
    edit(&view, cx, &rig, EditCommand::Paste);
    edit(&view, cx, &rig, EditCommand::Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("other"), "cut is off");
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("fixed"));
    cx.simulate_keystrokes("right backspace");
    cx.simulate_input("x");
    let undo = if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" };
    cx.simulate_keystrokes(undo);
    assert_eq!(text_of(&view, cx, 3), "fixed");
    assert_eq!(rig.events("input").len(), sent);
}

#[gpui::test]
fn input_and_keyup_carry_utf16_selection(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box","value":"","onChange":true,"onKeyUp":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let pair = |e: &Value| (e["selectionStart"].as_u64(), e["selectionEnd"].as_u64());
    // The emoji is 4 bytes of UTF-8 and 2 UTF-16 units.
    cx.simulate_input("a\u{1f600}");
    assert_eq!(pair(rig.events("input").last().unwrap()), (Some(3), Some(3)));
    cx.simulate_keystrokes("shift-left");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("left").unwrap() });
    assert_eq!(pair(rig.events("keyup").last().unwrap()), (Some(1), Some(3)));
    set_clipboard(cx, "");
    edit(&view, cx, &rig, EditCommand::Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("\u{1f600}"));
    assert_eq!(pair(rig.events("input").last().unwrap()), (Some(1), Some(1)));
}

#[gpui::test]
fn right_click_and_mouseup_on_a_field_carry_its_selection(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, FIELD);
    cx.simulate_keystrokes("shift-left shift-left");
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
    for kind in ["contextmenu", "mouseup"] {
        let event = rig.events(kind).pop().unwrap_or_else(|| panic!("{kind}"));
        assert_eq!((event["selectionStart"].as_u64(), event["selectionEnd"].as_u64()), (Some(3), Some(5)), "{kind}");
    }
}

// ---- details, dialog and title tooltips ----

/// A `details` (3) with its `summary` (4) and a body (5).
const MENU: &str = r#"[["c",3,"details",{"className":"box"}],["c",4,"summary",{"className":"box"}],
    ["c",5,"div",{"className":"box"}],["a",0,3],["a",3,4],["a",3,5]]"#;

#[gpui::test]
fn summary_click_toggles_details_and_sends_toggle(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, MENU);
    let shown = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.disclosure_open(3));
    assert_eq!(shown(&view, cx), Some(false));
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(shown(&view, cx), Some(true));
    redraw(cx);
    // The page hears it once the body is laid out (HML's onToggle reads its width).
    assert_eq!(*rig.body_visible.borrow(), [true], "the body had a layout when `toggle` was sent");
    assert_eq!(rig.events("toggle"), [serde_json::json!({"type": "toggle", "target": 3, "open": true})]);
    assert!(view.read_with(cx, |v, _| v.bounds_of(5)).is_some(), "the body is drawn once open");
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(shown(&view, cx), Some(false));
    redraw(cx);
    assert_eq!(rig.events("toggle").last().unwrap()["open"], false);
    // A page that ignores the toggle (an `open` prop that did not change) does not undo it; a
    // changed prop does replace what is shown.
    cx.simulate_click(at, Modifiers::none());
    rig.batch(r#"[["p",3,{"className":"box"},[]]]"#);
    redraw(cx);
    assert_eq!(shown(&view, cx), Some(true));
    rig.batch(r#"[["p",3,{"open":true},[]]]"#);
    redraw(cx);
    assert_eq!(shown(&view, cx), Some(true));
    rig.batch(r#"[["p",3,{},["open"]]]"#);
    redraw(cx);
    assert_eq!(shown(&view, cx), Some(false), "the prop went true then false");
}

#[gpui::test]
fn closed_details_hides_body(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, MENU);
    assert!(view.read_with(cx, |v, _| v.bounds_of(4)).is_some(), "the summary is drawn");
    assert!(view.read_with(cx, |v, _| v.bounds_of(5)).is_none(), "the body is not");
    // `el.open = true` from the page (a pseudo-prop write) shows it, and tells the page.
    for op in rig.batch(r#"[["p",3,{"__open":true},[]]]"#) {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.bounds_of(5)).is_some());
    assert_eq!(rig.events("toggle").len(), 1);
    assert_eq!(*rig.body_visible.borrow(), [true]);
    // The `open` prop (React) does too, and `[open]` styles read the shown state.
    rig.batch(r#"[["p",3,{"__open":false},[]]]"#);
    rig.batch(r#"[["p",3,{"open":true},[]]]"#);
    redraw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.disclosure_open(3)), Some(true));
}

#[gpui::test]
fn dialog_show_close_roundtrip_dispatches_close(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"dialog",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let run = |cx: &mut VisualTestContext, json: &str| {
        for op in rig.batch(json) {
            cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        }
        redraw(cx);
    };
    assert!(view.read_with(cx, |v, _| v.bounds_of(3)).is_none(), "a closed dialog draws nothing");
    run(cx, r#"[["p",3,{"__open":true},[]]]"#);
    assert!(view.read_with(cx, |v, _| v.bounds_of(3)).is_some());
    assert!(rig.events("close").is_empty() && rig.events("toggle").is_empty());
    run(cx, r#"[["p",3,{"__open":false,"__close":true},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.disclosure_open(3)), Some(false));
    assert_eq!(rig.events("close"), [serde_json::json!({"type": "close", "target": 3})]);
    // Closing a closed dialog does nothing.
    run(cx, r#"[["p",3,{"__open":false,"__close":true},[]]]"#);
    assert_eq!(rig.events("close").len(), 1);
}

#[gpui::test]
fn title_shows_tooltip_after_hover_delay(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box","title":"Install it"}],["c",4,"div",{"className":"box","title":""}],
        ["c",5,"button",{"className":"box","title":"Why not","disabled":true}],["a",0,3],["a",0,4],["a",0,5]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let at = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id| view.read_with(cx, |v, _| v.bounds_of(id)).unwrap().center();
    let tips = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.tooltips_shown());
    let p = at(&view, cx, 3);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_millis(400));
    redraw(cx);
    assert!(tips(&view, cx).is_empty(), "not before 500 ms");
    cx.executor().advance_clock(std::time::Duration::from_millis(150));
    redraw(cx);
    assert_eq!(tips(&view, cx), [3]);
    // No title text, no tooltip; a disabled button's still shows.
    let p = at(&view, cx, 4);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_millis(700));
    redraw(cx);
    assert_eq!(tips(&view, cx), [3]);
    let p = at(&view, cx, 5);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_millis(700));
    redraw(cx);
    assert_eq!(tips(&view, cx), [3, 5]);
}

#[gpui::test]
fn open_variants_follow_the_shown_state(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"details",{"className":"box [&[open]]:bg-open"}],["c",4,"summary",{"className":"box [[open]>&]:bg-open"}],
        ["c",5,"div",{"className":"box"}],["a",0,3],["a",3,4],["a",3,5]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let bg = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id| view.read_with(cx, |v, _| v.background_of(id));
    assert_eq!((bg(&view, cx, 3), bg(&view, cx, 4)), (None, None));
    // The user opens it: the prop never changed, the variants follow what is shown.
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
    assert!(bg(&view, cx, 3).is_some(), "[&[open]]: on the details");
    assert!(bg(&view, cx, 4).is_some(), "[[open]>&]: on the summary");
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
    assert_eq!((bg(&view, cx, 3), bg(&view, cx, 4)), (None, None));
}

#[gpui::test]
fn dialog_show_then_focus_in_one_batch_focuses_once_drawn(cx: &mut TestAppContext) {
    // HML's Modal: `dialog.show()` and `field.focus()` in one commit.
    let batch = r#"[["c",3,"dialog",{"className":"box"}],["c",4,"input",{"className":"box","value":"","onFocus":true}],["a",0,3],["a",3,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let ops = rig.batch(r#"[["p",3,{"__open":true},[]],["p",4,{"__focus":true},[]]]"#);
    assert_eq!(ops, [NodeFocus::SetOpen(3, true, false), NodeFocus::Focus(4)], "the dialog opens first");
    for op in ops {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    for _ in 0..3 {
        redraw(cx);
    }
    assert_eq!(rig.events("focus").iter().map(|e| e["target"].clone()).collect::<Vec<_>>(), [4], "{:?}", rig.sent.borrow());
    // Typing goes to the field.
    cx.simulate_input("x");
    assert_eq!(rig.events("input").len(), 1, "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn tooltip_uses_the_inherited_text_style(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box big"}],["c",4,"button",{"className":"box","title":"Hi"}],["a",0,3],["a",3,4]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_millis(600));
    redraw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.tooltip_font_size(4)), Some(22.0), "the parent's size, not the root's 14");
}

fn files(names: &[&str]) -> gpui::ExternalPaths {
    gpui::ExternalPaths(names.iter().map(std::path::PathBuf::from).collect())
}

#[gpui::test]
fn external_drop_sends_paths_to_target(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onDragEnter":true,"onDragOver":true,"onDragLeave":true,"onDrop":true,"onMouseMove":true,"onMouseUp":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/tmp/a.zip", "/tmp/b.zip"]) });
    let enter = rig.events("dragenter");
    assert_eq!(enter.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(enter[0]["target"], 3);
    assert_eq!(enter[0]["paths"], serde_json::json!(["/tmp/a.zip", "/tmp/b.zip"]));
    assert!((enter[0]["x"].as_f64().unwrap() as f32 - f32::from(at.x)).abs() < 0.5);
    assert!((enter[0]["y"].as_f64().unwrap() as f32 - f32::from(at.y)).abs() < 0.5);
    assert_eq!(rig.events("dragover").len(), 1);
    // Several moves in a frame: one `dragover`, then the latest at the next frame.
    let step = |n: f32| at + gpui::point(gpui::px(n), gpui::px(0.));
    cx.simulate_event(gpui::FileDropEvent::Pending { position: step(1.) });
    cx.simulate_event(gpui::FileDropEvent::Pending { position: step(2.) });
    assert_eq!(rig.events("dragover").len(), 1, "{:?}", rig.sent.borrow());
    next_frame(cx);
    assert_eq!(rig.events("dragover").len(), 2);
    assert_eq!(rig.events("dragenter").len(), 1, "still the same node");
    cx.simulate_event(gpui::FileDropEvent::Submit { position: step(2.) });
    let drops = rig.events("drop");
    assert_eq!(drops.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(drops[0]["target"], 3);
    assert_eq!(drops[0]["paths"], serde_json::json!(["/tmp/a.zip", "/tmp/b.zip"]));
    // A `dragover` for the drop's node comes right before it.
    assert_eq!(rig.events("dragover").len(), 3);
    let kinds: Vec<String> = rig.sent.borrow().iter().map(|e| e["type"].as_str().unwrap().to_string()).collect();
    assert_eq!(&kinds[kinds.len() - 2..], ["dragover", "drop"]);
    assert!(rig.events("dragleave").is_empty(), "a drop is not a leave");
    // The drag is not a mouse interaction.
    assert!(rig.events("mousemove").is_empty() && rig.events("mouseup").is_empty(), "{:?}", rig.sent.borrow());
    // Nothing trails the drop.
    next_frame(cx);
    assert_eq!(rig.events("dragover").len(), 3);
}

#[gpui::test]
fn dragleave_when_pointer_exits_window(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onDragEnter":true,"onDragLeave":true,"onDrop":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/tmp/a.zip"]) });
    assert!(rig.events("dragleave").is_empty());
    cx.simulate_event(gpui::FileDropEvent::Exited);
    let leave = rig.events("dragleave");
    assert_eq!(leave.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(leave[0]["target"], 3);
    cx.simulate_event(gpui::FileDropEvent::Ended);
    assert_eq!(rig.events("dragleave").len(), 1);
}

#[gpui::test]
fn moving_between_nodes_enters_the_new_one_then_leaves_the_old(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onDragEnter":true,"onDragLeave":true}],["c",4,"div",{"className":"box","onDragEnter":true,"onDragLeave":true}],["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let (a, b) = view.read_with(cx, |v, _| (v.bounds_of(3).unwrap().center(), v.bounds_of(4).unwrap().center()));
    cx.simulate_event(gpui::FileDropEvent::Entered { position: a, paths: files(&["/x"]) });
    cx.simulate_event(gpui::FileDropEvent::Pending { position: b });
    let kinds: Vec<(String, u64)> = rig
        .sent
        .borrow()
        .iter()
        .map(|e| (e["type"].as_str().unwrap().to_string(), e["target"].as_u64().unwrap()))
        .collect();
    assert_eq!(kinds, [("dragenter".into(), 3), ("dragenter".into(), 4), ("dragleave".into(), 3)]);
}

#[gpui::test]
fn a_page_without_drag_listeners_never_sees_a_file_drag(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onMouseMove":true,"onMouseUp":true,"onMouseEnter":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    rig.sent.borrow_mut().clear();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/x"]) });
    cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
    // (GPUI counts nothing as hovered during a drag, so `mouseenter` waits for its end.)
    let seen: Vec<String> = rig.sent.borrow().iter().map(|e| e["type"].as_str().unwrap().to_string()).collect();
    assert!(seen.iter().all(|t| t == "mouseenter"), "{seen:?}");
}

#[gpui::test]
fn a_window_drop_listener_gets_a_drop_on_any_node(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    rig.batch(r#"[["l","drop",true]]"#);
    redraw(cx);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/x"]) });
    cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
    let drops = rig.events("drop");
    assert_eq!(drops.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(drops[0]["target"], 3);
    // Only the one `dragover` that always precedes a drop; nothing during the drag.
    assert_eq!(rig.events("dragover").len(), 1);
}

#[gpui::test]
fn a_drop_right_after_crossing_into_a_node_still_gets_a_dragover_first(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onDragEnter":true,"onDragOver":true,"onDrop":true}],["c",4,"div",{"className":"box","onDragEnter":true,"onDragOver":true,"onDrop":true}],["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let (a, b) = view.read_with(cx, |v, _| (v.bounds_of(3).unwrap().center(), v.bounds_of(4).unwrap().center()));
    cx.simulate_event(gpui::FileDropEvent::Entered { position: a, paths: files(&["/x.zip"]) });
    // Within the same frame: the pointer crosses into node 4 (its dragover is held back) and drops.
    cx.simulate_event(gpui::FileDropEvent::Pending { position: b });
    cx.simulate_event(gpui::FileDropEvent::Submit { position: b });
    let tail: Vec<(String, u64)> = rig
        .sent
        .borrow()
        .iter()
        .map(|e| (e["type"].as_str().unwrap().to_string(), e["target"].as_u64().unwrap()))
        .collect();
    assert_eq!(&tail[tail.len() - 2..], [("dragover".to_string(), 4), ("drop".to_string(), 4)], "{tail:?}");
}

#[gpui::test]
fn a_drop_on_a_child_reaches_handlers_on_its_ancestor(cx: &mut TestAppContext) {
    let batch = r#"[["c",4,"div",{"className":"box"}],["c",3,"section",{"onDragEnter":true,"onDragOver":true,"onDragLeave":true,"onDrop":true}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/x.zip"]) });
    // The event names the node under the pointer; the page bubbles it to the section.
    assert_eq!(rig.events("dragenter")[0]["target"], 4, "{:?}", rig.sent.borrow());
    assert_eq!(rig.events("dragover")[0]["target"], 4);
    cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
    assert_eq!(rig.events("drop").len(), 1);
    assert_eq!(rig.events("drop")[0]["target"], 4);
}

#[gpui::test]
fn exiting_after_the_node_under_the_drag_was_removed_is_harmless(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box","onDragEnter":true,"onDragLeave":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/x.zip"]) });
    rig.batch(r#"[["r",0,3]]"#);
    redraw(cx);
    cx.simulate_event(gpui::FileDropEvent::Exited);
    cx.simulate_event(gpui::FileDropEvent::Ended);
    // The leave names the node that had the drag (the page ignores ids it freed), once.
    let leaves = rig.events("dragleave");
    assert!(leaves.len() <= 1 && leaves.iter().all(|e| e["target"] == 3), "{:?}", rig.sent.borrow());
    // A later drag starts clean.
    let batch = rig.batch(r#"[["c",5,"div",{"className":"box","onDragEnter":true}],["a",0,5]]"#);
    assert!(batch.is_empty());
}

#[gpui::test]
fn press_outside_a_focused_text_field_blurs_it(cx: &mut TestAppContext) {
    // As in a browser: a press on content that takes no focus (a `select-none` heading, empty
    // space) moves focus out of the text field; a press in the field keeps it; a press on
    // another focusable node moves focus there.
    let batch = r#"[["c",3,"input",{"className":"box","value":"","autoFocus":true}],["a",0,3],["c",4,"div",{"className":"box bg-panel"}],["a",0,4],["c",5,"button",{"className":"box","onFocus":true}],["a",0,5]]"#;
    let (view, cx, rig) = open(cx, batch);
    let focused = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| cx.update(|window, app| view.read(app).focused(window, app));
    assert_eq!(focused(&view, cx), Some(3), "autoFocus");
    let field = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_click(field, Modifiers::none());
    assert_eq!(focused(&view, cx), Some(3), "a press in the field keeps its focus");
    let plain = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_click(plain, Modifiers::none());
    redraw(cx);
    assert_eq!(focused(&view, cx), None, "a press on plain content blurs the field");
    assert_eq!(rig.events("blur").last().map(|b| b["target"].clone()), Some(Value::from(3)), "{:?}", rig.sent.borrow());
    cx.simulate_click(field, Modifiers::none());
    assert_eq!(focused(&view, cx), Some(3));
    let button = view.read_with(cx, |v, _| v.bounds_of(5)).unwrap().center();
    cx.simulate_click(button, Modifiers::none());
    redraw(cx);
    assert_eq!(focused(&view, cx), Some(5), "a press on a focusable node moves focus there, not to nothing");
}

/// HML's title bar (`relative z-[60]`) holds a menu panel (`absolute z-20`) that opens over the
/// page below the bar. The page comes later in the tree, but CSS paints the bar's stacking
/// context above it: a click on a menu row goes to the row, not to the page's button or its
/// `absolute` badge (z-index auto) under it, and nothing under the panel takes the hover.
#[gpui::test]
fn click_on_raised_menu_goes_to_the_menu_not_later_content(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"header",{"className":"bar"}],
        ["c",4,"div",{"className":"menu bg-panel"}],
        ["c",5,"button",{"className":"box hover:bg-raised","onClick":true}],
        ["a",4,5],["a",3,4],["a",0,3],
        ["c",6,"div",{}],
        ["c",7,"button",{"className":"box hover:bg-raised","onClick":true}],
        ["c",8,"div",{"className":"badge bg-panel","onClick":true}],
        ["a",6,7],["a",6,8],["a",0,6]
    ]"#;
    let (view, cx, rig) = open(cx, &one_line(batch));
    let row = view.read_with(cx, |v, _| v.bounds_of(5)).expect("the menu row is laid out");
    let under = view.read_with(cx, |v, _| v.bounds_of(7)).expect("the page's button is laid out");
    assert!(under.intersects(&row), "the test needs the row over the page's button: {row:?} {under:?}");
    cx.simulate_mouse_move(row.center(), None, Modifiers::none());
    let hovered = view.read_with(cx, |v, _| v.hovered_nodes());
    assert!(!hovered.contains(&7), "the page's button under the menu took the hover: {hovered:?}");
    cx.simulate_click(row.center(), Modifiers::none());
    let targets: Vec<_> = rig.events("click").iter().map(|c| c["target"].clone()).collect();
    assert_eq!(targets, vec![serde_json::json!(5)], "{:?}", rig.sent.borrow());
}

/// A raised box keeps its z-index order against `position: fixed` ones: the title bar (z 60) is
/// over a modal backdrop (z 55), as HML wants, and the backdrop is over the page.
#[gpui::test]
fn raised_bar_stays_above_a_lower_fixed_backdrop(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"header",{"className":"bar"}],
        ["c",5,"button",{"className":"box","onClick":true}],
        ["a",3,5],["a",0,3],
        ["c",6,"div",{}],
        ["c",7,"button",{"className":"box","onClick":true}],
        ["c",8,"div",{"className":"backdrop","onClick":true}],
        ["a",6,7],["a",6,8],["a",0,6]
    ]"#;
    let (view, cx, rig) = open(cx, &one_line(batch));
    let bar_button = view.read_with(cx, |v, _| v.bounds_of(5)).expect("the bar's button is laid out");
    let page_button = view.read_with(cx, |v, _| v.bounds_of(7)).expect("the page's button is laid out");
    cx.simulate_click(bar_button.center(), Modifiers::none());
    cx.simulate_click(page_button.center(), Modifiers::none());
    let targets: Vec<_> = rig.events("click").iter().map(|c| c["target"].clone()).collect();
    assert_eq!(targets, vec![serde_json::json!(5), serde_json::json!(8)], "{:?}", rig.sent.borrow());
}

/// A batch written over several lines, as one line.
fn one_line(batch: &str) -> String {
    batch.lines().map(str::trim).collect()
}

/// `topmost_at` sees what a click would: the later sibling, the raised box, not what a scroller
/// clips away or what takes no pointer.
#[gpui::test]
fn page_drag_listener_targets_topmost_node_without_per_node_listeners(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"box"}],["c",4,"div",{"className":"abs box"}],["a",0,3],["a",0,4],["l","dragover",true]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/tmp/a.zip"]) });
    let over = rig.events("dragover");
    assert_eq!(over.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(over[0]["target"], 4);
    assert_eq!(over[0]["paths"], serde_json::json!(["/tmp/a.zip"]));
    assert_eq!(view.read_with(cx, |v, _| (v.topmost_at(at), v.drag_listener_count())), (Some(4), 1));
    assert!(rig.events("mousemove").is_empty());
}

#[gpui::test]
fn page_drop_over_a_raised_box_goes_to_it(cx: &mut TestAppContext) {
    // The fixed layer is first in tree order, and still over the box after it.
    let batch = r#"[["c",3,"div",{"className":"backdrop"}],["c",4,"div",{"className":"box"}],["a",0,3],["a",0,4],["l","drop",true]]"#;
    let (view, cx, rig) = open(cx, batch);
    let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
    cx.simulate_event(gpui::FileDropEvent::Entered { position: at, paths: files(&["/tmp/a.zip"]) });
    cx.simulate_event(gpui::FileDropEvent::Submit { position: at });
    let drops = rig.events("drop");
    assert_eq!(drops.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(drops[0]["target"], 3);
    assert!(rig.events("mouseup").is_empty() && rig.events("mousemove").is_empty());
}

#[gpui::test]
fn file_drag_over_a_child_of_a_drop_zone_targets_the_child(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"onDragEnter":true,"onDragLeave":true,"onDrop":true}],["c",4,"div",{"className":"box"}],
        ["c",5,"div",{"className":"box"}],["a",3,4],["a",0,3],["a",0,5]]"#;
    let (view, cx, rig) = open(cx, batch);
    let (child, outside) = view.read_with(cx, |v, _| (v.bounds_of(4).unwrap().center(), v.bounds_of(5).unwrap().center()));
    cx.simulate_event(gpui::FileDropEvent::Entered { position: child, paths: files(&["/tmp/a.zip"]) });
    assert_eq!(rig.events("dragenter")[0]["target"], 4);
    cx.simulate_event(gpui::FileDropEvent::Pending { position: outside });
    let leave = rig.events("dragleave");
    assert_eq!(leave.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(leave[0]["target"], 4);
    assert_eq!(rig.events("dragenter").len(), 1, "node 5 is outside the zone");
    cx.simulate_event(gpui::FileDropEvent::Pending { position: child });
    cx.simulate_event(gpui::FileDropEvent::Submit { position: child });
    assert_eq!(rig.events("drop")[0]["target"], 4);
    assert_eq!(view.read_with(cx, |v, _| v.drag_listener_count()), 1);
}

#[gpui::test]
fn topmost_at_skips_clipped_and_pointerless_nodes(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"scroller"}],["c",4,"div",{"className":"tall"}],
        ["c",5,"div",{"className":"abs none box"}],["a",3,4],["a",0,3],["a",0,5]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let (scroller, tall) = view.read_with(cx, |v, _| (v.bounds_of(3).unwrap(), v.bounds_of(4).unwrap()));
    let below = gpui::point(tall.center().x, scroller.bottom() + gpui::px(20.));
    assert!(tall.contains(&below));
    view.read_with(cx, |v, _| {
        assert_ne!(v.topmost_at(below), Some(4), "clipped by the scroller");
        // Node 5 covers the scroller's top, but takes no pointer.
        assert_eq!(v.topmost_at(scroller.origin + gpui::point(gpui::px(5.), gpui::px(5.))), Some(4));
    });
}

/// Node 3 (enter and leave listeners) in wrapper 2 at the top; a 200 px spacer (5); wrapper 4 below.
const MOVABLE: &str = r#"[["c",2,"div",{}],["c",3,"div",{"className":"box","onMouseEnter":true,"onMouseLeave":true}],["a",2,3],
    ["c",5,"div",{"className":"spacer"}],["c",4,"div",{}],["a",0,2],["a",0,5],["a",0,4]]"#;

/// Puts the pointer on node 3 from outside, with the events so far cleared.
fn hover_node_3(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig) -> gpui::Point<gpui::Pixels> {
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    rig.sent.borrow_mut().clear();
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 1, "{:?}", rig.sent.borrow());
    at
}

#[gpui::test]
fn hover_after_a_hidden_parent_shows_again_sends_mouseenter(cx: &mut TestAppContext) {
    // GPUI keeps a hidden element's hover state: shown again under the still pointer it is
    // hovered as before (no event), and the crossings after it pair up as usual, though the frame
    // drops the hidden node from what counts as hovered.
    let (view, cx, rig) = open(cx, MOVABLE);
    let at = hover_node_3(&view, cx, &rig);
    rig.batch(r#"[["p",2,{"className":"hidden"},[]]]"#);
    redraw(cx);
    redraw(cx);
    rig.batch(r#"[["p",2,{"className":""},[]]]"#);
    redraw(cx);
    redraw(cx);
    assert_eq!(rig.events("mouseenter").len(), 1, "{:?}", rig.sent.borrow());
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    assert_eq!(rig.events("mouseleave").len(), 1, "the leave still comes: {:?}", rig.sent.borrow());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 2, "exactly one new mouseenter: {:?}", rig.sent.borrow());
    assert_eq!(rig.events("mouseleave").len(), 1);
}

#[gpui::test]
fn hover_after_a_move_away_and_back_sends_mouseenter(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, MOVABLE);
    let at = hover_node_3(&view, cx, &rig);
    rig.batch(r#"[["a",4,3]]"#);
    redraw(cx);
    let moved = view.read_with(cx, |v, _| (v.bounds_of(3), v.bounds_of(4), v.bounds_of(5)));
    assert!(!moved.0.unwrap().contains(&at), "moved away from the pointer: {moved:?} at {at:?}");
    rig.batch(r#"[["a",2,3]]"#);
    redraw(cx);
    cx.simulate_mouse_move(at + gpui::point(gpui::px(2.), gpui::px(1.)), None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 2, "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn hover_on_a_node_moved_away_one_frame_ago_sends_mouseenter(cx: &mut TestAppContext) {
    // The frame that moves the hovered node away is the only one drawn before the pointer
    // finds it again.
    let (view, cx, rig) = open(cx, MOVABLE);
    let at = hover_node_3(&view, cx, &rig);
    rig.batch(r#"[["a",4,3]]"#);
    redraw(cx);
    let moved = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap();
    assert!(!moved.contains(&at), "moved away from the pointer: {moved:?} at {at:?}");
    cx.simulate_mouse_move(moved.center(), None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 2, "exactly one new mouseenter: {:?}", rig.sent.borrow());
}

#[gpui::test]
fn hover_on_a_node_shown_one_frame_after_its_parent_hid_sends_mouseenter(cx: &mut TestAppContext) {
    // One frame with the parent hidden, the pointer leaves, one frame shown again, the pointer
    // comes back.
    let (view, cx, rig) = open(cx, MOVABLE);
    let at = hover_node_3(&view, cx, &rig);
    rig.batch(r#"[["p",2,{"className":"hidden"},[]]]"#);
    redraw(cx);
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    rig.batch(r#"[["p",2,{"className":""},[]]]"#);
    redraw(cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 2, "exactly one new mouseenter: {:?}", rig.sent.borrow());
}

#[gpui::test]
fn first_hover_after_a_reload_reusing_ids_sends_mouseenter(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, MOVABLE);
    hover_node_3(&view, cx, &rig);
    // The new page has the same ids, node 3 below the spacer, away from the pointer.
    let mut tree = Tree::new();
    tree.apply(
        decode_batch(r#"[["c",5,"div",{"className":"spacer"}],["c",3,"div",{"className":"box","onMouseEnter":true,"onMouseLeave":true}],["a",0,5],["a",0,3]]"#).unwrap(),
    )
    .unwrap();
    rig.core.borrow_mut().attach_static_page(1, 1, tree, styles());
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(rig.events("mouseenter").len(), 2, "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn a_reloaded_page_does_not_inherit_an_uncontrolled_inputs_text(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"className":"box","autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("old");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("old"));
    // The reloaded page numbers its nodes from the start again: its own uncontrolled input is
    // node 3 too, and starts empty, as in a browser.
    let mut tree = Tree::new();
    tree.apply(decode_batch(r#"[["c",3,"input",{"className":"box"}],["a",0,3]]"#).unwrap()).unwrap();
    rig.core.borrow_mut().attach_static_page(1, 1, tree, styles());
    redraw(cx);
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some(""));
    assert_eq!(focused(&view, cx), None, "the old page's focus is gone");
}

fn focused(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext) -> Option<u64> {
    cx.update(|window, app| view.read(app).focused(window, app))
}

/// The page's answer to a Tab it did not prevent: `__focusNext`, delivered as the backend does.
fn focus_next(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig, direction: i8) {
    let ops = rig.batch(&format!(r#"[["p",0,{{"__focusNext":{direction}}},[]]]"#));
    for op in ops {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    cx.run_until_parked();
    redraw(cx);
}

/// Tab (or Shift+Tab) as the user presses it, and the page's answer; returns what has focus.
fn tab(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig, shift: bool) -> Option<u64> {
    cx.simulate_keystrokes(if shift { "shift-tab" } else { "tab" });
    assert_eq!(rig.events("keydown").last().expect("the page hears Tab")["key"], "Tab");
    focus_next(view, cx, rig, if shift { -1 } else { 1 });
    focused(view, cx)
}

const THREE: &str = r#"[["c",3,"button",{"className":"box"}],["c",5,"div",{}],["c",4,"a",{"className":"box","href":"https://x.example"}],["a",5,4],
    ["c",6,"input",{"className":"box"}],["c",7,"div",{"className":"box"}],["a",0,3],["a",0,5],["a",0,7],["a",1,6]]"#;

#[gpui::test]
fn tab_moves_focus_in_dom_order_and_wraps(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, THREE);
    assert_eq!(focused(&view, cx), None);
    // The page, then the body layer (portals); the plain div is not a stop.
    let order: Vec<_> = (0..4).map(|_| tab(&view, cx, &rig, false)).collect();
    assert_eq!(order, [Some(3), Some(4), Some(6), Some(3)], "{:?}", rig.sent.borrow());
    let focus: Vec<_> = rig.events("focus").iter().map(|e| e["target"].as_u64().unwrap()).collect();
    assert_eq!(focus, [3, 4, 6, 3], "the page hears each move");
}

#[gpui::test]
fn shift_tab_moves_back(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, THREE);
    let order: Vec<_> = (0..4).map(|_| tab(&view, cx, &rig, true)).collect();
    assert_eq!(order, [Some(6), Some(4), Some(3), Some(6)]);
}

#[gpui::test]
fn tabindex_positive_comes_first_negative_is_skipped(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box"}],["c",4,"div",{"className":"box","tabIndex":2}],["c",5,"button",{"className":"box","tabIndex":-1}],
        ["c",6,"div",{"className":"box","tabIndex":"1"}],["c",7,"div",{"className":"box","tabIndex":0}],["c",8,"span",{"className":"box","tabIndex":2}],
        ["a",0,3],["a",0,4],["a",0,5],["a",0,6],["a",0,7],["a",0,8]]"#;
    let (view, cx, rig) = open(cx, batch);
    let order: Vec<_> = (0..6).map(|_| tab(&view, cx, &rig, false).unwrap()).collect();
    assert_eq!(order, [6, 4, 8, 3, 7, 6]);
    // From a node Tab does not stop at, focus moves on from its place in the document.
    for (shift, next) in [(false, 7), (true, 3)] {
        for op in rig.batch(r#"[["p",5,{"__focus":true},[]]]"#) {
            cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        }
        redraw(cx);
        assert_eq!(focused(&view, cx), Some(5));
        assert_eq!(tab(&view, cx, &rig, shift), Some(next));
    }
}

#[gpui::test]
fn tab_skips_disabled_inert_and_hidden(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box"}],
        ["c",4,"button",{"className":"box","disabled":true}],
        ["c",5,"fieldset",{"disabled":true}],["c",6,"input",{"className":"box"}],["a",5,6],
        ["c",7,"div",{"inert":true}],["c",8,"button",{"className":"box"}],["a",7,8],
        ["c",9,"button",{"className":"box hidden"}],
        ["c",10,"div",{"className":"hidden"}],["c",11,"button",{"className":"box"}],["a",10,11],
        ["c",12,"button",{"className":"box","__hidden":true}],
        ["c",13,"details",{}],["c",14,"summary",{"className":"box"}],["c",15,"button",{"className":"box"}],["a",13,14],["a",13,15],
        ["c",16,"dialog",{}],["c",17,"button",{"className":"box"}],["a",16,17],
        ["c",18,"button",{"className":"box invisible"}],
        ["c",19,"input",{"type":"hidden"}],
        ["c",20,"a",{"className":"box"}],
        ["c",21,"textarea",{"className":"box"}],
        ["c",22,"select",{"className":"box"}],
        ["a",0,3],["a",0,4],["a",0,5],["a",0,7],["a",0,9],["a",0,10],["a",0,12],["a",0,13],["a",0,16],["a",0,18],["a",0,19],["a",0,20],["a",0,21],["a",0,22]]"#;
    let (view, cx, rig) = open(cx, batch);
    let order: Vec<_> = (0..5).map(|_| tab(&view, cx, &rig, false).unwrap()).collect();
    assert_eq!(order, [3, 14, 21, 22, 3]);
}

#[gpui::test]
fn tab_focus_is_focus_visible(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box focus-visible:wide"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let width = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| {
        f32::from(view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().size.width)
    };
    let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
    assert_eq!(focused(&view, cx), Some(3));
    assert_eq!(width(&view, cx), 120.0, "a click shows no focus-visible style");
    cx.update(|window, app| window.blur(app));
    redraw(cx);
    assert_eq!(tab(&view, cx, &rig, false), Some(3));
    assert_eq!(width(&view, cx), 200.0, "Tab does");
}

#[gpui::test]
fn tab_scrolls_the_focused_node_into_view(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"scroller"}],["c",4,"button",{"className":"box"}],["c",5,"div",{"className":"spacer"}],
        ["c",6,"div",{}],["c",7,"button",{"className":"box"}],["a",6,7],["c",8,"div",{"className":"spacer"}],
        ["a",3,4],["a",3,5],["a",3,6],["a",3,8],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let bounds = |cx: &mut VisualTestContext, id| view.read_with(cx, |v, _| v.bounds_of(id)).unwrap();
    let shown = |cx: &mut VisualTestContext, id| {
        let (node, port) = (bounds(cx, id), bounds(cx, 3));
        node.top() >= port.top() && node.bottom() <= port.bottom()
    };
    assert!(!shown(cx, 7), "node 7 starts scrolled out of view");
    let top = bounds(cx, 4).top();
    assert_eq!(tab(&view, cx, &rig, false), Some(4));
    assert_eq!(bounds(cx, 4).top(), top, "a node in view does not scroll");
    assert_eq!(tab(&view, cx, &rig, false), Some(7));
    assert!(shown(cx, 7), "{:?}", bounds(cx, 7));
    assert_eq!(tab(&view, cx, &rig, false), Some(4));
    assert!(shown(cx, 4), "and back");
}

#[gpui::test]
fn tab_reaches_a_pointer_events_none_node(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box none"}],["c",4,"button",{"className":"box"}],["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    assert_eq!(tab(&view, cx, &rig, false), Some(3));
    assert_eq!(rig.events("focus").last().expect("a focus event")["target"], 3);
    assert_eq!(tab(&view, cx, &rig, false), Some(4));
}

#[gpui::test]
fn tab_sees_nodes_committed_with_it(cx: &mut TestAppContext) {
    // The keydown handler mounted a button: the same batch carries `__focusNext` and the node.
    let (view, cx, rig) = open(cx, r#"[["c",3,"button",{"className":"box"}],["a",0,3]]"#);
    assert_eq!(tab(&view, cx, &rig, false), Some(3));
    for op in rig.batch(r#"[["p",0,{"__focusNext":1},[]],["c",4,"button",{"className":"box"}],["a",0,4]]"#) {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    cx.run_until_parked();
    assert_eq!(focused(&view, cx), Some(4));
}

/// Tabs through a scroller's buttons 4, 5 and 6 and checks how far it is scrolled after each.
/// `batch`'s scroller is node 3; `left` measures along x.
fn assert_tab_scrolls(cx: &mut TestAppContext, batch: &str, left: bool, steps: &[(bool, u64, f32)]) {
    let (view, cx, rig) = open(cx, batch);
    let at = |cx: &mut VisualTestContext| {
        let origin = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().origin;
        f32::from(if left { origin.x } else { origin.y })
    };
    let start = at(cx);
    for &(shift, focus, scrolled) in steps {
        assert_eq!(tab(&view, cx, &rig, shift), Some(focus));
        assert_eq!(start - at(cx), scrolled, "after focusing node {focus}");
    }
}

/// Buttons at 0..40, 80..120 and 320..360 of a 90 px port: the 100 px box less the scrollbar that
/// the 200 px wide and high gaps cause.
const STOPS: [(bool, u64, f32); 6] = [
    // All of it shows: no scroll.
    (false, 4, 0.0),
    // Part of it shows: to the closest edge, here the bottom (or right) one.
    (false, 5, 30.0),
    // None of it shows: centred.
    (false, 6, 295.0),
    (true, 5, 55.0),
    // Part of it shows, past the start edge.
    (true, 4, 0.0),
    (false, 5, 30.0),
];

#[gpui::test]
fn tab_scrolls_only_as_far_as_needed(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"scroller"}],["c",4,"button",{"className":"item"}],["c",10,"div",{"className":"item"}],
        ["c",5,"button",{"className":"item"}],["c",11,"div",{"className":"gap-200"}],["c",6,"button",{"className":"item"}],["c",12,"div",{"className":"gap-200"}],
        ["a",3,4],["a",3,10],["a",3,5],["a",3,11],["a",3,6],["a",3,12],["a",0,3]]"#;
    assert_tab_scrolls(cx, batch, false, &STOPS);
}

#[gpui::test]
fn tab_scrolls_sideways_too(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"div",{"className":"scroller-x"}],["c",4,"button",{"className":"item"}],["c",10,"div",{"className":"item"}],
        ["c",5,"button",{"className":"item"}],["c",11,"div",{"className":"gap-200"}],["c",6,"button",{"className":"item"}],["c",12,"div",{"className":"gap-200"}],
        ["a",3,4],["a",3,10],["a",3,5],["a",3,11],["a",3,6],["a",3,12],["a",0,3]]"#;
    assert_tab_scrolls(cx, batch, true, &STOPS);
}

#[gpui::test]
fn tab_measures_the_scroll_port_inside_the_borders(cx: &mut TestAppContext) {
    // The port is 70 px (10..80), as the wide gap causes a scrollbar; button 5 is at 70..110 of
    // the box, so 30 px of it are outside.
    let batch = r#"[["c",3,"div",{"className":"scroller bordered"}],["c",4,"div",{"className":"gap-60"}],["c",5,"button",{"className":"item"}],
        ["c",11,"div",{"className":"gap-200"}],["a",3,4],["a",3,5],["a",3,11],["a",0,3]]"#;
    assert_tab_scrolls(cx, batch, false, &[(false, 5, 30.0)]);
}

#[gpui::test]
fn shift_tab_from_a_non_stop_ahead_of_the_page_goes_to_the_highest_tabindex(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box","tabIndex":-1}],["c",4,"button",{"className":"box","tabIndex":2}],
        ["c",5,"button",{"className":"box","tabIndex":1}],["c",6,"button",{"className":"box"}],["a",0,3],["a",0,4],["a",0,5],["a",0,6]]"#;
    let (view, cx, rig) = open(cx, batch);
    for op in rig.batch(r#"[["p",3,{"__focus":true},[]]]"#) {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    redraw(cx);
    assert_eq!(focused(&view, cx), Some(3));
    assert_eq!(tab(&view, cx, &rig, true), Some(4));
}

#[gpui::test]
fn only_the_first_summary_of_a_details_is_a_stop(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"details",{"open":true}],["c",4,"summary",{"className":"box"}],["c",5,"summary",{"className":"box"}],["a",3,4],["a",3,5],
        ["c",6,"summary",{"className":"box"}],["c",7,"button",{"className":"box"}],["a",0,3],["a",0,6],["a",0,7]]"#;
    let (view, cx, rig) = open(cx, batch);
    let order: Vec<_> = (0..3).map(|_| tab(&view, cx, &rig, false).unwrap()).collect();
    assert_eq!(order, [4, 7, 4]);
}

/// Button 3; group `g` (4, 5 checked, 6); group `h` (7 disabled, 8, 9, none checked); button 10.
const RADIOS: &str = r#"[["c",3,"button",{"className":"box"}],
    ["c",4,"input",{"type":"radio","name":"g","checked":false}],["c",5,"input",{"type":"radio","name":"g","checked":true}],["c",6,"input",{"type":"radio","name":"g","checked":false}],
    ["c",7,"input",{"type":"radio","name":"h","disabled":true}],["c",8,"input",{"type":"radio","name":"h"}],["c",9,"input",{"type":"radio","name":"h"}],
    ["c",10,"button",{"className":"box"}],["a",0,3],["a",0,4],["a",0,5],["a",0,6],["a",0,7],["a",0,8],["a",0,9],["a",0,10]]"#;

#[gpui::test]
fn a_radio_group_is_one_tab_stop(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, RADIOS);
    let order: Vec<_> = (0..5).map(|_| tab(&view, cx, &rig, false).unwrap()).collect();
    assert_eq!(order, [3, 5, 8, 10, 3], "the checked radio, or the first going forward");
    let order: Vec<_> = (0..4).map(|_| tab(&view, cx, &rig, true).unwrap()).collect();
    assert_eq!(order, [10, 9, 5, 3], "the checked radio, or the last going back");
    // From a radio that is not the group's stop, Tab leaves the whole group.
    for (shift, next) in [(false, 8), (true, 3)] {
        for op in rig.batch(r#"[["p",4,{"__focus":true},[]]]"#) {
            cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        }
        redraw(cx);
        assert_eq!(tab(&view, cx, &rig, shift), Some(next));
    }
}

#[gpui::test]
fn radios_of_one_name_in_two_forms_are_two_groups(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"form",{}],["c",4,"input",{"type":"radio","name":"g"}],["c",5,"input",{"type":"radio","name":"g"}],["a",3,4],["a",3,5],
        ["c",6,"form",{}],["c",7,"input",{"type":"radio","name":"g"}],["a",6,7],["c",8,"input",{"type":"radio"}],["c",9,"input",{"type":"radio"}],
        ["a",0,3],["a",0,6],["a",0,8],["a",0,9]]"#;
    let (view, cx, rig) = open(cx, batch);
    let order: Vec<_> = (0..5).map(|_| tab(&view, cx, &rig, false).unwrap()).collect();
    assert_eq!(order, [4, 7, 8, 9, 4], "radios without a name are each a stop");
    cx.simulate_keystrokes("down");
    redraw(cx);
    assert_eq!(focused(&view, cx), Some(5), "arrows stay in the form's group");
    cx.simulate_keystrokes("down");
    redraw(cx);
    assert_eq!(focused(&view, cx), Some(4));
}

#[gpui::test]
fn arrows_move_and_check_within_a_radio_group_skipping_disabled(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"radio","name":"g","onChange":true}],["c",4,"input",{"type":"radio","name":"g","disabled":true}],
        ["c",5,"input",{"type":"radio","name":"g","onChange":true}],["a",0,3],["a",0,4],["a",0,5]]"#;
    let (view, cx, rig) = open(cx, batch);
    assert_eq!(tab(&view, cx, &rig, false), Some(3));
    for (key, next) in [("right", 5), ("down", 3), ("left", 5), ("up", 3)] {
        cx.simulate_keystrokes(key);
        redraw(cx);
        assert_eq!(focused(&view, cx), Some(next), "{key}");
        let change = rig.events("change").pop().expect("a change");
        assert_eq!((change["target"].as_u64(), change["checked"].as_bool()), (Some(next), Some(true)), "{key}");
    }
}

#[gpui::test]
fn focus_visible_stays_until_the_pointer_presses(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"button",{"className":"box focus-visible:wide"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let width = |cx: &mut VisualTestContext| f32::from(view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().size.width);
    assert_eq!(tab(&view, cx, &rig, false), Some(3));
    assert_eq!(width(cx), 200.0);
    cx.simulate_mouse_move(off_the_node(), None, Modifiers::none());
    redraw(cx);
    assert_eq!(width(cx), 200.0, "moving the pointer keeps the ring");
    cx.simulate_click(off_the_node(), Modifiers::none());
    redraw(cx);
    assert_eq!(width(cx), 120.0, "a press removes it");
}

#[gpui::test]
fn a_radio_group_the_page_kept_shows_its_old_choice(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"radio","name":"g","checked":false,"onChange":true}],
        ["c",4,"input",{"type":"radio","name":"g","checked":true,"onChange":true}],["a",0,3],["a",0,4]]"#;
    let (view, cx, rig) = open(cx, batch);
    let click = |cx: &mut VisualTestContext, id| {
        let at = view.read_with(cx, |v, _| v.bounds_of(id)).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        redraw(cx);
    };
    click(cx, 3);
    for op in rig.batch(r#"[["p",3,{"__restoreChecked":false},[]]]"#) {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    redraw(cx);
    click(cx, 4);
    assert_eq!(rig.events("change").len(), 1, "4 shows checked again, so a click changes nothing: {:?}", rig.sent.borrow());
}

/// One frame, as a notify draws it: what can be reused is.
fn frame(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// The page commits `json`, and the view draws it: cached pieces hear what it touched.
fn commit(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig, json: &str) {
    let mut backend = NoWindows::default();
    rig.core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut backend);
    view.update(cx, |v, cx| v.batch_applied(&backend.2, Default::default(), cx));
    for op in backend.0 {
        cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
    }
    cx.run_until_parked();
}

/// The boxes of a dialog scroll as the page's do: one event a frame, with the new numbers, which the
/// page can read by then.
#[gpui::test]
fn scroll_events_come_from_raised_boxes_as_from_the_page(cx: &mut TestAppContext) {
    for (place, put) in places::places(3) {
        let (view, cx, rig) = open(cx, &SCROLLER.replace(r#"["a",0,3]"#, &put));
        frame(&view, cx);
        let at = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
        let scrolls = |rig: &Rig| {
            let events = rig.sent.borrow_mut().split_off(0);
            let scrolls = events.iter().filter(|e| e["type"] == "scroll");
            let seen = scrolls.map(|e| ["target", "scrollTop", "scrollHeight", "clientHeight"].map(|k| e[k].as_f64().unwrap()));
            (seen.collect::<Vec<_>>(), std::mem::take(&mut *rig.store_at_send.borrow_mut()))
        };
        assert_eq!(scrolls(&rig), (vec![], vec![]), "{place}: at rest");
        wheel_steps(cx, at, &[40., 40., 40.]);
        assert_eq!(scrolls(&rig), (vec![[3., 120., 1000., 100.]], vec![120.]), "{place}: the wheel");
        frame(&view, cx);
        assert_eq!(scrolls(&rig), (vec![], vec![]), "{place}: after the wheel");
        commit(&view, cx, &rig, r#"[["p",3,{"__scrollTop":300},[]]]"#);
        assert_eq!(scrolls(&rig), (vec![[3., 300., 1000., 100.]], vec![300.]), "{place}: scrollTop = 300");
        // The content shrinks under it.
        commit(&view, cx, &rig, r#"[["p",4,{"style":{"height":200}},[]]]"#);
        assert_eq!(scrolls(&rig), (vec![[3., 100., 200., 100.]], vec![100.]), "{place}: less content");
        // Then the window is idle.
        let draws = cx.update(|window, _| window.karui_draws());
        assert_eq!(cx.update(|window, app| window.simulate_next_frame(app)), 0, "{place}: asks for no frame");
        cx.run_until_parked();
        assert_eq!(cx.update(|window, _| window.karui_draws()), draws, "{place}");
    }
}

/// What an event that waits for the layout finds, in a dialog too.
#[gpui::test]
fn toggle_in_a_raised_box_finds_the_body_laid_out(cx: &mut TestAppContext) {
    for (place, put) in places::places(3) {
        let batch = format!(
            r#"[["c",3,"details",{{}}],["c",4,"summary",{{"className":"box"}}],["c",5,"div",{{"className":"box"}}],["a",3,4],["a",3,5],{put}]"#
        );
        let (view, cx, rig) = open(cx, &batch);
        let at = view.read_with(cx, |v, _| v.bounds_of(4)).unwrap().center();
        for _ in 0..2 {
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        }
        assert_eq!(*rig.body_visible.borrow(), [true, false], "{place}");
    }
}

/// Runs the frames the page asks for until it asks for none (a transition's, say).
fn run_frames(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(std::time::Duration::from_millis(16));
        if cx.update(|window, app| window.simulate_next_frame(app)) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    panic!("it asks for frames without end");
}

/// The `mouseenter`s and `mouseleave`s of node 3, put on the page by `put`, step by step.
fn hovers(cx: &mut TestAppContext, class: &str, put: &str) -> Vec<(&'static str, Vec<String>)> {
    let batch = format!(
        r#"[["c",2,"div",{{}}],["c",3,"div",{{"className":"box {class}","onMouseEnter":true,"onMouseLeave":true}}],["a",2,3],
        ["c",5,"div",{{"className":"box"}}],["c",4,"div",{{}}],["c",6,"div",{{}}],["a",6,2],["a",6,5],["a",6,4],{put}]"#
    );
    let (view, cx, rig) = open(cx, &batch);
    let mut heard = Vec::new();
    let mut hear = |step| {
        let events = rig.sent.borrow_mut().split_off(0);
        let hovers = events.iter().filter(|e| e["type"] == "mouseenter" || e["type"] == "mouseleave");
        heard.push((step, hovers.map(|e| format!("{} {}", e["type"].as_str().unwrap(), e["target"])).collect()));
    };
    let to = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        run_frames(cx);
        frame(&view, cx);
    };
    let batch = |cx: &mut VisualTestContext, json: &str| {
        commit(&view, cx, &rig, json);
        run_frames(cx);
    };
    to(cx, off_the_node());
    rig.sent.borrow_mut().clear();
    let on = view.read_with(cx, |v, _| v.bounds_of(3)).unwrap().center();
    to(cx, on);
    hear("on it");
    // Past the time a node that changed stays a piece of its own.
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    redraw(cx);
    run_frames(cx);
    to(cx, on + gpui::point(gpui::px(2.), gpui::px(1.)));
    hear("still on it");
    to(cx, off_the_node());
    hear("off it");
    to(cx, on);
    batch(cx, r#"[["a",4,3]]"#);
    hear("on it, and it moves away");
    batch(cx, r#"[["a",2,3]]"#);
    to(cx, on);
    hear("it comes back");
    batch(cx, r#"[["p",2,{"className":"hidden"},[]]]"#);
    to(cx, off_the_node());
    batch(cx, r#"[["p",2,{"className":""},[]]]"#);
    to(cx, on);
    hear("it hides, and is shown again");
    batch(cx, r#"[["r",2,3]]"#);
    to(cx, off_the_node());
    hear("it is removed");
    heard
}

#[gpui::test]
fn hovers_in_a_raised_box_pair_up_as_in_the_page(cx: &mut TestAppContext) {
    // The second one has a hover colour that fades in: it becomes a cached piece, and GPUI says again
    // that it is hovered.
    for class in ["", "bg-panel hover:bg-raised fades"] {
        let mut in_page = None;
        for (place, put) in places::places(6) {
            let heard = hovers(cx, class, &put);
            assert_eq!(heard[..3], [
                ("on it", vec!["mouseenter 3".to_owned()]),
                ("still on it", vec![]),
                ("off it", vec!["mouseleave 3".to_owned()]),
            ], "{place}, {class:?}");
            assert_eq!(&heard, in_page.get_or_insert_with(|| heard.clone()), "{place}, {class:?}");
        }
    }
}
