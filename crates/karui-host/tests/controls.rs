//! Checkbox, radio, password, number and range inputs and textareas, on GPUI's test platform.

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
            "sr-only":{"variant":"base","order":2,"decl":{"srOnly":true}},
            "has-[:focus-visible]:outline-2":{"variant":"has-focus-visible","order":8,"decl":{"outlineStyle":"solid","outlineWidth":2,"outlineColor":[1,0,0,1]}},
            "m-20":{"variant":"base","order":9,"decl":{"marginTop":{"px":20},"marginLeft":{"px":20}}},
            "w-116":{"variant":"base","order":3,"decl":{"width":{"px":116}}},
            "far":{"variant":"base","order":5,"decl":{"width":{"px":120},"height":{"px":40},"marginLeft":{"px":300}}},
            "low":{"variant":"base","order":6,"decl":{"width":{"px":120},"height":{"px":40},"marginTop":{"px":1000}}},
            "ta":{"variant":"base","order":4,"decl":{"width":{"px":120}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

#[derive(Default)]
struct NoWindows(Vec<NodeFocus>);

impl WindowBackend for NoWindows {
    fn node_focus(&mut self, _: karui_host::commands::PageKey, op: NodeFocus) {
        self.0.push(op);
    }
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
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
        self.core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), RendererOutput::Batch(json.into()), &mut backend);
        // In one update, as the backend's `drain`: nothing is drawn between two requests.
        cx.update(|window, app| view.update(app, |view, cx| backend.0.into_iter().for_each(|op| view.node_focus(op, window, cx))));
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

/// The text of field `id`.
fn text_of(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> String {
    view.read_with(cx, |v, cx| v.input_text(id, cx)).expect("a text field")
}

fn caret_of(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> usize {
    view.read_with(cx, |v, cx| v.input_caret(id, cx)).expect("a text field")
}

#[gpui::test]
fn textarea_enter_inserts_newline(cx: &mut TestAppContext) {
    let batch = r#"[["c",2,"form",{"onSubmit":true}],["c",3,"textarea",{"className":"ta","value":"","onChange":true,"autoFocus":true}],["a",2,3],["a",0,2]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("ab");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("c");
    cx.simulate_keystrokes("shift-enter");
    redraw(cx);
    assert_eq!(text_of(&view, cx, 3), "ab\nc\n");
    assert_eq!(caret_of(&view, cx, 3), 5);
    let values: Vec<Value> = rig.events("input").iter().map(|e| e["value"].clone()).collect();
    assert_eq!(values, ["a", "ab", "ab\n", "ab\nc", "ab\nc\n"], "Enter is an edit the page hears");
    assert!(rig.events("submit").is_empty(), "Enter in a textarea never submits: {:?}", rig.sent.borrow());
    // Backspace over the line break joins the lines; Left crosses it.
    cx.simulate_keystrokes("backspace left left");
    cx.simulate_input("X");
    assert_eq!(text_of(&view, cx, 3), "abX\nc");
}

#[gpui::test]
fn textarea_down_moves_by_visual_line(cx: &mut TestAppContext) {
    // A 120 px box: the first (logical) line of 60 letters wraps over several visual rows.
    let long = "a".repeat(60);
    let batch = format!(
        r#"[["c",3,"textarea",{{"className":"ta","value":"{long}\nbb","onChange":true,"autoFocus":true}}],["a",0,3]]"#
    );
    let (view, cx, _rig) = open(cx, &batch);
    cx.simulate_keystrokes("ctrl-home");
    assert_eq!(caret_of(&view, cx, 3), 0);
    cx.simulate_keystrokes("down");
    let row = caret_of(&view, cx, 3);
    assert!(row > 0 && row < 60, "Down goes to the next visual row of the wrapped line, not the next line: {row}");
    // Down again goes one more row; Up comes back the same way.
    cx.simulate_keystrokes("down");
    let second = caret_of(&view, cx, 3);
    assert_eq!(second, (2 * row).min(60), "rows are the same width");
    cx.simulate_keystrokes("up up");
    assert_eq!(caret_of(&view, cx, 3), 0);
    // End goes to the end of the visual row (the caret stays drawn on that row), Home back to its
    // start.
    cx.simulate_keystrokes("down end");
    assert_eq!(caret_of(&view, cx, 3), 2 * row, "End inside a word broken at the wrap goes to the row's true end");
    cx.simulate_keystrokes("home");
    assert_eq!(caret_of(&view, cx, 3), row);
    // Past the last row: the end of the text. Past the first: its start.
    cx.simulate_keystrokes("pagedown pagedown pagedown pagedown");
    assert_eq!(caret_of(&view, cx, 3), 63);
    cx.simulate_keystrokes("up");
    assert!(caret_of(&view, cx, 3) < 60, "Up from the last line lands in the wrapped line above");
    cx.simulate_keystrokes("shift-up");
    let field = view.read_with(cx, |v, _| v.input_field(3)).unwrap();
    let selection = field.read_with(cx, |f, _| f.selection_utf16());
    assert!(!selection.is_empty(), "Shift+Up selects: {selection:?}");
    cx.simulate_keystrokes("ctrl-end");
    assert_eq!(caret_of(&view, cx, 3), 63);
}

#[gpui::test]
fn textarea_controlled_rewrite_keeps_caret(cx: &mut TestAppContext) {
    // The page uppercases what each `input` event carries, and answers three keys late: the
    // field must never drop a typed character or move the caret off the end.
    let batch = r#"[["c",3,"textarea",{"className":"ta","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let keys = "abcdefghijklmnopqrst";
    let answer = |n: usize, view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| {
        let event = rig.events("input")[n].clone();
        let value = event["value"].as_str().unwrap().to_uppercase();
        let seq = event["seq"].as_u64().expect("text field input events are numbered");
        rig.batch(view, cx, &format!(r#"[["p",3,{{"value":"{value}","__answer":{seq}}},[]]]"#));
    };
    for (i, key) in keys.chars().enumerate() {
        cx.simulate_input(&key.to_string());
        if i >= 3 {
            answer(i - 3, &view, cx);
        }
        let text = text_of(&view, cx, 3);
        assert_eq!(text.len(), i + 1, "nothing typed is lost: {text:?}");
        assert_eq!(text.to_lowercase(), keys[..=i]);
        assert_eq!(caret_of(&view, cx, 3), i + 1, "the caret stays at the end of {text:?}");
    }
    for n in keys.len() - 3..keys.len() {
        answer(n, &view, cx);
        assert_eq!(caret_of(&view, cx, 3), keys.len());
    }
    assert_eq!(text_of(&view, cx, 3), keys.to_uppercase());
    // Typing after the page caught up starts from its text.
    cx.simulate_input("u");
    assert_eq!(rig.events("input").last().unwrap()["value"], "ABCDEFGHIJKLMNOPQRSTu");
}

#[gpui::test]
fn textarea_rejected_key_while_ahead_keeps_later_keys(cx: &mut TestAppContext) {
    // A page that refuses a key (a digit-only field) answers with the old value for its event.
    let batch = r#"[["c",3,"textarea",{"className":"ta","value":"12","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("x");
    cx.simulate_input("3");
    let seqs: Vec<u64> = rig.events("input").iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"__restoreValue":"12","__answer":{}}},[]]]"#, seqs[0]));
    assert_eq!(text_of(&view, cx, 3), "123");
    assert_eq!(caret_of(&view, cx, 3), 3);
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"value":"123","__answer":{}}},[]]]"#, seqs[1]));
    assert_eq!(text_of(&view, cx, 3), "123");
    // A value the page sets on its own replaces the text.
    rig.batch(&view, cx, r#"[["p",3,{"value":"done"},[]]]"#);
    assert_eq!(text_of(&view, cx, 3), "done");
}

