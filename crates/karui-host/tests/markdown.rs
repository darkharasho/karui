//! The `karui-markdown` element (Task 16) on GPUI's test platform: GFM tables, the README HTML
//! allow-list, lazy capped images, link clicks and `<details>`.

use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use gpui::{Bounds, MouseButton, Pixels, TestAppContext, VisualTestContext, px, size};
use karui_host::commands::HostCore;
use karui_host::images::ImageStatus;
use karui_host::markdown::{Block, parse};
use karui_host::view::{EventSink, WindowView};
use karui_tree::{StyleTable, Tree};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;

/// The Markdown node's id in every test.
const MD: u64 = 3;
/// Its width (px).
const WIDTH: f32 = 400.0;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "md":{"variant":"base","order":1,"decl":{"width":{"px":400}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

struct Rig {
    sent: Rc<RefCell<Vec<Value>>>,
}

impl Rig {
    fn of_type(&self, kind: &str) -> Vec<Value> {
        self.sent.borrow().iter().filter(|e| e["type"] == kind).cloned().collect()
    }
}

/// A window showing one `karui-markdown` (node 3, 400 px wide) with `props`.
fn open<'a>(cx: &'a mut TestAppContext, props: Value) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext, Rig) {
    let mut props = props;
    props["className"] = json!("md");
    let batch = json!([["c", MD, "karui-markdown", props], ["a", 0, MD]]).to_string();
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(karui_tree::decode_batch(&batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1).with_polled_images().with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    frames(cx, 3);
    (view, cx, Rig { sent })
}

/// Draws a frame (the test platform has no frame loop).
fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, app| {
        window.refresh();
        window.simulate_next_frame(app);
    });
    cx.run_until_parked();
}

fn frames(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        frame(cx);
    }
}

/// Draws frames until `done` or 20 s pass (the image workers are real threads).
fn settle(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frame(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "did not settle within 20 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn texts(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext) -> Vec<(String, Option<Bounds<Pixels>>)> {
    view.read_with(cx, |v, _| v.markdown_texts(MD))
}

/// Where text `wanted` was drawn.
fn text_bounds(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, wanted: &str) -> Bounds<Pixels> {
    let all = texts(view, cx);
    all.iter()
        .find(|(t, _)| t == wanted)
        .and_then(|(_, b)| *b)
        .unwrap_or_else(|| panic!("{wanted:?} drawn; texts: {:?}", all.iter().map(|(t, _)| t).collect::<Vec<_>>()))
}

fn click(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    cx.simulate_click(at, gpui::Modifiers::none());
    frames(cx, 2);
}

fn png_data_url(w: u32, h: u32) -> String {
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 255 / w) as u8, (y * 255 / h.max(1)) as u8, 90])
    }));
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.into_inner()))
}

#[gpui::test]
fn renders_gfm_table(cx: &mut TestAppContext) {
    let source = "Intro with ~~old~~ and a task list:\n\n- [x] done\n- [ ] todo\n\n| Name | Version |\n|------|--------:|\n| alpha | 1.0 |\n| beta | 2.5 |\n\nAutolink: https://example.com/x.\n";
    let doc = parse(source);
    let table = doc.blocks.iter().find_map(|b| match b {
        Block::Table { rows } => Some(rows),
        _ => None,
    });
    let rows = table.expect("a table block");
    assert_eq!(rows.len(), 3, "a header row and two body rows");
    assert!(rows[0].iter().all(|c| c.header));
    assert!(rows.iter().all(|r| r.len() == 2));
    assert!(doc.blocks.iter().any(|b| matches!(b, Block::List { items, .. } if items.iter().map(|i| i.task).eq([Some(true), Some(false)]))));

    let (view, cx, _rig) = open(cx, json!({ "source": source }));
    let (name, version) = (text_bounds(&view, cx, "Name"), text_bounds(&view, cx, "Version"));
    let (alpha, one) = (text_bounds(&view, cx, "alpha"), text_bounds(&view, cx, "1.0"));
    let beta = text_bounds(&view, cx, "beta");
    // Cells of a row side by side, rows stacked, columns lined up.
    assert_eq!(name.top(), version.top());
    assert_eq!(alpha.top(), one.top());
    assert!(alpha.top() > name.top() && beta.top() > alpha.top());
    assert!(version.left() > name.right());
    assert_eq!(alpha.left(), name.left());
    assert_eq!(beta.left(), alpha.left());
    // The whole table fits in the element.
    let md = view.read_with(cx, |v, _| v.bounds_of(MD)).expect("laid out");
    assert!(one.right() <= md.right() + px(0.5));

    // Strikethrough, task items and the bare URL autolink are drawn too.
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    assert!(runs.iter().any(|r| r.text == "old" && r.style.strike));
    assert!(runs.iter().any(|r| r.text == "https://example.com/x" && r.style.link), "{runs:?}");
    text_bounds(&view, cx, "done");
    text_bounds(&view, cx, "todo");
}

