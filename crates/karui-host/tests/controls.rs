//! Checkbox, radio, password, number and range inputs, on GPUI's test platform.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{ClipboardItem, EntityInputHandler, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
use karui_host::text_input;
use karui_host::view::{EventSink, WindowView};
use karui_renderer::RendererOutput;
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":120},"height":{"px":40}}},
            "sr-only":{"variant":"base","order":2,"decl":{"display":"none"}},
            "w-116":{"variant":"base","order":3,"decl":{"width":{"px":116}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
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

struct Rig {
    sent: Rc<RefCell<Vec<Value>>>,
    core: Rc<RefCell<HostCore>>,
}

impl Rig {
    fn events(&self, kind: &str) -> Vec<Value> {
        self.sent.borrow().iter().filter(|e| e["type"] == kind).cloned().collect()
    }

    /// The page commits a batch; its focus and restore requests go to the view, as the real
    /// backend does.
    fn batch(&self, view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, json: &str) {
        let mut backend = NoWindows::default();
        self.core.borrow_mut().on_renderer_output(1, RendererOutput::Batch(json.into()), &mut backend);
        for op in backend.0 {
            cx.update(|window, app| view.update(app, |view, cx| view.node_focus(op, window, cx)));
        }
        redraw(cx);
    }
}

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// A frame boundary (the test platform has no frame loop): delivers next-frame callbacks.
fn next_frame(cx: &mut VisualTestContext) {
    cx.update(|window, app| window.simulate_next_frame(app));
    cx.run_until_parked();
}

fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext, Rig) {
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
    for _ in 0..2 {
        redraw(cx);
    }
    (view, cx, Rig { sent, core: page })
}

fn bounds(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> gpui::Bounds<gpui::Pixels> {
    view.read_with(cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} laid out"))
}

fn click(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) {
    let at = bounds(view, cx, id).center();
    cx.simulate_click(at, Modifiers::none());
}

#[gpui::test]
fn checkbox_click_sends_checked_true_then_controlled_false_reverts(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"checkbox","checked":false,"onChange":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    assert_eq!((f32::from(b.size.width), f32::from(b.size.height)), (16.0, 16.0), "an unstyled checkbox is 16 px");
    cx.simulate_click(b.center(), Modifiers::none());
    let changes = rig.events("change");
    assert_eq!(changes.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(changes[0]["target"], 3);
    assert_eq!(changes[0]["checked"], true);
    assert_eq!(view.read_with(cx, |v, _| v.checked_of(3)), Some(true), "the click shows at once");
    // The page kept `checked={false}`: it asks for the old state back, with no `checked` prop.
    rig.batch(&view, cx, r#"[["p",3,{"__restoreChecked":false},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.checked_of(3)), Some(false));
    // A second click asks for `true` again (not `false`: the box shows unchecked).
    cx.simulate_click(b.center(), Modifiers::none());
    assert_eq!(rig.events("change").last().unwrap()["checked"], true);
    // A page that accepts commits the prop; the box stays checked through the echo.
    rig.batch(&view, cx, r#"[["p",3,{"checked":true},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.checked_of(3)), Some(true));
}

#[gpui::test]
fn fast_double_click_on_a_controlled_checkbox_does_not_jump(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"checkbox","checked":false,"onChange":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_click(b.center(), Modifiers::none());
    let sent: Vec<Value> = rig.events("change").iter().map(|c| c["checked"].clone()).collect();
    assert_eq!(sent, [true, false]);
    // The page answers the first click late: the box is already past it and stays unchecked.
    rig.batch(&view, cx, r#"[["p",3,{"checked":true},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.checked_of(3)), Some(false));
    rig.batch(&view, cx, r#"[["p",3,{"checked":false},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.checked_of(3)), Some(false));
}

#[gpui::test]
fn label_click_toggles_wrapped_radio(cx: &mut TestAppContext) {
    // 3: a label around a hidden (`sr-only`) radio 4 and its text; 6: a label for radio 7 by id;
    // 8: a label around a visible checkbox 9.
    let batch = r#"[
        ["c",3,"label",{"className":"box"}],["c",4,"input",{"type":"radio","name":"g","className":"sr-only","checked":false,"onChange":true}],
        ["t",5,"Fast"],["a",3,4],["a",3,5],["a",0,3],
        ["c",6,"label",{"className":"box","htmlFor":"r2"}],["a",0,6],
        ["c",7,"input",{"type":"radio","name":"g","id":"r2","checked":false,"onChange":true}],["a",0,7],
        ["c",8,"label",{"className":"box"}],["c",9,"input",{"type":"checkbox","checked":false,"onChange":true}],["a",8,9],["a",0,8]
    ]"#;
    let (view, cx, rig) = open(cx, batch);
    click(&view, cx, 3);
    let changes = rig.events("change");
    assert_eq!(changes.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!((changes[0]["target"].clone(), changes[0]["checked"].clone()), (Value::from(4), Value::from(true)));
    // The page takes the choice.
    rig.batch(&view, cx, r#"[["p",4,{"checked":true},[]]]"#);
    // A checked radio clicked again does not change.
    click(&view, cx, 3);
    assert_eq!(rig.events("change").len(), 1);
    // `htmlFor` finds the radio by its id.
    click(&view, cx, 6);
    assert_eq!(rig.events("change").last().unwrap()["target"], 7);
    // The page moves the group's choice to 7; 4 follows its prop.
    rig.batch(&view, cx, r#"[["p",7,{"checked":true},[]],["p",4,{"checked":false},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| (v.checked_of(4), v.checked_of(7))), (Some(false), Some(true)));
    // A click on the checkbox itself inside its label toggles it once, not twice.
    click(&view, cx, 9);
    let to9: Vec<Value> = rig.events("change").into_iter().filter(|c| c["target"] == 9).collect();
    assert_eq!(to9.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(to9[0]["checked"], true);
}

#[gpui::test]
fn disabled_checkbox_ignores_clicks(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"label",{"className":"box"}],["c",4,"input",{"type":"checkbox","disabled":true,"checked":false,"onChange":true}],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    click(&view, cx, 4);
    click(&view, cx, 3);
    assert!(rig.events("change").is_empty(), "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn radio_arrows_move_focus_and_select_in_the_group(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"input",{"type":"radio","name":"g","checked":true,"onChange":true,"autoFocus":true}],["a",0,3],
        ["c",4,"input",{"type":"radio","name":"other","checked":false,"onChange":true}],["a",0,4],
        ["c",5,"input",{"type":"radio","name":"g","checked":false,"onChange":true}],["a",0,5]
    ]"#;
    let (_view, cx, rig) = open(cx, batch);
    assert_eq!(rig.events("focus").last().unwrap()["target"], 3);
    cx.simulate_keystrokes("down");
    redraw(cx);
    assert_eq!(rig.events("focus").last().unwrap()["target"], 5, "{:?}", rig.sent.borrow());
    let change = rig.events("change");
    assert_eq!(change.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!((change[0]["target"].clone(), change[0]["checked"].clone()), (Value::from(5), Value::from(true)));
    // Down from the last wraps to the first.
    cx.simulate_keystrokes("down");
    redraw(cx);
    assert_eq!(rig.events("focus").last().unwrap()["target"], 3);
}

#[gpui::test]
fn space_toggles_a_focused_checkbox(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"checkbox","checked":false,"onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    cx.simulate_keystrokes("space");
    assert_eq!(rig.events("change").last().expect("a change")["checked"], true);
}

#[gpui::test]
fn password_renders_bullets_and_blocks_copy(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"password","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("pässwd");
    assert_eq!(rig.events("input").last().unwrap()["value"], "pässwd");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("pässwd"));
    assert_eq!(view.read_with(cx, |v, cx| v.input_display(3, cx)).as_deref(), Some("••••••"));
    cx.update(|_, app| app.write_to_clipboard(ClipboardItem::new_string("before".into())));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let clip = cx.update(|_, app| app.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(clip.as_deref(), Some("before"), "copy is disabled");
    cx.simulate_keystrokes("ctrl-x");
    let clip = cx.update(|_, app| app.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(clip.as_deref(), Some("before"), "cut is disabled");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("pässwd"), "and cut removes nothing");
}

#[gpui::test]
fn number_input_rejects_letters_keeps_caret(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"number","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("1a2");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("12"));
    assert_eq!(view.read_with(cx, |v, cx| v.input_caret(3, cx)), Some(2));
    let values: Vec<Value> = rig.events("input").iter().map(|e| e["value"].clone()).collect();
    assert_eq!(values, ["1", "12"], "the letter sends nothing");
    // One leading minus and one point.
    cx.simulate_input("-.5.");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("12.5"));
    cx.simulate_keystrokes("home");
    cx.simulate_input("-");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("-12.5"));
}

#[gpui::test]
fn number_arrows_step_within_min_max(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"number","value":"14","min":"0","max":"20","step":"5","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_keystrokes("up");
    assert_eq!(rig.events("input").last().expect("an input")["value"], "15", "snaps to the step from min");
    cx.simulate_keystrokes("up up");
    assert_eq!(rig.events("input").last().unwrap()["value"], "20", "clamped to max");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("20"));
    cx.simulate_keystrokes("down");
    assert_eq!(rig.events("input").last().unwrap()["value"], "15");
}

#[gpui::test]
fn range_drag_snaps_to_step(cx: &mut TestAppContext) {
    // 116 px wide: the 16 px thumb leaves a 100 px track, so x - 8 is the value.
    let batch = r#"[["c",3,"input",{"type":"range","className":"w-116","min":"0","max":"100","step":"10","value":0,"onChange":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    let at = |x: f32| point(b.left() + px(8.0 + x), b.center().y);
    cx.simulate_mouse_down(at(23.0), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(48.0), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_move(at(67.0), Some(MouseButton::Left), Modifiers::none());
    next_frame(cx);
    cx.simulate_mouse_move(at(400.0), Some(MouseButton::Left), Modifiers::none());
    next_frame(cx);
    cx.simulate_mouse_up(at(400.0), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(10.0), None, Modifiers::none());
    next_frame(cx);
    let values: Vec<Value> = rig.events("input").iter().map(|e| e["value"].clone()).collect();
    assert_eq!(values, ["20", "70", "100"], "one per frame, snapped, clamped; none after release");
    assert!(rig.events("input").iter().all(|e| e["target"] == 3));
    assert_eq!(view.read_with(cx, |v, _| v.control_value(3)).as_deref(), Some("100"));
    // The page kept its value: the thumb goes back.
    rig.batch(&view, cx, r#"[["p",3,{"__restoreValue":"0"},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.control_value(3)).as_deref(), Some("0"));
}

#[gpui::test]
fn range_keys_step(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"range","min":"0","max":"1","step":"0.1","value":0.5,"onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (_view, cx, rig) = open(cx, batch);
    cx.simulate_keystrokes("right");
    assert_eq!(rig.events("input").last().expect("an input")["value"], "0.6");
    cx.simulate_keystrokes("end");
    next_frame(cx);
    assert_eq!(rig.events("input").last().unwrap()["value"], "1");
}

#[gpui::test]
fn number_field_ignores_ime_composition_and_filters_the_commit(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"number","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("1");
    let field = view.read_with(cx, |v, _| v.input_field(3)).expect("a text field");
    let text = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.input_text(3, cx)).unwrap();
    let marked = |cx: &mut VisualTestContext| {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.marked_text_range(window, cx)))
    };
    // A composition shows nothing in a number field and tells the page nothing.
    {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.replace_and_mark_text_in_range(None, "\u{3042}", None, window, cx)));
    }
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "1");
    assert_eq!(marked(cx), None);
    // Committing kana leaves the field as it was, unmarked, with no event.
    {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.replace_text_in_range(None, "\u{3042}", window, cx)));
    }
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "1");
    assert_eq!(marked(cx), None);
    // A full-width digit is normalised to its ASCII form.
    {
        let field = field.clone();
        cx.update(|window, app| {
            field.update(app, |input, cx| {
                input.replace_and_mark_text_in_range(None, "\u{ff11}", None, window, cx);
                input.replace_text_in_range(None, "\u{ff11}", window, cx);
            })
        });
    }
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "11");
    let values: Vec<String> = rig.events("input").iter().map(|e| e["value"].as_str().unwrap().to_owned()).collect();
    assert_eq!(values, ["1", "11"], "no input event carries rejected or composing text");
}