#[gpui::test]
fn textarea_paste_normalises_crlf_and_rows_set_the_height(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"textarea",{"className":"ta","value":"","onChange":true,"autoFocus":true}],["a",0,3],
        ["c",4,"textarea",{"className":"ta","rows":4,"value":"","onChange":true}],["a",0,4],
        ["c",5,"input",{"className":"ta","value":"","onChange":true}],["a",0,5]
    ]"#;
    let (view, cx, _rig) = open(cx, batch);
    cx.update(|_, app| app.write_to_clipboard(ClipboardItem::new_string("one\r\ntwo\rthree\n".into())));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text_of(&view, cx, 3), "one\ntwo\nthree\n");
    // A single-line field keeps its paste behaviour: line breaks become spaces.
    click(&view, cx, 5);
    cx.update(|_, app| app.write_to_clipboard(ClipboardItem::new_string("a\nb".into())));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(text_of(&view, cx, 5), "a b");
    let (two, four) = (bounds(&view, cx, 3).size.height, bounds(&view, cx, 4).size.height);
    assert!(f32::from(two) > 0.0);
    assert!((f32::from(four) - 2.0 * f32::from(two)).abs() < 1.0, "rows=4 is twice the default 2 rows: {two:?} {four:?}");
}

#[gpui::test]
fn textarea_50k_chars_edits_under_16ms(cx: &mut TestAppContext) {
    // HML's raw config editor: a controlled textarea over a config file tens of KB long.
    let line = format!("{}\\n", "k".repeat(79));
    let value = line.repeat(625);
    let batch = format!(r#"[["c",3,"textarea",{{"className":"ta","value":"{value}","onChange":true,"autoFocus":true}}],["a",0,3]]"#);
    let (view, cx, rig) = open(cx, &batch);
    assert_eq!(text_of(&view, cx, 3).len(), 50_000);
    let mut times = Vec::new();
    for i in 0..15 {
        let start = std::time::Instant::now();
        cx.simulate_input("x");
        // The page accepts the key: its echo is part of handling it.
        let event = rig.events("input").last().unwrap().clone();
        let seq = event["seq"].as_u64().unwrap();
        let echoed = serde_json::to_string(&event["value"]).unwrap();
        rig.batch(&view, cx, &format!(r#"[["p",3,{{"value":{echoed},"__answer":{seq}}},[]]]"#));
        let took = start.elapsed();
        if i >= 5 {
            times.push(took);
        }
    }
    assert_eq!(text_of(&view, cx, 3).len(), 50_015);
    times.sort();
    let median = times[times.len() / 2];
    eprintln!("50k textarea keystroke: median {median:?}, max {:?}", times.last().unwrap());
    if !cfg!(debug_assertions) {
        assert!(median < std::time::Duration::from_millis(16), "a keystroke took {median:?}");
    }
    // The caret is at the end, so the field scrolled to it.
    let field = view.read_with(cx, |v, _| v.input_field(3)).unwrap();
    assert!(field.read_with(cx, |f, _| f.scroll_top()) > px(0.), "the box scrolls to the caret");
}

#[gpui::test]
fn textarea_click_below_the_last_line_goes_to_the_end(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"textarea",{"className":"ta","rows":6,"value":"ab\ncd","onChange":true}],["a",0,3]]"#;
    let (view, cx, _rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    cx.simulate_click(point(b.left() + px(2.), b.bottom() - px(2.)), Modifiers::none());
    assert_eq!(caret_of(&view, cx, 3), 5, "a click under the text puts the caret at its end, not at the last line's start");
    // A drag that ends under the text selects to the end.
    cx.simulate_click(point(b.left() + px(1.), b.top() + px(2.)), Modifiers::none());
    assert_eq!(caret_of(&view, cx, 3), 0);
    let field = view.read_with(cx, |v, _| v.input_field(3)).unwrap();
    cx.simulate_mouse_down(point(b.left() + px(1.), b.top() + px(2.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(b.left() + px(3.), b.bottom() - px(2.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(point(b.left() + px(3.), b.bottom() - px(2.)), MouseButton::Left, Modifiers::none());
    assert_eq!(field.read_with(cx, |f, _| f.selection_utf16()), 0..5);
}

#[gpui::test]
fn textarea_vertical_moves_and_clicks_keep_to_short_wrapped_rows(cx: &mut TestAppContext) {
    // Word wrap makes ragged rows: a long word, a short one, a long one. The middle row is short,
    // so a column past its end lands at its end (a soft wrap), which must stay on that row.
    let text = "aaaaaaaaaaaaa bbbb ccccccccccccc";
    let batch = format!(r#"[["c",3,"textarea",{{"className":"ta","rows":6,"value":"{text}","onChange":true,"autoFocus":true}}],["a",0,3]]"#);
    let (view, cx, _rig) = open(cx, &batch);
    cx.simulate_keystrokes("ctrl-home end");
    let first_end = caret_of(&view, cx, 3);
    assert!(first_end >= 13 && first_end < 19, "End of the first row: {first_end}");
    cx.simulate_keystrokes("down");
    let short_end = caret_of(&view, cx, 3);
    assert!(short_end > first_end && short_end <= 19, "Down lands at the end of the short row: {short_end}");
    // Up comes back to the first row (a caret drawn a row too low would stay put).
    cx.simulate_keystrokes("up");
    assert_eq!(caret_of(&view, cx, 3), first_end);
    // Down twice: the short row, then the last row (not skipping it, not stuck).
    cx.simulate_keystrokes("down down");
    let last = caret_of(&view, cx, 3);
    assert!(last > 19, "the second Down reaches the last row: {last}");
    // Home there goes to the start of the last row; a click right of the short row's text puts
    // the caret at that row's end, and Home then goes to the short row's start.
    cx.simulate_keystrokes("home");
    let last_start = caret_of(&view, cx, 3);
    let b = bounds(&view, cx, 3);
    let field = view.read_with(cx, |v, _| v.input_field(3)).unwrap();
    let lh = f32::from(b.size.height) / 6.0;
    cx.simulate_click(point(b.right() - px(2.), b.top() + px(lh * 1.5)), Modifiers::none());
    let clicked = caret_of(&view, cx, 3);
    assert_eq!(clicked, last_start, "the end of the short row is the wrap before the last row");
    cx.simulate_keystrokes("home");
    let short_start = caret_of(&view, cx, 3);
    // (The first row's end is the wrap the short row starts at.)
    assert!(short_start == first_end && short_start < clicked, "Home stays on the short row: {short_start}");
    assert!(field.read_with(cx, |f, _| f.selection_utf16()).is_empty());
}

#[gpui::test]
fn textarea_second_sync_commit_answer_shows_while_typing_ahead(cx: &mut TestAppContext) {
    // One `input` event, two synchronous commits (the handler's, then a layout effect's): both
    // answer the same number, and two more keys are in flight.
    let batch = r#"[["c",3,"textarea",{"className":"ta","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("x");
    cx.simulate_input("a");
    cx.simulate_input("b");
    let seq = rig.events("input")[0]["seq"].as_u64().unwrap();
    rig.batch(
        &view,
        cx,
        &format!(r#"[["p",3,{{"value":"X","__answer":{seq}}},[]],["p",3,{{"value":"Xy","__answer":{seq}}},[]]]"#),
    );
    redraw(cx);
    assert_eq!(text_of(&view, cx, 3), "Xyab");
    assert_eq!(caret_of(&view, cx, 3), 4);
    // With nothing typed ahead the caret ends up after what the second answer appended.
    let answer = |value: &str, seq: u64| format!(r#"["p",3,{{"value":"{value}","__answer":{seq}}},[]]"#);
    let seqs: Vec<u64> = rig.events("input").iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    rig.batch(&view, cx, &format!("[{},{}]", answer("Xya", seqs[1]), answer("Xyab", seqs[2])));
    cx.simulate_input("c");
    let seq = rig.events("input").last().unwrap()["seq"].as_u64().unwrap();
    rig.batch(&view, cx, &format!("[{},{}]", answer("XyabC", seq), answer("XyabC!", seq)));
    assert_eq!(text_of(&view, cx, 3), "XyabC!");
    assert_eq!(caret_of(&view, cx, 3), 6);
}

#[gpui::test]
fn answer_that_appends_moves_caret_after_it(cx: &mut TestAppContext) {
    // A date field that formats `12` as `12/`, answering before the next key.
    let batch = r#"[["c",3,"input",{"value":"1","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("2");
    let seq = rig.events("input")[0]["seq"].as_u64().unwrap();
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"value":"12/","__answer":{seq}}},[]]]"#));
    assert_eq!(caret_of(&view, cx, 3), 3);
    cx.simulate_input("3");
    assert_eq!(text_of(&view, cx, 3), "12/3");
    assert_eq!(caret_of(&view, cx, 3), 4);
}

#[gpui::test]
fn answer_that_appends_with_typing_ahead(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"value":"1","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("2");
    cx.simulate_input("3");
    let seq = rig.events("input")[0]["seq"].as_u64().unwrap();
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"value":"12/","__answer":{seq}}},[]]]"#));
    assert_eq!(text_of(&view, cx, 3), "12/3");
    assert_eq!(caret_of(&view, cx, 3), 4);
}

#[gpui::test]
fn textarea_crlf_prop_restore_keeps_typed_ahead_keys(cx: &mut TestAppContext) {
    // The page's value has CRLF; the field holds LF. A refused key while ahead must not make the
    // next frame think the prop changed (which would drop the key typed after it).
    let batch = r#"[["c",3,"textarea",{"className":"ta","value":"a\r\nb","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    assert_eq!(text_of(&view, cx, 3), "a\nb");
    cx.simulate_input("!");
    cx.simulate_input("c");
    let seqs: Vec<u64> = rig.events("input").iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"__restoreValue":"a\nb","__answer":{}}},[]]]"#, seqs[0]));
    redraw(cx);
    assert_eq!(text_of(&view, cx, 3), "a\nbc");
    rig.batch(&view, cx, &format!(r#"[["p",3,{{"value":"a\r\nbc","__answer":{}}},[]]]"#, seqs[1]));
    redraw(cx);
    assert_eq!(text_of(&view, cx, 3), "a\nbc");
    assert_eq!(caret_of(&view, cx, 3), 4);
}

#[gpui::test]
fn uncontrolled_textarea_events_are_not_numbered(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"textarea",{"className":"ta","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    cx.simulate_input("hi");
    assert_eq!(text_of(&view, cx, 3), "hi");
    let events = rig.events("input");
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| e.get("seq").is_none()), "nothing answers an uncontrolled field: {events:?}");
}

