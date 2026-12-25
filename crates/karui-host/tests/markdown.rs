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
use karui_host::markdown::{Bases, loadable, Block, Seg, parse, parse_with_bases, safe_href};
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

/// Every link target in a parsed document, and the text drawn as a link.
fn doc_links(source: &str) -> Vec<(String, String)> {
    doc_links_with(source, &Bases::default())
}

fn doc_links_with(source: &str, bases: &Bases) -> Vec<(String, String)> {
    fn walk(blocks: &[Block], out: &mut Vec<(String, String)>) {
        for b in blocks {
            match b {
                Block::Para { segs, .. } => {
                    for seg in segs {
                        match seg {
                            Seg::Text(t) => out.extend(t.links.iter().map(|(r, h)| (t.text[r.clone()].to_owned(), h.clone()))),
                            Seg::Images(images) => out.extend(images.iter().filter_map(|i| Some((i.alt.clone(), i.link.clone()?)))),
                        }
                    }
                }
                Block::Code(t) => out.extend(t.links.iter().map(|(r, h)| (t.text[r.clone()].to_owned(), h.clone()))),
                Block::Quote(b) | Block::Align { blocks: b, .. } => walk(b, out),
                Block::List { items, .. } => items.iter().for_each(|i| walk(&i.blocks, out)),
                Block::Table { rows } => rows.iter().flatten().for_each(|c| walk(&c.blocks, out)),
                Block::Details { summary, body, .. } => {
                    walk(summary, out);
                    walk(body, out);
                }
                Block::Rule => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse_with_bases(source, bases).blocks, &mut out);
    out
}

#[gpui::test]
fn unsafe_hrefs_are_no_links(cx: &mut TestAppContext) {
    let source = concat!(
        "<a href=\"javascript:alert(1)\">js</a> <a href=\" JaVaScRiPt:alert(1)\">js2</a> ",
        "<a href=\"java&#9;script:x\">js3</a> [d](data:text/html,x) [v](vbscript:x) [f](file:///etc/passwd) ",
        "[c](myapp://open) [![badge](https://x.test/b.png)](javascript:x)\n\n",
        "[rel](docs/a.md) [top](#top) [mail](mailto:a@b.c) <a href=\"https://ok.test\">ok</a>\n",
    );
    let links = doc_links(source);
    assert_eq!(
        links,
        [
            ("rel".into(), "docs/a.md".into()),
            ("top".into(), "#top".into()),
            ("mail".into(), "mailto:a@b.c".into()),
            ("ok".to_owned(), "https://ok.test".to_owned()),
        ],
    );
    let (view, cx, rig) = open(cx, json!({ "source": source, "onLinkClick": true }));
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    for text in ["js", "js2", "js3", "d", "v", "f", "c"] {
        assert!(runs.iter().all(|r| !(r.style.link && r.text.contains(text) && r.text.len() <= 3)), "{text} drawn as a link: {runs:?}");
    }
    // A click on the rejected links' text sends nothing.
    let first = text_bounds(&view, cx, "js js2 js3 d v f c");
    for dx in [2.0, 20.0, 40.0, 60.0, 80.0] {
        click(cx, gpui::point(first.left() + px(dx), first.center().y));
    }
    assert!(rig.of_type("linkclick").is_empty(), "{:?}", rig.of_type("linkclick"));
    let points = view.read_with(cx, |v, _| v.markdown_link_points(MD));
    assert_eq!(points.iter().map(|(h, _)| h.as_str()).collect::<Vec<_>>(), ["docs/a.md", "#top", "mailto:a@b.c", "https://ok.test"]);
}

#[test]
fn safe_href_rejects_entities_and_protocol_relative_and_keeps_spaces() {
    // Undecoded entities before the first `/`, `?` or `#` could hide a scheme (`javascript&colon;`,
    // `javascript&#58` with no semicolon): no link.
    for bad in ["javascript&colon;alert(1)", "javascript&#58alert(1)", "javascript&#x3A;x", "a&b"] {
        assert_eq!(safe_href(bad), None, "{bad:?}");
    }
    // Protocol-relative targets (`//host`, `\\host`, `/\host`) could resolve to a UNC path on
    // Windows: no link, also with tabs or line breaks between the slashes.
    for bad in ["//evil.test/x", "\\\\evil\\share", "/\\evil.test", "\\/evil.test", " //evil.test", "/\t/evil.test"] {
        assert_eq!(safe_href(bad), None, "{bad:?}");
    }
    // `&` after the first `/`, `?` or `#` is a query or path character.
    assert_eq!(safe_href("https://x.test/?a=1&b=2").as_deref(), Some("https://x.test/?a=1&b=2"));
    assert_eq!(safe_href("docs/a&b.md").as_deref(), Some("docs/a&b.md"));
    assert_eq!(safe_href("/docs/a.md").as_deref(), Some("/docs/a.md"));
    // Allowed schemes keep their spaces; only tabs and line breaks inside are dropped.
    assert_eq!(safe_href("mailto:a@b.c?subject=hello world").as_deref(), Some("mailto:a@b.c?subject=hello world"));
    assert_eq!(safe_href("  https://x.test/a b  ").as_deref(), Some("https://x.test/a b"));
    assert_eq!(safe_href("htt\tps://x.test/\na").as_deref(), Some("https://x.test/a"));
}

#[test]
fn unclosed_or_stray_a_stays_in_its_block() {
    // An unclosed <a> ends with its paragraph; a stray </a> never closes a Markdown link.
    let links = doc_links("<a href=\"https://x.test\">open\n\nlater text\n\n[go <b>x</b></a> on](https://ok.test)\n");
    assert_eq!(links, [("open".to_owned(), "https://x.test".to_owned()), ("go x on".to_owned(), "https://ok.test".to_owned())]);
    // An unclosed <b> in an HTML block does not bold what follows it.
    let doc = parse("<div><b>bold\n\nplain\n");
    let Some(Block::Para { segs, .. }) = doc.blocks.last() else { panic!("{doc:?}") };
    let Seg::Text(text) = &segs[0] else { panic!() };
    assert!(text.spans.iter().all(|(_, s)| !s.bold), "{text:?}");
}

#[test]
fn long_comments_and_stray_quotes_parse_in_linear_time() {
    let lines = "some line of a long comment, with text\n".repeat(20_000);
    let cases = [
        format!("<!--\n{lines}-->\n\nafter **one**\n"),
        format!("before\n\n<!--\n{lines}"),
        format!("<div title=\"oops>\n{lines}\nafter **two**\n"),
    ];
    let start = Instant::now();
    let docs: Vec<_> = cases.iter().map(|c| parse(c)).collect();
    let took = start.elapsed();
    assert!(took < Duration::from_millis(500), "parsing took {took:?}");
    let texts = |doc: &karui_host::markdown::Doc| -> Vec<String> {
        doc.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para { segs, .. } => match segs.first() {
                    Some(Seg::Text(t)) => Some(t.text.to_string()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };
    assert_eq!(texts(&docs[0]), ["after one"]);
    assert_eq!(texts(&docs[1]), ["before"], "an unclosed comment hides the rest, and is no text");
    // The broken tag goes with its HTML block; the Markdown after the blank line is read.
    assert_eq!(texts(&docs[2]), ["after two"]);
}

#[gpui::test]
fn unsafe_image_sources_are_never_requested(cx: &mut TestAppContext) {
    let source = "![f](file:///etc/x.png) <img src=\"app://x.png\" alt=\"a\"> ![r](img/x.png) <img src=\"karui-refused:x\" alt=\"k\">\n";
    let (view, cx, rig) = open(cx, json!({ "source": source }));
    frames(cx, 4);
    let images = view.read_with(cx, |v, _| v.markdown_images(MD));
    assert_eq!(images.len(), 4);
    for (id, src) in &images {
        assert_eq!(view.read_with(cx, |v, _| v.image_status(*id)), ImageStatus::Idle, "{src}");
    }
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 0);
    assert!(rig.of_type("load").is_empty() && rig.of_type("error").is_empty());
}

#[gpui::test]
fn script_in_code_stays_literal_and_handlers_do_nothing(cx: &mut TestAppContext) {
    let source = concat!(
        "Use `<script>alert(1)</script>` here.\n\n```html\n<script src=\"x.js\"></script>\n<b>raw</b>\n```\n\n",
        "<a href=\"https://ok.test\" onclick=\"evil()\" onmouseover=\"evil()\">ok</a> ",
        "<img src=\"data:,x\" onerror=\"evil()\" onload=\"evil()\" alt=\"pic\"> <b onclick=\"evil()\">b</b>\n",
    );
    let (view, cx, rig) = open(cx, json!({ "source": source, "onLinkClick": true }));
    let runs = view.read_with(cx, |v, _| v.markdown_runs(MD));
    assert!(runs.iter().any(|r| r.text == "<script>alert(1)</script>" && r.style.code), "{runs:?}");
    let all: Vec<String> = texts(&view, cx).into_iter().map(|(t, _)| t).collect();
    assert!(all.iter().any(|t| t == "<script src=\"x.js\"></script>\n<b>raw</b>"), "{all:?}");
    assert!(all.iter().all(|t| !t.contains("evil")), "{all:?}");
    // The link still works, and goes nowhere else.
    let points = view.read_with(cx, |v, _| v.markdown_link_points(MD));
    let (href, at) = points.first().cloned().expect("the link");
    assert_eq!(href, "https://ok.test");
    click(cx, at);
    assert_eq!(rig.of_type("linkclick").len(), 1);
    let kinds: std::collections::BTreeSet<String> =
        rig.sent.borrow().iter().map(|e| e["type"].as_str().unwrap_or("").to_owned()).collect();
    // Every node's press and release go to the page (for `document` listeners); nothing more.
    assert!(kinds.iter().all(|k| ["linkclick", "selectionchange", "mousedown", "mouseup"].contains(&k.as_str())), "{kinds:?}");
}

const RAW: &str = "https://raw.githubusercontent.com/o/r/main/";
const BLOB: &str = "https://github.com/o/r/blob/main/";

/// The sources of the images in `source` as drawn with `bases`.
fn image_srcs(source: &str, bases: &Bases) -> Vec<String> {
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            match b {
                Block::Para { segs, .. } => {
                    for seg in segs {
                        if let Seg::Images(images) = seg {
                            out.extend(images.iter().map(|i| i.src.clone()));
                        }
                    }
                }
                Block::Quote(b) | Block::Align { blocks: b, .. } => walk(b, out),
                Block::List { items, .. } => items.iter().for_each(|i| walk(&i.blocks, out)),
                Block::Table { rows } => rows.iter().flatten().for_each(|c| walk(&c.blocks, out)),
                Block::Details { summary, body, .. } => {
                    walk(summary, out);
                    walk(body, out);
                }
                Block::Code(_) | Block::Rule => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse_with_bases(source, bases).blocks, &mut out);
    out
}

#[test]
fn relative_images_resolve_against_the_base() {
    let bases = Bases::new(Some(&format!("{RAW}docs/")), None);
    let source = "![a](shot.png) ![b](../a.png) ![c](/root.png) <img src=\"img/x.svg\" alt=\"d\"> ![e](https://x.test/e.png) ![f](#frag)";
    assert_eq!(
        image_srcs(source, &bases).iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "https://raw.githubusercontent.com/o/r/main/docs/shot.png",
            "https://raw.githubusercontent.com/o/r/main/a.png",
            "https://raw.githubusercontent.com/root.png",
            "https://raw.githubusercontent.com/o/r/main/docs/img/x.svg",
            "https://x.test/e.png",
            "#frag",
        ]
    );
    let bases = Bases::new(Some(RAW), None);
    assert_eq!(image_srcs("![x](docs/a.png)", &bases), [format!("{RAW}docs/a.png")]);
}

#[test]
fn a_base_that_is_not_http_is_ignored_and_no_base_changes_nothing() {
    for base in ["file:///home/u/", "app://x/", "javascript:alert(1)", "data:text/plain,x", "", "not a url", "ftp://x.test/"] {
        let bases = Bases::new(Some(base), Some(base));
        assert_eq!(bases, Bases::default(), "{base:?}");
        assert_eq!(image_srcs("![x](docs/a.png)", &bases), vec!["docs/a.png"], "{base:?}");
    }
    assert_eq!(image_srcs("![x](docs/a.png)", &Bases::default()), ["docs/a.png"]);
    assert_eq!(doc_links_with("[l](docs/a.md)", &Bases::default()), [("l".to_string(), "docs/a.md".to_string())]);
}

#[test]
fn resolved_and_given_dangerous_sources_stay_rejected() {
    let bases = Bases::new(Some(RAW), Some(BLOB));
    let source = "![a](file:///etc/x.png) ![b](javascript:alert(1)) ![c](app://x.png) ![d](//evil.test/x.png) ![e](\\\\evil.test\\x.png)";
    for src in image_srcs(source, &bases) {
        // Either left as written (and so not loadable: no http(s) or data scheme) or on the base's host.
        assert!(!loadable(&src) || src.starts_with("https://raw.githubusercontent.com/"), "{src}");
    }
    assert_eq!(doc_links_with("[a](javascript:x) [b](file:///x) [c](//evil.test/x) [d](javascript&colon;x)", &bases), []);
}

#[test]
fn relative_links_resolve_against_the_link_base_else_the_base() {
    let both = Bases::new(Some(&format!("{RAW}docs/")), Some(&format!("{BLOB}docs/")));
    let source = "[a](guide.md) [b](../LICENSE) [c](https://x.test/y) [d](mailto:a@b.c) <a href=\"sub/p.md\">h</a>";
    let links: Vec<_> = doc_links_with(source, &both).into_iter().map(|(_, h)| h).collect();
    assert_eq!(
        links,
        [
            "https://github.com/o/r/blob/main/docs/guide.md",
            "https://github.com/o/r/blob/main/LICENSE",
            "https://x.test/y",
            "mailto:a@b.c",
            "https://github.com/o/r/blob/main/docs/sub/p.md",
        ]
    );
    let only_base = Bases::new(Some(BLOB), None);
    assert_eq!(doc_links_with("[a](x.md)", &only_base)[0].1, format!("{BLOB}x.md"));
}

#[gpui::test]
fn markdown_base_prop_reaches_the_images(cx: &mut TestAppContext) {
    let (view, cx, _rig) = open(cx, json!({ "source": "![x](docs/a.png)\n", "base": RAW }));
    frames(cx, 2);
    let images = view.read_with(cx, |v, _| v.markdown_images(MD));
    assert_eq!(images.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), [format!("{RAW}docs/a.png")]);
}

#[gpui::test]
fn markdown_without_base_keeps_relative_images_as_alt_text(cx: &mut TestAppContext) {
    let (view, cx, _rig) = open(cx, json!({ "source": "![x](docs/a.png)\n", "base": "file:///tmp/" }));
    frames(cx, 2);
    let images = view.read_with(cx, |v, _| v.markdown_images(MD));
    assert_eq!(images.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), ["docs/a.png"]);
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 0);
}

#[test]
fn fragment_only_links_stay_unresolved() {
    let bases = Bases::new(Some(RAW), Some(BLOB));
    let links: Vec<_> = doc_links_with("[t](#top) <a href=\"#x\">h</a> [u](p.md#s)", &bases).into_iter().map(|(_, h)| h).collect();
    assert_eq!(links, ["#top", "#x", &format!("{BLOB}p.md#s")]);
}