#[gpui::test]
fn number_field_rejects_a_point_before_the_minus(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"number","value":"-5","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_keystrokes("home");
    cx.simulate_input(".");
    cx.simulate_input("3");
    assert_eq!(view.read_with(cx, |v, cx| v.input_text(3, cx)).as_deref(), Some("-5"));
    assert!(rig.events("input").is_empty(), "{:?}", rig.sent.borrow());
}

#[gpui::test]
fn range_thumb_follows_the_pointer_when_max_is_off_the_step_grid(cx: &mut TestAppContext) {
    // min 0, max 95, step 10: the track ends at 90.
    let batch = r#"[["c",3,"input",{"type":"range","className":"w-116","min":"0","max":"95","step":"10","value":0,"onChange":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    let at = |f: f32| point(b.left() + px(8.0 + 100.0 * f), b.center().y);
    cx.simulate_mouse_down(at(0.9), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(0.9), MouseButton::Left, Modifiers::none());
    redraw(cx);
    assert_eq!(rig.events("input").last().expect("an input")["value"], "80");
    let thumb = view.read_with(cx, |v, _| v.range_thumb(3)).unwrap();
    assert!((thumb - 0.9).abs() <= 1.0 / 18.0, "the thumb is drawn under the pointer: {thumb}");
    next_frame(cx);
    cx.simulate_mouse_down(at(1.0), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(1.0), MouseButton::Left, Modifiers::none());
    redraw(cx);
    assert_eq!(rig.events("input").last().unwrap()["value"], "90");
    assert_eq!(view.read_with(cx, |v, _| v.range_thumb(3)), Some(1.0));
}