#[gpui::test]
fn input_controlled_rewrite_keeps_caret_while_ahead(cx: &mut TestAppContext) {
    // The same flow for a single-line field: the page uppercases, two keys late.
    let batch = r#"[["c",3,"input",{"value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let keys = "abcdefghij";
    let answer = |n: usize, view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| {
        let event = rig.events("input")[n].clone();
        let value = event["value"].as_str().unwrap().to_uppercase();
        let seq = event["seq"].as_u64().expect("numbered");
        rig.batch(view, cx, &format!(r#"[["p",3,{{"value":"{value}","__answer":{seq}}},[]]]"#));
    };
    for (i, key) in keys.chars().enumerate() {
        cx.simulate_input(&key.to_string());
        if i >= 2 {
            answer(i - 2, &view, cx);
        }
        assert_eq!(text_of(&view, cx, 3).to_lowercase(), keys[..=i]);
        assert_eq!(caret_of(&view, cx, 3), i + 1);
    }
    answer(keys.len() - 2, &view, cx);
    answer(keys.len() - 1, &view, cx);
    assert_eq!(text_of(&view, cx, 3), keys.to_uppercase());
    assert_eq!(caret_of(&view, cx, 3), keys.len());
}

// ---- select and option ----

const SELECT: &str = r#"[
    ["c",3,"select",{"className":"box","value":"b","onChange":true}],
    ["c",4,"option",{"value":"a"}],["t",14,"Alpha"],["a",4,14],
    ["c",5,"option",{"value":"b"}],["t",15,"Bravo"],["a",5,15],
    ["c",6,"option",{"value":"c","disabled":true}],["t",16,"Charlie"],["a",6,16],
    ["c",7,"option",{"value":"d"}],["t",17,"Delta"],["a",7,17],
    ["a",3,4],["a",3,5],["a",3,6],["a",3,7],["a",0,3]
]"#;

fn click_option(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, index: usize) {
    let at = view.read_with(cx, |v, _| v.select_option_center(index)).expect("popup row");
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
}

#[gpui::test]
fn select_click_opens_popup_listing_options(cx: &mut TestAppContext) {
    let (view, cx, _rig) = open(cx, SELECT);
    assert_eq!(view.read_with(cx, |v, _| v.select_label(3)).as_deref(), Some("Bravo"), "the controlled value picks the shown option");
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    click(&view, cx, 3);
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)));
    let listed = view.read_with(cx, |v, _| v.select_popup_options(3)).unwrap();
    let want = |l: &str, v: &str, d: bool| (l.to_owned(), v.to_owned(), d);
    assert_eq!(listed, vec![want("Alpha", "a", false), want("Bravo", "b", false), want("Charlie", "c", true), want("Delta", "d", false)]);
    let select = bounds(&view, cx, 3);
    let popup = view.read_with(cx, |v, _| v.select_popup_bounds()).expect("the popup was drawn");
    assert!(popup.top() >= select.bottom(), "below the select: {popup:?} vs {select:?}");
    assert_eq!(popup.left(), select.left());
}