#[gpui::test]
fn script_tag_dropped_text_kept(cx: &mut TestAppContext) {
    let source = "Before\n\n<script>alert(1)</script>\n\n<p>Some <span onclick=\"x()\">inline</span> <iframe src=\"https://evil.example\"></iframe>words</p>\n\nAfter <b>bold</b> <kbd>Ctrl</kbd>\n";
    let (view, cx, _rig) = open(cx, json!({ "source": source }));
    let all: Vec<String> = texts(&view, cx).into_iter().map(|(t, _)| t).collect();
    assert!(all.iter().any(|t| t == "alert(1)"), "the script's text stays: {all:?}");
    assert!(all.iter().any(|t| t == "Some inline words"), "{all:?}");
    assert!(all.iter().all(|t| !t.contains('<') && !t.contains("script") && !t.contains("iframe")), "{all:?}");
    // Allowed tags still mean something; `kbd` is dropped to its text.
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    assert!(runs.iter().any(|r| r.text == "bold" && r.style.bold), "{runs:?}");
    assert!(all.iter().any(|t| t == "After bold Ctrl"), "{all:?}");
}

#[gpui::test]
fn style_attribute_ignored(cx: &mut TestAppContext) {
    let source = "plain line\n\n<b style=\"color: red; font-size: 60px\" class=\"huge\" id=\"x\">styled</b>\n\n<a href=\"https://example.com\" style=\"color:red\">link</a>\n";
    let (view, cx, _rig) = open(cx, json!({ "source": source }));
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    let styled = runs.iter().find(|r| r.text == "styled").expect("the styled text drawn");
    assert!(styled.style.bold, "<b> is on the allow-list");
    assert_eq!(styled.color, None, "it takes the block's colour, not the style attribute's");
    let link = runs.iter().find(|r| r.text == "link").expect("the link drawn");
    let red = gpui::Hsla::from(gpui::Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 });
    assert!(link.style.link && link.color.is_some_and(|c| c != red), "{link:?}");
    // No 60 px font: the styled line is as tall as a plain one.
    let (plain, styled) = (text_bounds(&view, cx, "plain line"), text_bounds(&view, cx, "styled"));
    assert_eq!(plain.size.height, styled.size.height);
    let all: Vec<String> = texts(&view, cx).into_iter().map(|(t, _)| t).collect();
    assert!(all.iter().all(|t| !t.contains("color") && !t.contains("huge")), "{all:?}");
}

#[gpui::test]
fn img_lazy_and_capped(cx: &mut TestAppContext) {
    let url = png_data_url(8000, 40);
    // Far down the document: 150 paragraphs (well over 3000 px) come first.
    let mut source: String = (0..150).map(|i| format!("Paragraph {i}\n\n")).collect();
    source.push_str(&format!("![big]({url})\n"));
    let (view, cx, rig) = open(cx, json!({ "source": source }));
    frames(cx, 3);
    let images = view.read_with(cx, |v, _| v.markdown_images(MD));
    assert_eq!(images.len(), 1);
    let image = images[0].0;
    let at = view.read_with(cx, |v, _| v.bounds_of(image)).expect("its place is laid out");
    assert!(f32::from(at.top()) > 2000.0, "{at:?}");
    assert_eq!(
        view.read_with(cx, |v, _| (v.image_status(image), v.image_request_count())),
        (ImageStatus::Idle, 0),
        "not requested while far out of view"
    );

    // A taller window brings it near: it is requested and loads.
    cx.simulate_resize(size(px(1024.), at.top() + px(200.)));
    settle(cx, |cx| view.read_with(cx, |v, _| v.image_status(image)) == ImageStatus::Ready);
    frames(cx, 2);
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 1);
    let drawn = view.read_with(cx, |v, _| v.bounds_of(image)).expect("drawn");
    assert!(f32::from(drawn.size.width) <= WIDTH + 0.5, "drawn within the block: {drawn:?}");
    assert!(f32::from(drawn.size.width) > WIDTH * 0.9, "and as wide as it: {drawn:?}");
    // Decoded at most the block's width (x scale) and 4096 px, not at 8000 px.
    let scale = cx.update(|window, _| window.scale_factor());
    let (count, bytes) = view.read_with(cx, |v, _| v.decoded_images());
    assert_eq!(count, 1);
    let max_w = ((WIDTH * scale).ceil() as usize).min(4096);
    assert!(bytes <= max_w * 40 * 4, "{bytes} bytes decoded");
    // The page hears nothing of Markdown images.
    assert!(rig.of_type("load").is_empty() && rig.of_type("error").is_empty());
}

