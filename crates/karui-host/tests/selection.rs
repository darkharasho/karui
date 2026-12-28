//! Text selection in `select-text` blocks (Task 15), on GPUI's test platform: drag, double- and
//! triple-click, Shift+click, `select-all`, copy, clearing, and `selectionchange` events.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    ClipboardItem, Modifiers, MouseButton, MouseDownEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use karui_electron::{EditCommand, WindowOp};
use karui_host::commands::{HostCore, NodeFocus, WindowBackend};
use karui_host::text_input;
use karui_host::view::{EventSink, WindowView};
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "sel":{"variant":"base","order":1,"decl":{"selectText":true,"width":{"px":300}}},
            "all":{"variant":"base","order":2,"decl":{"selectText":true,"selectAll":true,"width":{"px":300}}},
            "none":{"variant":"base","order":5,"decl":{"selectText":false}},
            "box":{"variant":"base","order":3,"decl":{"width":{"px":120},"height":{"px":40}}},
            "scroller":{"variant":"base","order":4,"decl":{"height":{"px":300},"overflowY":"scroll"}}
        },"root":{"fontSize":14,"selectText":false}}"#,
    )
    .unwrap()
}

#[derive(Default)]
struct NoWindows(Vec<(u32, EditCommand)>);

impl WindowBackend for NoWindows {
    fn node_focus(&mut self, _: karui_host::commands::PageKey, _: NodeFocus) {}
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
    fn edit(&mut self, web_contents_id: u32, command: EditCommand) {
        self.0.push((web_contents_id, command));
    }
}

struct Rig {
    sent: Rc<RefCell<Vec<Value>>>,
    core: Rc<RefCell<HostCore>>,
}

impl Rig {
    /// The `text` of every `selectionchange` sent so far, in order.
    fn selections(&self) -> Vec<String> {
        self.sent
            .borrow()
            .iter()
            .filter(|e| e["type"] == "selectionchange")
            .map(|e| e["text"].as_str().expect("a text").to_owned())
            .collect()
    }

    fn last_selection(&self) -> Option<String> {
        self.selections().pop()
    }

    /// The page commits a batch, and the window draws it.
    fn batch(&self, cx: &mut VisualTestContext, json: &str) {
        let mut backend = NoWindows::default();
        self.core.borrow_mut().on_renderer_output(karui_host::commands::PageKey::static_page(1), karui_renderer::RendererOutput::Batch(json.into()), &mut backend);
        redraw(cx);
    }
}

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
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

fn bounds(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) -> gpui::Bounds<Pixels> {
    view.read_with(cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} laid out"))
}