#[gpui::test]
fn choosing_option_sends_change_with_value(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    click_option(&view, cx, 3);
    let changes = rig.events("change");
    assert_eq!(changes.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!((changes[0]["target"].clone(), changes[0]["value"].clone()), (Value::from(3), Value::from("d")));
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)), "choosing closes the popup");
    assert_eq!(view.read_with(cx, |v, _| v.select_label(3)).as_deref(), Some("Delta"), "shown at once");
    // The page kept `value="b"`: the box shows Bravo again.
    rig.batch(&view, cx, r#"[["p",3,{"__restoreValue":"b"},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.select_value(3)).as_deref(), Some("b"));
    // A page that accepts commits the prop; it stays through the echo.
    click(&view, cx, 3);
    redraw(cx);
    click_option(&view, cx, 0);
    assert_eq!(rig.events("change").last().unwrap()["value"], "a");
    rig.batch(&view, cx, r#"[["p",3,{"value":"a"},[]]]"#);
    assert_eq!(view.read_with(cx, |v, _| v.select_value(3)).as_deref(), Some("a"));
    // Choosing what is shown is no change.
    let before = rig.events("change").len();
    click(&view, cx, 3);
    redraw(cx);
    click_option(&view, cx, 0);
    assert_eq!(rig.events("change").len(), before);
}

#[gpui::test]
fn disabled_option_not_choosable(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    click_option(&view, cx, 2);
    assert!(rig.events("change").is_empty(), "{:?}", rig.sent.borrow());
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)), "the popup stays open");
    // Arrow keys skip it: from Bravo, Down lands on Delta.
    cx.simulate_keystrokes("down");
    assert_eq!(view.read_with(cx, |v, _| v.select_active()), Some(3));
}