#[gpui::test]
fn link_click_sends_linkclick_not_navigate(cx: &mut TestAppContext) {
    let source = "Read the [docs](https://example.com/docs) first.\n\n[![badge](data:,x)](https://example.com/badge)\n";
    let (view, cx, rig) = open(cx, json!({ "source": source, "onLinkClick": true }));
    let line = text_bounds(&view, cx, "Read the docs first.");
    let points = view.read_with(cx, |v, _| v.markdown_link_points(MD));
    let (href, at) = points.first().cloned().expect("the link is drawn");
    assert_eq!(href, "https://example.com/docs");
    assert!(line.contains(&at), "{at:?} in {line:?}");
    let x = at.x;
    click(cx, at);
    let clicks = rig.of_type("linkclick");
    assert_eq!(clicks, vec![json!({"type": "linkclick", "target": MD, "href": "https://example.com/docs"})]);

    // Plain text is no link; a drag over the link is a selection, not a click.
    click(cx, gpui::point(line.left() + px(1.), at.y));
    let from = gpui::point(x, at.y);
    cx.simulate_mouse_down(from, MouseButton::Left, gpui::Modifiers::none());
    let to = gpui::point(x + px(40.), at.y);
    cx.simulate_mouse_move(to, MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, gpui::Modifiers::none());
    frames(cx, 2);
    assert_eq!(rig.of_type("linkclick").len(), 1, "{:?}", rig.sent.borrow());
    // Nothing else was asked of the page: no navigation, no click event (no onClick).
    assert!(rig.of_type("click").is_empty());
}

#[gpui::test]
fn details_in_readme_toggles(cx: &mut TestAppContext) {
    let source = "Top\n\n<details>\n<summary>More info</summary>\n\nHidden **body** text\n\n</details>\n\n<details open><summary>Open one</summary>\nShown at first\n</details>\n";
    let (view, cx, rig) = open(cx, json!({ "source": source }));
    let has = |view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, t: &str| texts(view, cx).iter().any(|(s, _)| s == t);
    assert!(!has(&view, cx, "Hidden body text"), "closed at first");
    assert!(has(&view, cx, "Shown at first"), "`open` starts open");

    let summary = text_bounds(&view, cx, "More info");
    click(cx, summary.center());
    assert!(has(&view, cx, "Hidden body text"), "a click on the summary opens it");
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    assert!(runs.iter().any(|r| r.text == "body" && r.style.bold), "Markdown inside details");

    let summary = text_bounds(&view, cx, "More info");
    click(cx, summary.center());
    assert!(!has(&view, cx, "Hidden body text"), "and closes it again");
    let open_one = text_bounds(&view, cx, "Open one");
    click(cx, open_one.center());
    assert!(!has(&view, cx, "Shown at first"));
    assert!(rig.of_type("toggle").is_empty(), "the page hears nothing of README details");
}

#[gpui::test]
fn readme_text_is_selectable_by_default(cx: &mut TestAppContext) {
    let (view, cx, rig) = open(cx, json!({ "source": "# Title\n\nselect these words\n" }));
    let line = text_bounds(&view, cx, "select these words");
    let at = gpui::point(line.left() + px(2.), line.center().y);
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        modifiers: gpui::Modifiers::none(),
        button: MouseButton::Left,
        click_count: 3,
        first_mouse: false,
    });
    cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
    frames(cx, 2);
    let last = rig.of_type("selectionchange").pop().expect("a selectionchange");
    assert_eq!(last["text"], "select these words", "a triple click selects the line");
    // Ctrl+A selects the whole README, headings and paragraphs on their own lines.
    cx.simulate_keystrokes("ctrl-a");
    frames(cx, 1);
    let last = rig.of_type("selectionchange").pop().expect("a selectionchange");
    assert_eq!(last["text"], "Title\nselect these words");
}