/// A press with `click_count` clicks at `at`, then its release.
fn clicks(cx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize, modifiers: Modifiers) {
    cx.simulate_event(MouseDownEvent { position: at, modifiers, button: MouseButton::Left, click_count, first_mouse: false });
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    redraw(cx);
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let mid = point((from.x + to.x) / 2., (from.y + to.y) / 2.);
    for at in [mid, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        redraw(cx);
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    redraw(cx);
}

/// Runs a main-process edit command (`webContents.copy()` and friends) on window 1's view.
fn edit(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, rig: &Rig, command: EditCommand) {
    let mut backend = NoWindows::default();
    rig.core.borrow().edit(1, command, &mut backend);
    for (_, command) in backend.0 {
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

const COPY: &str = if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" };

/// Two selection blocks, a plain box and a text field.
const PAGE: &str = r#"[
    ["c",3,"p",{"className":"sel"}],["t",4,"selectable words here"],["a",3,4],["a",0,3],
    ["c",5,"p",{"className":"sel"}],["t",6,"second "],["a",5,6],
    ["c",7,"span",{}],["t",8,"block"],["a",7,8],["a",5,7],["a",0,5],
    ["c",9,"div",{"className":"box"}],["a",0,9],
    ["c",10,"input",{"className":"box","value":"field"}],["a",0,10]
]"#;

#[gpui::test]
fn drag_selects_within_block_only(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    let first = bounds(&view, cx, 3);
    let second = bounds(&view, cx, 5);
    // From the first block's start into the middle of the second: the selection stops at the
    // end of the first block.
    drag(cx, point(first.left() + px(1.), first.center().y), second.center());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("selectable words here"));

    // A short drag inside the second block selects part of it, through the nested span's text.
    drag(cx, point(second.left() + px(1.), second.center().y), point(second.right() - px(1.), second.center().y));
    assert_eq!(rig.last_selection().as_deref(), Some("second block"), "nested text is part of the block");
    // From inside the second block's text up into the first: everything before the press.
    let first_center = first.center();
    drag(cx, point(second.left() + px(30.), second.center().y), first_center);
    let before = rig.last_selection().unwrap();
    assert!(
        !before.is_empty() && before.len() < "second block".len() && "second block".starts_with(&before),
        "dragging up and out stops at the block's start: {before:?}"
    );
    let part = {
        drag(cx, point(first.left() + px(1.), first.center().y), point(first.left() + px(40.), first.center().y));
        rig.last_selection().unwrap()
    };
    assert!(!part.is_empty() && "selectable words here".starts_with(&part) && part.len() < 21, "{part:?}");
}

/// A menu's `Copy`: the page prevents the menu item's `mousedown`, which in a browser keeps the
/// selection (and the focus). The host has cleared it by the time the page's `__press` answer arrives.
#[gpui::test]
fn a_prevented_mousedown_keeps_the_selection(cx: &mut TestAppContext) {
    // The page listens for `mousedown`, so it can prevent one.
    let listening = format!(r#"{},["l","mousedown",true]]"#, PAGE.trim_end().strip_suffix(']').expect("a batch"));
    let (view, cx, rig) = open(cx, &listening);
    let first = bounds(&view, cx, 3);
    let outside = bounds(&view, cx, 9).center();
    let prevent = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext| {
        let press = rig.sent.borrow().iter().rev().find(|e| e["type"] == "mousedown").and_then(|e| e["press"].as_u64());
        let op = NodeFocus::Press(press.expect("a numbered press"), true);
        cx.update(|window, app| view.update(app, |view, cx| view.node_focus(op, window, cx)));
        redraw(cx);
    };
    clicks(cx, point(first.left() + px(2.), first.center().y), 3, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
    // On a node in no block, and on the second block's text (which would start its own selection).
    let second = bounds(&view, cx, 5).center();
    for at in [outside, second] {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        redraw(cx);
        prevent(&view, cx);
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        redraw(cx);
        assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"), "after a press at {at:?}");
        assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 1, "highlighted");
        set_clipboard(cx, "other");
        edit(&view, cx, &rig, EditCommand::Copy);
        assert_eq!(clipboard(cx).as_deref(), Some("selectable words here"));
    }
    // A press the page does not prevent still clears.
    clicks(cx, outside, 1, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some(""));
}

#[gpui::test]
fn double_click_selects_word(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    let first = bounds(&view, cx, 3);
    let at = point(first.left() + px(2.), first.center().y);
    clicks(cx, at, 2, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable"));
    assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 1, "the word is highlighted");
    // A triple click takes the line.
    clicks(cx, at, 3, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
    // Shift+click extends from where the selection began.
    clicks(cx, at, 1, Modifiers::none());
    clicks(cx, point(first.right() - px(1.), first.center().y), 1, Modifiers::shift());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
}

#[gpui::test]
fn ctrl_c_copies_selected_text(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    set_clipboard(cx, "before");
    // A text field has focus first: pressing in the block takes it away, so the copy is the
    // block's.
    let field = bounds(&view, cx, 10);
    clicks(cx, field.center(), 1, Modifiers::none());
    assert!(view.read_with(cx, |v, cx| v.input_field(10).unwrap().read(cx).caret()) <= 5);
    let first = bounds(&view, cx, 3);
    clicks(cx, point(first.left() + px(2.), first.center().y), 2, Modifiers::none());
    cx.simulate_keystrokes(COPY);
    assert_eq!(clipboard(cx).as_deref(), Some("selectable"));

    // `webContents.selectAll()` then `copy()` (HML's context menu) work on the block too.
    set_clipboard(cx, "before");
    edit(&view, cx, &rig, EditCommand::SelectAll);
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("selectable words here"));
}

#[gpui::test]
fn click_outside_clears_and_sends_empty_selectionchange(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    let first = bounds(&view, cx, 3);
    clicks(cx, point(first.left() + px(2.), first.center().y), 2, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable"));
    // A right click (the context menu) keeps it.
    let plain = bounds(&view, cx, 9).center();
    cx.simulate_event(MouseDownEvent { position: plain, modifiers: Modifiers::none(), button: MouseButton::Right, click_count: 1, first_mouse: false });
    cx.simulate_mouse_up(plain, MouseButton::Right, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable"));

    clicks(cx, plain, 1, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some(""));
    assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 0, "no highlight is left");
    set_clipboard(cx, "before");
    cx.simulate_keystrokes(COPY);
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("before"), "nothing is selected any more");
    // Clicking elsewhere again says nothing new.
    let sent = rig.selections().len();
    clicks(cx, plain, 1, Modifiers::none());
    assert_eq!(rig.selections().len(), sent);

    // Pressing a text field clears a selection too.
    clicks(cx, point(first.left() + px(2.), first.center().y), 2, Modifiers::none());
    let field = bounds(&view, cx, 10).center();
    clicks(cx, field, 1, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some(""));
}

#[gpui::test]
fn select_all_class_click_selects_whole_block(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"code",{"className":"all"}],["t",4,"hml launch repo"],["a",3,4],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    clicks(cx, point(b.left() + px(2.), b.center().y), 1, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("hml launch repo"));
}

#[gpui::test]
fn selection_block_removed_sends_empty_selectionchange(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    let first = bounds(&view, cx, 3);
    clicks(cx, point(first.left() + px(2.), first.center().y), 2, Modifiers::none());
    rig.batch(cx, r#"[["r",0,3]]"#);
    assert_eq!(rig.last_selection().as_deref(), Some(""));
}

#[gpui::test]
fn text_change_under_selection_clears_it(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, PAGE);
    let first = bounds(&view, cx, 3);
    let at = point(first.left() + px(2.), first.center().y);
    clicks(cx, at, 3, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("selectable words here"));
    // Another block's text changing leaves it alone.
    let sent = rig.selections().len();
    rig.batch(cx, r#"[["x",6,"other "]]"#);
    assert_eq!(rig.selections().len(), sent);
    assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 1);

    // Shorter text: the selection goes, the page hears it, and nothing is copied.
    rig.batch(cx, r#"[["x",4,"short"]]"#);
    assert_eq!(rig.last_selection().as_deref(), Some(""));
    assert_eq!(view.read_with(cx, |v, _| v.selection_rows_painted()), 0);
    set_clipboard(cx, "before");
    edit(&view, cx, &rig, EditCommand::Copy);
    cx.simulate_keystrokes(COPY);
    assert_eq!(clipboard(cx).as_deref(), Some("before"));

    // Different text of the same length: gone too, not moved onto other characters.
    clicks(cx, at, 3, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("short"));
    rig.batch(cx, r#"[["x",4,"SHORT"]]"#);
    assert_eq!(rig.last_selection().as_deref(), Some(""));
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
}

#[gpui::test]
fn select_none_content_is_left_out_of_the_block(cx: &mut TestAppContext) {
    let batch = r#"[
        ["c",3,"p",{"className":"sel"}],["t",4,"keep "],["a",3,4],
        ["c",5,"span",{"className":"none"}],["t",6,"SKIP"],["a",5,6],["a",3,5],
        ["t",7," this"],["a",3,7],["a",0,3]
    ]"#;
    let (view, cx, rig) = open(cx, batch);
    let b = bounds(&view, cx, 3);
    clicks(cx, point(b.left() + px(2.), b.center().y), 3, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("keep  this"), "the select-none text is not part of it");
    edit(&view, cx, &rig, EditCommand::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("keep  this"));
    // A press on the select-none text is not the block's: it clears, as a press outside does.
    let skip = bounds(&view, cx, 5).center();
    clicks(cx, skip, 2, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some(""));
}

/// Resident memory of this process, in bytes.
#[cfg(target_os = "linux")]
fn rss() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmRSS:")).expect("a VmRSS line");
    let kb: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kb * 1024
}

#[gpui::test]
fn select_text_in_10k_line_pre_under_budget(cx: &mut TestAppContext) {
    // HML's log viewer: a `select-text` `<pre>` of thousands of lines in a scrolling box.
    let lines: Vec<String> = (0..10_000).map(|i| format!("[12:00:{:02}] [Info: BepInEx] line {i:05}", i % 60)).collect();
    let text = lines.join("\n");
    let escaped = serde_json::to_string(&text).unwrap();
    let batch = format!(
        r#"[["c",3,"div",{{"className":"scroller"}}],["c",4,"pre",{{"className":"sel"}}],["t",5,{escaped}],["a",4,5],["a",3,4],["a",0,3]]"#
    );
    let (view, cx, rig) = open(cx, &batch);
    let pre = bounds(&view, cx, 4);
    let at = point(pre.left() + px(2.), bounds(&view, cx, 3).top() + px(5.));
    clicks(cx, at, 2, Modifiers::none());
    assert_eq!(rig.last_selection().as_deref(), Some("["), "the first word (a bracket) of the first line");

    #[cfg(target_os = "linux")]
    let before = rss();
    let start = std::time::Instant::now();
    edit(&view, cx, &rig, EditCommand::SelectAll);
    edit(&view, cx, &rig, EditCommand::Copy);
    let took = start.elapsed();
    #[cfg(target_os = "linux")]
    let grew = rss().saturating_sub(before);
    assert_eq!(clipboard(cx).map(|c| c.len()), Some(text.len()));
    assert_eq!(rig.last_selection().map(|s| s.len()), Some(text.len()));
    // Only the rows in the 300 px box are highlighted, not 10,000.
    let rows = view.read_with(cx, |v, _| v.selection_rows_painted());
    assert!((1..=40).contains(&rows), "{rows} rows highlighted");
    eprintln!("10k-line select-all + copy: {took:?}");
    if !cfg!(debug_assertions) {
        assert!(took < std::time::Duration::from_millis(50), "select-all + copy took {took:?}");
    }
    #[cfg(target_os = "linux")]
    {
        eprintln!("10k-line select-all + copy: RSS grew {} KB", grew / 1024);
        assert!(grew <= 2 * 1024 * 1024, "the selection added {} KB", grew / 1024);
    }

    // Scrolled far down, the selection is still the whole text.
    let wheel_at = bounds(&view, cx, 3).center();
    cx.simulate_event(gpui::ScrollEvent {
        position: wheel_at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        ..Default::default()
    });
    redraw(cx);
    set_clipboard(cx, "before");
    cx.simulate_keystrokes(COPY);
    assert_eq!(clipboard(cx).map(|c| c.len()), Some(text.len()));
    // A drag in the scrolled box selects the lines under the pointer.
    let scroller = bounds(&view, cx, 3);
    drag(cx, point(scroller.left() + px(1.), scroller.top() + px(2.)), point(scroller.right() - px(1.), scroller.top() + px(2.)));
    let line = rig.last_selection().unwrap();
    assert!(line.contains("line ") && !line.contains("line 00000"), "{line:?}");
}