#[gpui::test]
fn disabled_select_does_not_open(cx: &mut TestAppContext) {
    let disabled = SELECT.replace(r#""className":"box","value":"b""#, r#""className":"box","disabled":true,"value":"b""#);
    let (view, cx, rig) = open(cx, &disabled);
    click(&view, cx, 3);
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    cx.simulate_keystrokes("down");
    assert!(rig.events("change").is_empty());
}

#[gpui::test]
fn escape_closes_popup_without_change(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    cx.simulate_keystrokes("down escape");
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    assert!(rig.events("change").is_empty(), "{:?}", rig.sent.borrow());
    assert_eq!(view.read_with(cx, |v, _| v.select_value(3)).as_deref(), Some("b"));
    let keys: Vec<Value> = rig.events("keydown");
    assert!(keys.is_empty(), "the open popup took the keys: {keys:?}");
    // Closed, Escape goes to the page (an enclosing dialog closes on it).
    cx.simulate_keystrokes("escape");
    assert_eq!(rig.events("keydown").len(), 1);
}

#[gpui::test]
fn outside_press_closes_popup_and_reaches_the_page(cx: &mut TestAppContext) {
    let batch = SELECT.replace(r#"["a",0,3]"#, r#"["c",8,"div",{"className":"far","onMouseDown":true}],["a",0,3],["a",0,8]"#);
    let (view, cx, rig) = open(cx, &batch);
    click(&view, cx, 3);
    redraw(cx);
    let at = bounds(&view, cx, 8).center();
    assert!(view.read_with(cx, |v, _| v.select_popup_bounds()).is_some_and(|p| !p.contains(&at)), "test setup: node 8 is outside the popup");
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    assert!(rig.events("change").is_empty());
    assert!(!rig.events("mousedown").is_empty(), "the press reached the page: {:?}", rig.sent.borrow());
}

/// The page listens for `mousedown` (an open menu does), so the press's focus change waits for
/// its answer, which may come after the click: the popup opens all the same, and stays.
#[gpui::test]
fn click_opens_the_popup_before_the_page_answers_the_press(cx: &mut TestAppContext) {
    let batch = SELECT.replace(r#"["a",0,3]"#, r#"["a",0,3],["l","mousedown",true]"#);
    let (view, cx, rig) = open(cx, &batch);
    click(&view, cx, 3);
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)), "open before the answer");
    let press = rig.events("mousedown").last().and_then(|e| e["press"].as_u64()).expect("a numbered press");
    cx.update(|window, app| view.update(app, |view, cx| view.node_focus(NodeFocus::Press(press, false), window, cx)));
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)), "open after it");
    assert_eq!(cx.update(|window, app| view.read(app).focused(window, app)), Some(3));
}

#[gpui::test]
fn arrow_down_on_closed_select_changes_value(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    cx.simulate_keystrokes("down");
    // Charlie is disabled: Down from Bravo goes to Delta.
    let changes = rig.events("change");
    assert_eq!(changes.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!((changes[0]["target"].clone(), changes[0]["value"].clone()), (Value::from(3), Value::from("d")));
    cx.simulate_keystrokes("up");
    assert_eq!(rig.events("change").last().unwrap()["value"], "b");
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    // Space opens it.
    cx.simulate_keystrokes("space");
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)));
}

/// A select (id 3, optional extra props) with options 100.. of the given (value, text) pairs.
fn select_with(options: &[(&str, &str)], props: &str) -> String {
    let mut ops = vec![format!(r#"["c",3,"select",{{{props}"onChange":true}}]"#)];
    for (i, (value, text)) in options.iter().enumerate() {
        let (o, t) = (100 + 2 * i, 101 + 2 * i);
        ops.push(format!(r#"["c",{o},"option",{{"value":"{value}"}}],["t",{t},"{text}"],["a",{o},{t}],["a",3,{o}]"#));
    }
    // In a row, as HML puts them: a select shrink-wraps its widest option.
    ops.push(r#"["c",9,"div",{}],["a",9,3],["a",0,9]"#.into());
    format!("[{}]", ops.join(","))
}

#[gpui::test]
fn select_box_and_popup_fit_the_widest_label(cx: &mut TestAppContext) {
    let options = [("n", "0.4.2 (newest) (installed)"), ("o", "0.4.1"), ("p", "0.4.0")];
    let (view, cx, rig) = open(cx, &select_with(&options, r#""value":"o","#));
    let short = bounds(&view, cx, 3).size.width;
    click(&view, cx, 3);
    redraw(cx);
    click_option(&view, cx, 0);
    rig.batch(&view, cx, r#"[["p",3,{"value":"n"},[]]]"#);
    assert_eq!(bounds(&view, cx, 3).size.width, short, "the box does not change width with the choice");
    click(&view, cx, 3);
    redraw(cx);
    let popup = view.read_with(cx, |v, _| v.select_popup_bounds()).unwrap();
    assert!(popup.size.width >= short, "popup {popup:?} at least as wide as the box {short:?}");
    assert!(f32::from(short) > 100.0, "the box holds the 26-character label: {short:?}");
}

#[gpui::test]
fn select_removed_hidden_or_disabled_while_open_closes_the_popup(cx: &mut TestAppContext) {
    for change in [r#"["r",0,3]"#, r#"["p",3,{"__hidden":true},[]]"#, r#"["p",3,{"disabled":true},[]]"#] {
        let (view, cx, rig) = open(cx, SELECT);
        click(&view, cx, 3);
        redraw(cx);
        assert!(view.read_with(cx, |v, _| v.select_is_open(3)), "{change}");
        rig.batch(&view, cx, &format!("[{change}]"));
        redraw(cx);
        assert!(!view.read_with(cx, |v, _| v.select_is_open(3)), "closed by {change}");
        assert!(view.read_with(cx, |v, _| v.select_popup_bounds()).is_none(), "{change}");
    }
}

#[gpui::test]
fn select_in_a_disabled_fieldset_does_not_open(cx: &mut TestAppContext) {
    let batch = SELECT.replace(r#"["a",0,3]"#, r#"["c",8,"fieldset",{"disabled":true}],["a",8,3],["a",0,8]"#);
    let (view, cx, rig) = open(cx, &batch);
    click(&view, cx, 3);
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    cx.simulate_keystrokes("down");
    assert!(rig.events("change").is_empty());
}

#[gpui::test]
fn option_list_changing_while_open_keeps_the_popup_usable(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    cx.simulate_keystrokes("end");
    assert_eq!(view.read_with(cx, |v, _| v.select_active()), Some(3));
    // Options c and d go: the active index 3 is out of range.
    rig.batch(&view, cx, r#"[["r",3,6],["r",3,7]]"#);
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)));
    assert_eq!(view.read_with(cx, |v, _| v.select_popup_options(3)).unwrap().len(), 2);
    assert_eq!(view.read_with(cx, |v, _| v.select_active()), None, "the stale index is dropped");
    cx.simulate_keystrokes("enter");
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)), "Enter closes it");
    assert!(rig.events("change").is_empty());
    click(&view, cx, 3);
    redraw(cx);
    cx.simulate_keystrokes("home enter");
    redraw(cx);
    assert_eq!(rig.events("change").last().unwrap()["value"], "a");
}

#[gpui::test]
fn enter_space_home_end_work_inside_the_popup(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, SELECT);
    click(&view, cx, 3);
    redraw(cx);
    cx.simulate_keystrokes("home");
    assert_eq!(view.read_with(cx, |v, _| v.select_active()), Some(0));
    cx.simulate_keystrokes("end");
    assert_eq!(view.read_with(cx, |v, _| v.select_active()), Some(3));
    cx.simulate_keystrokes("enter");
    redraw(cx);
    assert_eq!(rig.events("change").last().unwrap()["value"], "d");
    assert!(!view.read_with(cx, |v, _| v.select_is_open(3)));
    rig.batch(&view, cx, r#"[["p",3,{"value":"d"},[]]]"#);
    cx.simulate_keystrokes("space");
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.select_is_open(3)));
    cx.simulate_keystrokes("home space");
    redraw(cx);
    assert_eq!(rig.events("change").last().unwrap()["value"], "a");
    // Only the Space that opened the closed select went to the page.
    assert_eq!(rig.events("keydown").len(), 1, "{:?}", rig.events("keydown"));
}

#[gpui::test]
fn popup_flips_above_near_the_window_bottom(cx: &mut TestAppContext) {
    let batch = SELECT.replace(r#""className":"box""#, r#""className":"low""#);
    let (view, cx, _rig) = open(cx, &batch);
    let vh = cx.update(|window, _| f32::from(window.viewport_size().height));
    let select = bounds(&view, cx, 3);
    assert!(f32::from(select.bottom()) + 100.0 > vh, "setup: the select (bottom {:?}) is near the bottom of a {vh} px window", select.bottom());
    click(&view, cx, 3);
    redraw(cx);
    let popup = view.read_with(cx, |v, _| v.select_popup_bounds()).unwrap();
    assert!(popup.bottom() <= select.top(), "above the select: {popup:?} vs {select:?}");
    assert!(popup.top() >= px(0.0));
}

#[gpui::test]
fn long_list_scrolls_in_a_capped_popup(cx: &mut TestAppContext) {
    let names: Vec<(String, String)> = (0..40).map(|i| (format!("v{i}"), format!("Option {i}"))).collect();
    let options: Vec<(&str, &str)> = names.iter().map(|(v, t)| (v.as_str(), t.as_str())).collect();
    let (view, cx, rig) = open(cx, &select_with(&options, r#""value":"v0","className":"box","#));
    click(&view, cx, 3);
    redraw(cx);
    let popup = view.read_with(cx, |v, _| v.select_popup_bounds()).unwrap();
    assert!(f32::from(popup.size.height) <= 280.0, "capped: {popup:?}");
    cx.simulate_keystrokes("end");
    redraw(cx);
    redraw(cx);
    let at = view.read_with(cx, |v, _| v.select_option_center(39)).unwrap();
    assert!(popup.contains(&at), "the last row was scrolled into the popup: {at:?} in {popup:?}");
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
    assert_eq!(rig.events("change").last().unwrap()["value"], "v39");
}

#[gpui::test]
fn password_field_never_hands_plaintext_to_text_services_or_composes(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"input",{"type":"password","value":"","onChange":true,"autoFocus":true}],["a",0,3]]"#;
    let (view, cx, _rig) = open(cx, batch);
    cx.simulate_input("hunter2");
    let field = view.read_with(cx, |v, _| v.input_field(3)).expect("a text field");
    let (asked, shown) = {
        let field = field.clone();
        cx.update(|window, app| {
            field.update(app, |input, cx| {
                let mut actual = None;
                let asked = input.text_for_range(0..7, &mut actual, window, cx);
                (asked, input.display_text().to_string())
            })
        })
    };
    let asked = asked.expect("a range");
    assert!(!asked.contains("hunter2") && !asked.contains('h'), "plaintext leaked: {asked}");
    assert_eq!(asked, shown, "text services see what the field displays");
    // A composition shows and marks nothing; the committed text still goes in.
    {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.replace_and_mark_text_in_range(None, "\u{3042}", None, window, cx)));
    }
    let marked = {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.marked_text_range(window, cx)))
    };
    assert_eq!(marked, None);
    {
        let field = field.clone();
        cx.update(|window, app| field.update(app, |input, cx| input.replace_text_in_range(None, "!", window, cx)));
    }
    cx.run_until_parked();
    let content = field.read_with(cx, |input, _| input.text().to_owned());
    assert_eq!(content, "hunter2!");
}

/// Tab as the user presses it, and the page's answer (`__focusNext`).
fn tab(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig) {
    cx.simulate_keystrokes("tab");
    rig.batch(view, cx, r#"[["p",0,{"__focusNext":1},[]]]"#);
}

/// The union of what shows of everything painted in red (a ring's strips): `(x, y, w, h)`.
fn red_rect(window: &gpui::Window) -> Option<(f32, f32, f32, f32)> {
    let red = karui_host::style_map::color(karui_tree::Rgba([1.0, 0.0, 0.0, 1.0]));
    let scale = window.scale_factor();
    window
        .painted_quads()
        .into_iter()
        .filter(|q| q.border_color == red && q.border_widths.top.0 > 0.0 || q.background == gpui::Background::from(red))
        .map(|q| q.bounds.intersect(&q.content_mask.bounds))
        .filter(|b| !b.is_empty())
        .reduce(|a, b| a.union(&b))
        .map(|b| (b.origin.x.0 / scale, b.origin.y.0 / scale, b.size.width.0 / scale, b.size.height.0 / scale))
}

const HIDDEN_RADIOS: &str = r#"[
    ["c",3,"label",{"className":"box m-20 has-[:focus-visible]:outline-2"}],["c",4,"input",{"type":"radio","name":"g","className":"sr-only","checked":false,"onChange":true}],
    ["t",5,"Fast"],["a",3,4],["a",3,5],["a",0,3],
    ["c",6,"label",{"className":"box m-20 has-[:focus-visible]:outline-2"}],["c",7,"input",{"type":"radio","name":"g","className":"sr-only","checked":false,"onChange":true}],
    ["t",8,"Slow"],["a",6,7],["a",6,8],["a",0,6]
]"#;

#[gpui::test]
fn sr_only_radio_takes_focus_and_arrow_keys(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, HIDDEN_RADIOS);
    let radio = bounds(&view, cx, 4);
    assert_eq!((f32::from(radio.size.width), f32::from(radio.size.height)), (1.0, 1.0));
    tab(&view, cx, &rig);
    assert_eq!(rig.events("focus").last().expect("Tab focuses the radio")["target"], 4);
    cx.simulate_keystrokes("down");
    redraw(cx);
    assert_eq!(rig.events("focus").last().unwrap()["target"], 7, "{:?}", rig.sent.borrow());
    let change = rig.events("change");
    assert_eq!(change.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!((change[0]["target"].clone(), change[0]["checked"].clone()), (Value::from(7), Value::from(true)));
}

#[gpui::test]
fn has_focus_visible_shows_ring_on_label_of_focused_sr_only_radio(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, HIDDEN_RADIOS);
    let ringed = |cx: &mut VisualTestContext| cx.update(|window, _| red_rect(window));
    assert_eq!(ringed(cx), None);
    tab(&view, cx, &rig);
    let label = bounds(&view, cx, 3);
    let (x, y, w, h) = (f32::from(label.origin.x), f32::from(label.origin.y), f32::from(label.size.width), f32::from(label.size.height));
    assert_eq!(ringed(cx), Some((x - 2.0, y - 2.0, w + 4.0, h + 4.0)));
}
