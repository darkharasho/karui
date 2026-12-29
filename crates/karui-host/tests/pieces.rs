//! Cached pieces: page subtrees drawn as GPUI cached views, re-rendered only when a node they
//! draw changed (see `piece`). Each test makes node 10 (and sometimes 20) a piece root with
//! `WindowView::with_piece_roots`, and draws frames by notifying the view, not by refreshing the
//! window (a refresh re-renders every cached view).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
use karui_electron::WindowOp;
use karui_host::commands::{HostCore, NodeFocus, PageKey, WindowBackend};
use karui_host::frame_profile::FrameProfile;
use karui_host::view::{EventSink, WindowView};
use karui_renderer::RendererOutput;
use karui_tree::{Cascade, StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r##"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":100},"height":{"px":40}}},
            "m-20":{"variant":"base","order":71,"decl":{"marginTop":{"px":20},"marginLeft":{"px":20}}},
            "transition-colors":{"variant":"base","order":72,"decl":{"transition":{"props":["color","backgroundColor","borderColor"],"ms":150,"ease":"linear"}}},
            "bg-on":{"variant":"base","order":73,"decl":{"background":{"color":[0,1,0,1]}}},
            "focus-visible:ring-2":{"variant":"focus-visible","order":70,"decl":{"ringWidth":2,"ringColor":[1,0,0,1]}},
            "row":{"variant":"base","order":2,"decl":{"height":{"px":30}}},
            "w-100":{"variant":"base","order":3,"decl":{"width":{"px":100}}},
            "w-200":{"variant":"base","order":4,"decl":{"width":{"px":200}}},
            "h-40":{"variant":"base","order":5,"decl":{"height":{"px":40}}},
            "h-200":{"variant":"base","order":6,"decl":{"height":{"px":200}}},
            "h-80":{"variant":"base","order":7,"decl":{"height":{"px":80}}},
            "relative":{"variant":"base","order":8,"decl":{"position":"relative"}},
            "absolute":{"variant":"base","order":9,"decl":{"position":"absolute"}},
            "top-0":{"variant":"base","order":10,"decl":{"top":{"px":0}}},
            "left-0":{"variant":"base","order":11,"decl":{"left":{"px":0}}},
            "z-20":{"variant":"base","order":12,"decl":{"zIndex":20}},
            "transition-opacity":{"variant":"base","order":13,"decl":{"transition":{"props":["opacity"],"ms":150,"ease":"linear"}}},
            "opacity-0":{"variant":"base","order":14,"decl":{"opacity":0}},
            "cover":{"variant":"base","order":15,"decl":{"width":{"px":100},"height":{"px":150},"objectFitCover":true}},
            "flex":{"variant":"base","order":16,"decl":{"display":"flex"}},
            "grid":{"variant":"base","order":17,"decl":{"display":"grid"}},
            "grid-cols-2":{"variant":"base","order":18,"decl":{"gridCols":{"repeat":2}}},
            "col-start-2":{"variant":"base","order":19,"decl":{"gridColumn":2}},
            "divide-y":{"variant":"base","order":20,"decl":{"divideY":1}},
            "bg-accent":{"variant":"base","order":21,"decl":{"background":{"color":{"var":"--accent","fallback":"#000000ff"}}}},
            "flex-col":{"variant":"base","order":22,"decl":{"flexDirection":"column"}},
            "flex-1":{"variant":"base","order":23,"decl":{"flexGrow":1,"flexShrink":1,"flexBasis":{"pct":0}}},
            "mt-auto":{"variant":"base","order":24,"decl":{"marginTop":"auto"}},
            "mb-4":{"variant":"base","order":25,"decl":{"marginBottom":{"px":16}}},
            "relative":{"variant":"base","order":26,"decl":{"position":"relative"}},
            "absolute":{"variant":"base","order":27,"decl":{"position":"absolute"}},
            "inset-0":{"variant":"base","order":28,"decl":{"top":{"px":0},"right":{"px":0},"bottom":{"px":0},"left":{"px":0}}},
            "has-[:checked]:bg-on":{"variant":"has-checked","order":40,"decl":{"background":{"color":[0,1,0,1]}}},
            "bg-ember":{"variant":"base","order":41,"decl":{"background":{"color":{"var":"--color-ember","fallback":"#ff0000ff"}}}},
            "group":{"variant":"base","order":42,"decl":{},"group":true},
            "group-hover:bg-on":{"variant":"group-hover","order":43,"decl":{"background":{"color":[0,1,0,1]}}},
            "hover:bg-on":{"variant":"hover","order":44,"decl":{"background":{"color":[0,1,0,1]}}},
            "[[data-mode]_&]:bg-on":{"variant":"root-attr:data-mode","order":45,"decl":{"background":{"color":[0,1,0,1]}}},
            "text-red":{"variant":"base","order":46,"decl":{"color":[1,0,0,1]}},
            "text-green":{"variant":"base","order":47,"decl":{"color":[0,1,0,1]}},
            "group-focus-within:bg-on":{"variant":"group-focus-within","order":48,"decl":{"background":{"color":[0,1,0,1]}}},
            "max-[1000px]:bg-on":{"variant":"max-w:1000","order":49,"decl":{"background":{"color":[0,1,0,1]}}},
            "w-vw":{"variant":"base","order":50,"decl":{"width":{"vw":50}}},
            "h-vw":{"variant":"base","order":53,"decl":{"height":{"vw":5}}},
            "text-12":{"variant":"base","order":51,"decl":{"fontSize":12}},
            "autofill-148":{"variant":"base","order":54,"decl":{"gridCols":{"autoFill":{"minPx":148}}}},
            "gap-4":{"variant":"base","order":55,"decl":{"rowGap":{"px":16},"columnGap":{"px":16}}},
            "text-40":{"variant":"base","order":52,"decl":{"fontSize":40}},
            "auto-100":{"variant":"base","order":56,"decl":{"width":{"px":100},"height":{"px":100},"overflowY":"auto"}},
            "auto-130":{"variant":"base","order":56,"decl":{"width":{"px":100},"height":{"px":130},"overflowY":"auto"}},
            "auto-full":{"variant":"base","order":56,"decl":{"height":{"pct":100},"overflowY":"auto"}},
            "wrap":{"variant":"base","order":56,"decl":{"display":"flex","flexWrap":true}},
            "item":{"variant":"base","order":56,"decl":{"width":{"px":48},"height":{"px":60},"flexShrink":0}},
            "item-45":{"variant":"base","order":56,"decl":{"width":{"px":48},"height":{"px":45},"flexShrink":0}},
            "h-1000":{"variant":"base","order":56,"decl":{"height":{"px":1000}}},
            "h-100":{"variant":"base","order":56,"decl":{"height":{"px":100}}},
            "h-30":{"variant":"base","order":56,"decl":{"height":{"px":30}}},
            "scroller":{"variant":"base","order":56,"decl":{"height":{"px":100},"overflowY":"scroll"}},
            "aspect-[3/4]":{"variant":"base","order":57,"decl":{"aspectRatio":0.75}},
            "w-300":{"variant":"base","order":58,"decl":{"width":{"px":300}}},
            "has-[:focus-visible]:wide":{"variant":"has-focus-visible","order":60,"decl":{"width":{"px":50}}},
            "group-focus-visible:wide":{"variant":"group-focus-visible","order":61,"decl":{"width":{"px":50}}},
            "focus:wide":{"variant":"focus","order":62,"decl":{"width":{"px":50}}},
            "focus-visible:wide":{"variant":"focus-visible","order":63,"decl":{"width":{"px":50}}},
            "grid-cols-3":{"variant":"base","order":64,"decl":{"gridCols":{"repeat":3}}},
            "h-1200":{"variant":"base","order":65,"decl":{"height":{"px":1200}}},
            "h-1800":{"variant":"base","order":66,"decl":{"height":{"px":1800}}},
            "sr-only":{"variant":"base","order":67,"decl":{"srOnly":true}},
            "fixed":{"variant":"base","order":68,"decl":{"position":"fixed","top":{"px":0},"left":{"px":0},"width":{"px":200},"height":{"px":200}}}
        },"root":{"fontSize":14}}"##,
    )
    .unwrap()
}

/// What the real backend hands the view: the nodes a batch touched, and its focus requests.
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

struct Rig<'a> {
    view: gpui::Entity<WindowView>,
    cx: &'a mut VisualTestContext,
    core: Rc<RefCell<HostCore>>,
    sent: Rc<RefCell<Vec<Value>>>,
}

fn open<'a>(cx: &'a mut TestAppContext, batch: &str, roots: &[u64]) -> Rig<'a> {
    open_with(cx, batch, roots, |core| core)
}

fn open_with<'a>(cx: &'a mut TestAppContext, batch: &str, roots: &[u64], setup: impl FnOnce(HostCore) -> HostCore) -> Rig<'a> {
    open_view(cx, batch, Some(roots.to_vec()), setup)
}

/// A rig on the default policy (`Auto`: the items of lists with 24 or more element children).
fn open_auto<'a>(cx: &'a mut TestAppContext, batch: &str) -> Rig<'a> {
    open_view(cx, batch, None, |core| core)
}

fn open_view<'a>(cx: &'a mut TestAppContext, batch: &str, roots: Option<Vec<u64>>, setup: impl FnOnce(HostCore) -> HostCore) -> Rig<'a> {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(setup(core)));
    let page = core.clone();
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    cx.update(karui_host::text_input::bind_keys);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1).with_sink(sink).with_polled_images();
        if let Some(roots) = roots {
            view = view.with_piece_roots(roots);
        }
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

    /// Frames until one renders no piece (a new or changed piece is measured, then cached).
    fn settle(&mut self) {
        for _ in 0..10 {
            let before = self.total_renders();
            self.frame();
            if self.total_renders() == before {
                return;
            }
        }
        panic!("pieces never settled");
    }

    fn total_renders(&mut self) -> u64 {
        self.view.read_with(self.cx, |v, _| v.piece_roots().iter().map(|r| v.piece_renders(*r)).sum())
    }

    fn renders(&mut self, root: u64) -> u64 {
        self.view.read_with(self.cx, |v, _| v.piece_renders(root))
    }

    /// The page commits `json`; the view hears what it touched, as from the real backend.
    /// Applies a batch; the view's notify draws the batch's frame before this returns.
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
    }

    fn bounds(&mut self, id: u64) -> Bounds<Pixels> {
        self.view.read_with(self.cx, |v, _| v.bounds_of(id)).unwrap_or_else(|| panic!("node {id} not laid out"))
    }

    fn profiles(&mut self) -> Vec<FrameProfile> {
        self.view.update(self.cx, |v, _| v.take_frame_profiles())
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        self.sent.borrow().iter().filter(|e| e["type"] == kind).cloned().collect()
    }
}

fn width(b: Bounds<Pixels>) -> f32 {
    f32::from(b.size.width)
}

fn height(b: Bounds<Pixels>) -> f32 {
    f32::from(b.size.height)
}

#[gpui::test]
fn text_change_inside_piece_repaints(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"span",{}],["t",12,"ab"],["a",11,12],["a",10,11],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()), vec![10]);
    let before = width(rig.bounds(12));
    let renders = rig.renders(10);
    rig.batch(r#"[["x",12,"ab WWWWWWWWWWWW"]]"#);
    rig.frame();
    assert!(rig.renders(10) > renders, "the piece drew the new text");
    let after = width(rig.bounds(12));
    assert!(after > before + 20.0, "the text is drawn at its new length: {before} -> {after}");
    assert!(width(rig.bounds(11)) >= after, "and its span holds it");
    // It stays that way once the piece is cached again.
    rig.settle();
    rig.frame();
    assert_eq!(width(rig.bounds(12)), after);
}

#[gpui::test]
fn untouched_piece_is_not_rebuilt(cx: &mut TestAppContext) {
    // Piece 10: a span and its text. Piece 20: thirty rows.
    let mut batch = String::from(r#"[["c",10,"div",{}],["c",11,"span",{}],["t",12,"a"],["a",11,12],["a",10,11],["c",20,"div",{}]"#);
    for n in 0..30 {
        let id = 100 + n;
        batch.push_str(&format!(r#",["c",{id},"div",{{"className":"row"}}],["a",20,{id}]"#));
    }
    batch.push_str(r#",["a",0,10],["a",0,20]]"#);
    let mut rig = open(cx, &batch, &[10, 20]);
    let second = rig.renders(20);
    rig.profiles();
    rig.batch(r#"[["x",12,"b"]]"#);
    rig.frame();
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the frame was profiled");
    assert_eq!(rig.renders(20), second, "piece 20 was reused");
    let built: u32 = profiles.iter().map(|p| p.nodes_built).sum();
    assert!(built >= 3, "piece 10's three nodes were built again: {built}");
    assert!(built < 30, "none of piece 20's 31 nodes were: {built}");
}

#[gpui::test]
fn node_moved_between_pieces_draws_once_in_new_place(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{"className":"w-200 h-80"}],["c",13,"div",{"className":"box"}],["a",10,13],
        ["c",20,"div",{"className":"w-200 h-80"}],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10, 20]);
    let old = rig.bounds(13);
    assert!(rig.view.read_with(rig.cx, |v, _| v.piece_nodes(10).contains(&13)));
    rig.batch(r#"[["a",20,13]]"#);
    rig.settle();
    let new = rig.bounds(13);
    let second = rig.bounds(20);
    assert!(second.contains(&new.center()), "13 is drawn in piece 20 now: {new:?} in {second:?}");
    let (in_first, in_second) = rig.view.read_with(rig.cx, |v, _| (v.piece_nodes(10).contains(&13), v.piece_nodes(20).contains(&13)));
    assert!(!in_first && in_second, "drawn by one piece only");
    let (at_new, at_old) = rig.view.read_with(rig.cx, |v, _| (v.topmost_at(new.center()), v.topmost_at(old.center())));
    assert_eq!(at_new, Some(13));
    assert_ne!(at_old, Some(13), "nothing of 13 is left where it was");
}

#[gpui::test]
fn piece_root_removed_drops_piece_entity(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{}],["c",10,"div",{"className":"box"}],["c",11,"span",{}],["a",10,11],["a",5,10],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()), vec![10]);
    rig.batch(r#"[["r",5,10]]"#);
    rig.frame();
    rig.frame();
    assert!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()).is_empty());
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.bounds_of(10)), None);
}

#[gpui::test]
fn content_sized_piece_grows_when_its_text_grows(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{"className":"w-100"}],["t",11,"one"],["a",10,11],["c",20,"div",{"className":"box"}],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10]);
    let before = height(rig.bounds(10));
    let below = f32::from(rig.bounds(20).origin.y);
    rig.batch(r#"[["x",11,"one two three four five six seven eight nine ten eleven twelve"]]"#);
    rig.settle();
    let after = height(rig.bounds(10));
    assert!(after > before * 2.0, "the wrapped text makes the piece taller: {before} -> {after}");
    assert!(f32::from(rig.bounds(20).origin.y) >= below + after - before - 0.5, "and pushes the next box down");
    // Cached at its new size.
    rig.frame();
    assert_eq!(height(rig.bounds(10)), after);
}

#[gpui::test]
fn layout_read_of_node_in_reused_piece_is_current(cx: &mut TestAppContext) {
    // The piece sits above node 20; 20 grows, which does not move the piece (GPUI reuses a cached
    // view only at the same place, see the task 12 note in `piece`).
    let batch = r#"[["c",5,"div",{"className":"h-40"}],["c",10,"div",{"className":"w-200"}],["c",11,"div",{"className":"box"}],["a",10,11],
        ["c",20,"div",{"className":"box"}],["a",0,5],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10]);
    let store = rig.core.borrow().layout_store(1).unwrap();
    let y = f32::from(rig.bounds(11).origin.y);
    assert!((y - 40.0).abs() < 0.5, "{y}");
    let renders = rig.renders(10);
    rig.batch(r#"[["p",20,{"className":"w-200 h-200"},[]]]"#);
    rig.frame();
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    let generation = rig.core.borrow().layout_generation(1).unwrap();
    let read = store.read(11, generation, Duration::from_millis(500)).expect("node 11 is published");
    assert!(read.visible, "a reused piece's node is still visible: {read:?}");
    assert!((read.y - y).abs() < 0.5 && (read.h - 40.0).abs() < 0.5, "{read:?}");
    let grown = store.read(20, generation, Duration::from_millis(500)).expect("node 20");
    assert!((grown.h - 200.0).abs() < 0.5, "{grown:?}");
}

#[gpui::test]
fn raised_menu_inside_cached_piece_draws_above_and_takes_click(cx: &mut TestAppContext) {
    // The menu (z-20) hangs out of piece 10 over node 20, which is not in the piece.
    let batch = r#"[["c",10,"div",{"className":"relative w-200 h-40"}],
        ["c",12,"div",{"className":"absolute top-0 left-0 w-200 h-200 z-20","onClick":true}],["a",10,12],
        ["c",20,"div",{"className":"w-200 h-200","onClick":true}],["c",30,"span",{}],["t",31,"x"],["a",30,31],
        ["a",0,10],["a",0,20],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10]);
    let renders = rig.renders(10);
    rig.batch(r#"[["x",31,"y"]]"#);
    rig.frame();
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    let (menu, under) = (rig.bounds(12), rig.bounds(20));
    let at = gpui::point(menu.center().x, (under.top() + menu.bottom()) / 2.0);
    assert!(menu.contains(&at) && under.contains(&at), "{at:?} is over both");
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(12));
    rig.cx.simulate_click(at, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 12);
}

#[gpui::test]
fn image_ready_inside_cached_piece_repaints(cx: &mut TestAppContext) {
    use karui_host::images::{ImageDone, ImageStatus, decode_for_key};
    // A protocol image: the page's handler never answers, so it loads until the test says so.
    let register = |mut core: HostCore| {
        let scheme = karui_electron::Scheme {
            scheme: "hml-art".into(),
            standard: true,
            secure: true,
            support_fetch_api: true,
            cors_enabled: true,
        };
        core.handle(karui_electron::UiCommand::RegisterSchemes { schemes: vec![scheme] }, &mut Backend::default());
        core
    };
    let batch = r#"[["c",10,"div",{}],["c",11,"img",{"src":"hml-art://steam/1","className":"cover"}],["a",10,11],["a",0,10]]"#;
    let mut rig = open_with(cx, batch, &[10], register);
    rig.settle();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.image_status(11)), ImageStatus::Loading);
    let key = rig.view.read_with(rig.cx, |v, _| v.image_wanted_key(11)).expect("the image wants a decode");
    let png = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 12, image::Rgb([200, 30, 30])))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    };
    let picture = Arc::new(decode_for_key(&png, &key).unwrap());
    let renders = rig.renders(10);
    rig.profiles();
    rig.view.update(rig.cx, |v, cx| {
        v.feed_image_done(ImageDone::Ready(key, picture));
        cx.notify();
    });
    rig.cx.run_until_parked();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.image_status(11)), ImageStatus::Ready);
    assert!(rig.renders(10) > renders, "the piece drew the picture");
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the frame was profiled");
    assert!(profiles.iter().map(|p| p.nodes_built).sum::<u32>() >= 2, "the piece's nodes were built: {profiles:?}");
}

#[gpui::test]
fn input_in_reused_piece_keeps_text_and_focus(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"input",{"className":"box","value":"","onChange":true,"autoFocus":true}],["a",10,11],
        ["c",20,"span",{}],["t",21,"x"],["a",20,21],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10]);
    for _ in 0..2 {
        rig.frame();
    }
    let focused = |rig: &mut Rig| {
        let view = rig.view.clone();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    assert_eq!(focused(&mut rig), Some(11), "autoFocus put focus in the field");
    rig.cx.simulate_input("ab");
    rig.settle();
    let field = rig.view.read_with(rig.cx, |v, _| v.input_field(11)).expect("a text field");
    // Frames where the piece is reused: a change elsewhere.
    let renders = rig.renders(10);
    rig.batch(r#"[["x",21,"y"]]"#);
    rig.frame();
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(11, cx)).as_deref(), Some("ab"));
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.input_field(11)), Some(field), "the same field");
    assert_eq!(focused(&mut rig), Some(11), "focus stayed");
    rig.cx.simulate_input("c");
    rig.frame();
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(11, cx)).as_deref(), Some("abc"), "typing still lands");
}

/// A node that starts to animate becomes a piece (Task 13), built after the root's prunes: what
/// the view holds for the nodes inside it (focus handles, fields' text) has to outlive that frame.
/// (HML: an arrow key checks a radio inside a `<label>` with `transition-colors`.)
#[gpui::test]
fn focus_and_field_text_survive_a_node_becoming_a_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{"className":"box transition-opacity"}],["c",11,"div",{"className":"box","onFocus":true,"onBlur":true}],
        ["c",12,"input",{"className":"box","value":"","onChange":true}],["a",10,11],["a",10,12],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[]);
    let view = rig.view.clone();
    rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(12), window, cx)));
    rig.frame();
    rig.cx.simulate_input("ab");
    rig.frame();
    rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(11), window, cx)));
    rig.frame();
    let focused = |rig: &mut Rig| {
        let view = rig.view.clone();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    assert_eq!(focused(&mut rig), Some(11));
    assert!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()).is_empty());
    rig.batch(r#"[["p",10,{"className":"box transition-opacity opacity-0"},[]]]"#);
    rig.frame();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()), [10], "the fading box is a piece");
    assert_eq!(focused(&mut rig), Some(11), "focus stayed");
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(12, cx)).as_deref(), Some("ab"), "the field's text");
}

/// Tab reaches an `sr-only` radio inside a label that became a piece while it faded, in a fixed
/// box (HML: a dialog's radio `<label>` with `transition-colors`), in the frames that reuse the
/// piece.
#[gpui::test]
fn tab_reaches_an_sr_only_radio_in_a_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"label",{"className":"box transition-opacity"}],["c",11,"input",{"className":"sr-only","type":"radio","name":"pick","onChange":true}],
        ["a",10,11],["c",12,"div",{"className":"box","onFocus":true}],["c",9,"div",{"className":"fixed"}],["a",9,10],["a",9,12],["a",0,9]]"#;
    let mut rig = open(cx, batch, &[]);
    rig.batch(r#"[["p",10,{"className":"box transition-opacity opacity-0"},[]]]"#);
    rig.frame();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()), [10], "the fading label is a piece");
    for _ in 0..20 {
        rig.cx.executor().advance_clock(Duration::from_millis(16));
        rig.cx.update(|window, cx| window.simulate_next_frame(cx));
        rig.cx.run_until_parked();
    }
    rig.settle();
    rig.frame();
    let view = rig.view.clone();
    let focus = |rig: &mut Rig, op: NodeFocus| {
        rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(op, window, cx)));
        rig.frame();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    assert_eq!(focus(&mut rig, NodeFocus::Focus(12)), Some(12));
    assert_eq!(focus(&mut rig, NodeFocus::FocusNext(-1)), Some(11), "Shift+Tab reaches the radio");
}

#[gpui::test]
fn transition_in_reused_piece_keeps_running(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"div",{"className":"box transition-opacity"}],["a",10,11],
        ["c",20,"div",{}],["c",21,"div",{"className":"box"}],["a",20,21],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10, 20]);
    let next = |rig: &mut Rig, ms: u64| {
        rig.cx.executor().advance_clock(Duration::from_millis(ms));
        let n = rig.cx.update(|window, cx| window.simulate_next_frame(cx));
        rig.cx.run_until_parked();
        n
    };
    rig.batch(r#"[["p",11,{"className":"box transition-opacity opacity-0"},[]]]"#);
    rig.frame();
    let opacity = |rig: &mut Rig| rig.view.read_with(rig.cx, |v, _| v.opacity_of(11));
    assert_eq!(opacity(&mut rig), Some(1.0), "the fade starts from fully opaque");
    let other = rig.renders(20);
    assert!(next(&mut rig, 75) >= 1, "the running fade asked for a frame");
    let mid = opacity(&mut rig).expect("an opacity mid-fade");
    assert!((mid - 0.5).abs() < 0.1, "halfway through 150 ms: {mid}");
    assert_eq!(rig.renders(20), other, "the other piece stays cached while 10 animates");
    let mut frames = 0;
    while next(&mut rig, 16) > 0 {
        frames += 1;
        assert!(frames < 30, "the fade never ended");
    }
    assert_eq!(opacity(&mut rig), Some(0.0), "it ends transparent");
}

#[gpui::test]
fn topmost_at_finds_node_in_reused_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"div",{"className":"box"}],["a",10,11],["c",20,"span",{}],["t",21,"x"],["a",20,21],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10]);
    let renders = rig.renders(10);
    rig.batch(r#"[["x",21,"y"]]"#);
    rig.frame();
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    let at = rig.bounds(11).center();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(11));
}

#[gpui::test]
fn no_pieces_on_a_page_without_a_long_list(cx: &mut TestAppContext) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(r#"[["c",10,"div",{"className":"box"}],["a",0,10]]"#).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let (view, cx) = cx.add_window_view(move |_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.piece_roots()).is_empty());
    assert!(view.read_with(cx, |v, _| v.bounds_of(10)).is_some());
}

/// Delivers the frame the view asked for (the test platform has no frame loop); how many
/// next-frame callbacks were waiting.
fn next_frame(rig: &mut Rig) -> usize {
    let n = rig.cx.update(|window, cx| window.simulate_next_frame(cx));
    rig.cx.run_until_parked();
    n
}

#[gpui::test]
fn ancestor_width_change_not_from_the_window_relays_cached_piece_next_frame(cx: &mut TestAppContext) {
    // The change is two levels up (a side panel narrowing the column): no touched node predicts
    // it, so it takes the one correction frame the piece asks for (docs/notes/pieces.md).
    let batch = r#"[["c",4,"div",{"className":"w-200"}],["c",5,"div",{}],["c",10,"div",{}],["t",11,"x"],["a",10,11],
        ["a",5,10],["a",4,5],["a",0,4]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(width(rig.bounds(10)), 200.0);
    rig.batch(r#"[["p",4,{"className":"w-100"},[]]]"#);
    // The batch's own frame laid the piece out at its cached width; the frame it asks for
    // corrects it with no other input.
    assert!(next_frame(&mut rig) >= 1, "the stale piece asked for the frame that corrects it");
    assert_eq!(width(rig.bounds(10)), 100.0, "the piece fills its narrower parent");
}

/// A scrollbar that comes takes its space from a cached piece too: the next frame measures it. The
/// frame in between, with the piece still at its old width, makes no scrollbar for that.
#[gpui::test]
fn scrollbar_that_comes_relays_cached_piece_next_frame(cx: &mut TestAppContext) {
    // 5 scrolls and holds the piece 10 and the plain box 6, which holds 20.
    let batch = r#"[["c",5,"div",{"className":"auto-100"}],["c",10,"div",{}],["t",11,"x"],["a",10,11],["c",6,"div",{}],
        ["c",20,"div",{"className":"h-40"}],["a",6,20],["a",5,10],["a",5,6],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!((client(&rig), width(rig.bounds(10))), ((100.0, 100.0), 100.0));
    rig.batch(r#"[["p",20,{"className":"h-200"},[]]]"#);
    assert_eq!(client(&rig), (90.0, 100.0), "one scrollbar in the batch's own frame");
    assert!(next_frame(&mut rig) >= 1, "the stale piece asked for the frame that corrects it");
    assert_eq!((client(&rig), width(rig.bounds(10))), ((90.0, 100.0), 90.0));
    rig.batch(r#"[["p",20,{"className":"h-40"},[]]]"#);
    assert_eq!(client(&rig), (100.0, 100.0));
    next_frame(&mut rig);
    assert_eq!(width(rig.bounds(10)), 100.0);
}

/// The space left for the content of box 5.
fn client(rig: &Rig) -> (f32, f32) {
    let core = rig.core.borrow();
    let l = core.layout_store(1).unwrap().read(5, core.layout_generation(1).unwrap(), Duration::ZERO).unwrap();
    (l.client_width, l.client_height)
}

/// Box 5 holds the piece 10, whose two items share a line in 96 px or more, and the sibling 20.
fn wrapping(scroller: &str, sibling: &str) -> String {
    format!(
        r#"[["c",5,"div",{{"className":"{scroller}"}}],["c",10,"div",{{"className":"wrap"}}],["c",11,"div",{{"className":"item"}}],["c",12,"div",{{"className":"item"}}],
        ["a",10,11],["a",10,12],["c",20,"div",{{"className":"{sibling}"}}],["a",5,10],["a",5,20]"#
    )
}

/// Where node 4 is on the page: the ops that put it there. GPUI prepaints a raised (`z-index`) or
/// fixed box after the rest, and one inside another after that.
const PLACES: [(&str, &str); 5] = [
    ("in the page", r#"["a",0,4]"#),
    ("raised", r#"["c",2,"div",{"className":"relative z-20"}],["a",2,4],["a",0,2]"#),
    ("fixed", r#"["c",2,"div",{"className":"fixed"}],["a",2,4],["a",0,2]"#),
    ("raised in raised", r#"["c",2,"div",{"className":"relative z-20"}],["c",3,"div",{"className":"relative z-20"}],["a",3,4],["a",2,3],["a",0,2]"#),
    ("raised in fixed", r#"["c",2,"div",{"className":"fixed"}],["c",3,"div",{"className":"relative z-20"}],["a",3,4],["a",2,3],["a",0,2]"#),
];

/// Draws the frames the page asks for, until it asks for none.
fn run_frames(rig: &mut Rig, what: &str) {
    for _ in 0..10 {
        if next_frame(rig) == 0 {
            return;
        }
    }
    panic!("{what}: it asks for frames without end");
}

/// A cached piece has the height it was measured at beside the scrollbar. That doesn't keep the
/// scrollbar once the content fits without one.
#[gpui::test]
fn scrollbar_goes_when_a_cached_piece_fits_without_it(cx: &mut TestAppContext) {
    let mut rig = open(cx, &(wrapping("auto-100", "h-30") + r#",["a",0,5]]"#), &[10]);
    let seen = |rig: &mut Rig| (client(rig), width(rig.bounds(10)), height(rig.bounds(10)));
    assert_eq!(seen(&mut rig), ((100.0, 100.0), 100.0, 60.0));
    rig.batch(r#"[["p",20,{"className":"h-200"},[]]]"#);
    rig.settle();
    assert_eq!(seen(&mut rig), ((90.0, 100.0), 90.0, 120.0));
    rig.batch(r#"[["p",20,{"className":"h-30"},[]]]"#);
    assert_eq!(seen(&mut rig), ((100.0, 100.0), 100.0, 60.0), "in the batch's own frame");
    rig.settle();
    assert_eq!(seen(&mut rig), ((100.0, 100.0), 100.0, 60.0));
}

/// The same when no batch touches what is in the box: the piece asks for the frame that measures
/// it. Then it is left alone.
#[gpui::test]
fn scrollbar_goes_when_its_box_grows_around_a_cached_piece(cx: &mut TestAppContext) {
    for (place, put) in PLACES {
        let batch = wrapping("auto-full", "h-30") + r#",["c",4,"div",{"className":"w-100 h-80"}],["a",4,5],"# + put + "]";
        let mut rig = open(cx, &batch, &[10]);
        rig.settle();
        let seen = |rig: &mut Rig| (width(rig.bounds(10)), height(rig.bounds(10)));
        assert_eq!(seen(&mut rig), (90.0, 120.0), "{place}");
        rig.batch(r#"[["p",4,{"className":"w-100 h-100"},[]]]"#);
        run_frames(&mut rig, place);
        assert_eq!(seen(&mut rig), (100.0, 60.0), "{place}");
        rig.settle();
        let renders = rig.renders(10);
        rig.frame();
        assert_eq!((next_frame(&mut rig), rig.renders(10)), (0, renders), "{place}");
    }
}

/// The same when the content was far too long before the update that makes it fit.
#[gpui::test]
fn scrollbar_goes_when_long_content_shrinks_beside_a_cached_piece(cx: &mut TestAppContext) {
    for (place, put) in PLACES {
        let batch = wrapping("auto-100", "h-1200") + r#",["c",4,"div",{}],["a",4,5],"# + put + "]";
        let mut rig = open(cx, &batch, &[10]);
        rig.settle();
        let seen = |rig: &mut Rig| (width(rig.bounds(10)), height(rig.bounds(10)));
        assert_eq!(seen(&mut rig), (90.0, 120.0), "{place}");
        rig.batch(r#"[["p",20,{"className":"h-30"},[]]]"#);
        run_frames(&mut rig, place);
        assert_eq!(seen(&mut rig), (100.0, 60.0), "{place}");
    }
}

/// The same for a long list, whose items are pieces by default.
#[gpui::test]
fn scrollbar_goes_when_the_box_of_a_long_list_grows(cx: &mut TestAppContext) {
    for (place, put) in PLACES {
        let mut batch = String::from(r#"[["c",4,"div",{"className":"w-100 h-1000"}],["c",5,"div",{"className":"auto-full"}],["a",4,5]"#);
        for item in (100..340).step_by(10) {
            let (a, b) = (item + 1, item + 2);
            batch += &format!(
                r#",["c",{item},"div",{{"className":"wrap"}}],["c",{a},"div",{{"className":"item-45"}}],["c",{b},"div",{{"className":"item-45"}}],["a",{item},{a}],["a",{item},{b}],["a",5,{item}]"#
            );
        }
        let mut rig = open_auto(cx, &format!("{batch},{put}]"));
        rig.settle();
        let seen = |rig: &mut Rig| [100, 330].map(|id| (width(rig.bounds(id)), height(rig.bounds(id))));
        assert_eq!(seen(&mut rig), [(90.0, 90.0); 2], "{place}");
        rig.batch(r#"[["p",4,{"className":"w-100 h-1200"},[]]]"#);
        run_frames(&mut rig, place);
        assert_eq!(seen(&mut rig), [(100.0, 45.0); 2], "{place}");
    }
}

/// A piece whose height follows its width overflows only without the scrollbar. The scrollbar
/// stays, in every frame, whatever changes beside it.
#[gpui::test]
fn scrollbar_that_a_cached_piece_needs_does_not_flicker(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"auto-130"}],["c",10,"div",{"className":"aspect-[3/4]"}],["c",20,"div",{}],
        ["a",5,10],["a",5,20],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    for class in ["", "bg-on", "", "bg-on"] {
        rig.batch(&format!(r#"[["p",20,{{"className":"{class}"}},[]]]"#));
        for _ in 0..4 {
            assert_eq!((client(&rig), height(rig.bounds(10))), ((90.0, 130.0), 120.0));
            rig.frame();
        }
        assert_eq!(next_frame(&mut rig), 0, "no frame asked for");
    }
}

/// Whatever came before, a page ends up laid out as if it were new.
#[gpui::test]
fn scrollbars_around_pieces_match_a_new_page(cx: &mut TestAppContext) {
    // Box 5, in box 4, holds the pieces 10 and 16 (in the plain box 15), which wrap, and the
    // sibling 20.
    let boxes = ["w-100 h-80", "w-100 h-100", "w-100 h-200", "w-200 h-80"];
    let siblings = ["", "h-30", "h-40", "h-80", "h-200", "h-1200", "wrap"];
    let items = ["item", "h-30", "h-40", "w-100 h-30"];
    let page = |state: &[usize; 4], put: &str| {
        format!(
            r#"[["c",4,"div",{{"className":"{}"}}],["c",5,"div",{{"className":"auto-full"}}],["a",4,5],
            ["c",10,"div",{{"className":"wrap"}}],["c",11,"div",{{"className":"item"}}],["c",12,"div",{{"className":"{}"}}],["a",10,11],["a",10,12],["a",5,10],
            ["c",15,"div",{{}}],["c",16,"div",{{"className":"wrap"}}],["c",17,"div",{{"className":"item"}}],["c",18,"div",{{"className":"{}"}}],["a",16,17],["a",16,18],["a",15,16],["a",5,15],
            ["c",20,"div",{{"className":"{}"}}],["a",5,20],{put}]"#,
            boxes[state[0]], items[state[1]], items[state[2]], siblings[state[3]]
        )
    };
    let ids = [4, 5, 10, 11, 12, 15, 16, 17, 18, 20];
    // The plain box 15 shows the space beside the scrollbar.
    let all = |rig: &mut Rig| ids.map(|id| rig.bounds(id));
    // xorshift: the same changes in every run.
    let mut random = 0x2545_f491_4f6c_dd1du64;
    let mut pick = |n: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random >> 20) as usize % n
    };
    for (place, put) in PLACES {
        let mut state = [1, 0, 0, 1];
        let mut kept = Vec::new();
        {
            let mut rig = open(cx, &page(&state, put), &[10, 16]);
            for _ in 0..60 {
                let what = pick(4);
                state[what] = pick([boxes.len(), items.len(), items.len(), siblings.len()][what]);
                let class = [boxes[state[0]], items[state[1]], items[state[2]], siblings[state[3]]][what];
                rig.batch(&format!(r#"[["p",{},{{"className":"{class}"}},[]]]"#, [4, 12, 18, 20][what]));
                run_frames(&mut rig, place);
                kept.push((state, all(&mut rig)));
            }
        }
        for (step, (state, kept)) in kept.into_iter().enumerate() {
            let mut rig = open(cx, &page(&state, put), &[]);
            assert_eq!(kept, all(&mut rig), "{place}, step {step}: {state:?}");
        }
    }
}

#[gpui::test]
fn parent_width_change_relays_cached_piece_in_the_same_frame(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"w-200"}],["c",10,"div",{}],["t",11,"x"],["a",10,11],["a",5,10],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(width(rig.bounds(10)), 200.0);
    rig.batch(r#"[["p",5,{"className":"w-100"},[]]]"#);
    assert_eq!(width(rig.bounds(10)), 100.0, "the first frame after the batch");
}

#[gpui::test]
fn sibling_that_grows_then_shrinks_a_flex_row_restretches_cached_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"flex w-200"}],["c",10,"div",{"className":"w-100"}],["t",11,"x"],["a",10,11],
        ["c",20,"div",{"className":"w-100 h-40"}],["a",5,10],["a",5,20],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(height(rig.bounds(10)), 40.0, "stretched to the row");
    rig.batch(r#"[["p",20,{"className":"w-100 h-200"},[]]]"#);
    assert_eq!(height(rig.bounds(10)), 200.0, "stretched to the taller row on the first frame");
    rig.settle();
    rig.batch(r#"[["p",20,{"className":"w-100 h-40"},[]]]"#);
    assert_eq!(height(rig.bounds(10)), 40.0, "back to the shorter row on the first frame");
    rig.settle();
    assert_eq!(height(rig.bounds(10)), 40.0, "and it stays there");
}

#[gpui::test]
fn sibling_text_that_grows_a_flex_row_stretches_cached_piece_in_the_same_frame(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"flex w-200"}],["c",10,"div",{"className":"w-100"}],["t",11,"x"],["a",10,11],
        ["c",20,"div",{"className":"w-100"}],["t",21,"y"],["a",20,21],["a",5,10],["a",5,20],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    let before = height(rig.bounds(10));
    rig.batch(r#"[["x",21,"one two three four five six seven eight nine ten eleven twelve"]]"#);
    let row = height(rig.bounds(20));
    assert!(row > before * 2.0, "the sibling wraps: {before} -> {row}");
    assert_eq!(height(rig.bounds(10)), row, "stretched to the row on the first frame");
}

#[gpui::test]
fn sibling_piece_that_grows_then_shrinks_a_grid_row_restretches_cached_piece(cx: &mut TestAppContext) {
    // Two pieces in one grid row; the second one's text wraps to many lines, then back. Its change
    // touches only its own piece: the first follows the row through its cached box.
    let batch = r#"[["c",5,"div",{"className":"grid grid-cols-2 w-200"}],["c",10,"div",{}],["t",11,"x"],["a",10,11],
        ["c",20,"div",{}],["t",21,"y"],["a",20,21],["a",5,10],["a",5,20],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10, 20]);
    let before = height(rig.bounds(10));
    let renders = rig.renders(10);
    rig.batch(r#"[["x",21,"one two three four five six seven eight nine ten eleven twelve"]]"#);
    let row = height(rig.bounds(20));
    assert!(row > before * 2.0, "the second piece wraps: {before} -> {row}");
    assert_eq!(height(rig.bounds(10)), row, "the first piece stretches to the row on the first frame");
    rig.settle();
    rig.batch(r#"[["x",21,"y"]]"#);
    assert_eq!(height(rig.bounds(20)), before);
    assert_eq!(height(rig.bounds(10)), before, "the row shrinks back on the first frame");
    rig.settle();
    assert_eq!(height(rig.bounds(10)), before, "and stays");
    assert!(rig.renders(10) > renders);
}

#[gpui::test]
fn card_added_to_or_removed_from_a_grid_restretches_cached_piece_in_the_same_frame(cx: &mut TestAppContext) {
    // [30 (h-80), piece 10] share a row; a card put first moves 10 into a row of its own.
    let batch = r#"[["c",5,"div",{"className":"grid grid-cols-2 w-200"}],["c",30,"div",{"className":"h-80"}],
        ["c",10,"div",{}],["t",11,"x"],["a",10,11],["a",5,30],["a",5,10],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_eq!(height(rig.bounds(10)), 80.0, "stretched to its row");
    let left = f32::from(rig.bounds(5).origin.x);
    rig.batch(r#"[["c",9,"div",{"className":"h-40"}],["i",5,9,30]]"#);
    let own = height(rig.bounds(10));
    assert!(own < 40.0, "alone in its row it is as tall as its text: {own}");
    assert_eq!(f32::from(rig.bounds(10).origin.x), left, "in the first column");
    rig.settle();
    rig.batch(r#"[["r",5,9]]"#);
    assert_eq!(height(rig.bounds(10)), 80.0, "back beside the tall card on the first frame");
    assert_eq!(f32::from(rig.bounds(10).origin.x), left + 100.0);
}

#[gpui::test]
fn new_first_child_gives_cached_piece_its_divider(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"divide-y"}],["c",10,"div",{}],["t",11,"x"],["a",10,11],["a",5,10],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    let before = height(rig.bounds(10));
    // A new first child: 10 is no longer first, so `divide-y` gives it a 1px top border.
    rig.batch(r#"[["c",9,"div",{"className":"box"}],["i",5,9,10]]"#);
    rig.settle();
    assert_eq!(height(rig.bounds(10)), before + 1.0, "the piece draws its top border");
}

#[gpui::test]
fn grid_placed_piece_keeps_its_column_when_cached(cx: &mut TestAppContext) {
    let batch = r#"[["c",5,"div",{"className":"grid grid-cols-2 w-200"}],["c",10,"div",{"className":"col-start-2 h-40"}],["a",5,10],["a",0,5],
        ["c",30,"span",{}],["t",31,"x"],["a",30,31],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10]);
    let left = f32::from(rig.bounds(5).origin.x);
    let renders = rig.renders(10);
    rig.batch(r#"[["x",31,"y"]]"#);
    rig.frame();
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    assert_eq!(f32::from(rig.bounds(10).origin.x), left + 100.0, "still in the second column");
}

fn green_of(rig: &mut Rig, id: u64) -> f32 {
    match rig.view.read_with(rig.cx, |v, _| v.background_of(id)) {
        Some(gpui::Fill::Color(b)) => b.as_solid().map(|c| c.to_rgb().g).expect("solid"),
        other => panic!("node {id} has no background: {other:?}"),
    }
}

#[gpui::test]
fn variable_cascade_recolours_cached_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"div",{"className":"box bg-accent"}],["a",10,11],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert!(green_of(&mut rig, 11) < 0.01);
    rig.batch(r##"[["v","--accent","#00ff00"]]"##);
    rig.frame();
    assert!(green_of(&mut rig, 11) > 0.99, "the cached piece drew the new accent");
}

#[gpui::test]
fn checkbox_toggled_in_reused_piece_repaints(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"label",{"className":"box has-[:checked]:bg-on"}],["c",11,"input",{"type":"checkbox","checked":false,"onChange":true}],["a",10,11],
        ["c",30,"span",{}],["t",31,"x"],["a",30,31],["a",0,10],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10]);
    let renders = rig.renders(10);
    rig.batch(r#"[["x",31,"y"]]"#);
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was reused");
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(10)), None);
    let at = rig.bounds(11).center();
    rig.cx.simulate_click(at, Modifiers::none());
    rig.frame();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.checked_of(11)), Some(true));
    assert!(rig.renders(10) > renders, "the piece drew the checked box");
    assert!(green_of(&mut rig, 10) > 0.99, "and its has-[:checked] background");
}

/// Piece 10 (built by `piece`, children from id 12) beside piece 20 in a grid row; 20's text
/// grows to many lines, then back. The row must come back to its first height, on the first frame.
fn grid_row_shrinks_back_beside(cx: &mut TestAppContext, piece: &str) {
    let batch = format!(
        r#"[["c",5,"div",{{"className":"grid grid-cols-2 w-200"}}],{piece},
            ["c",20,"div",{{}}],["t",21,"y"],["a",20,21],["a",5,10],["a",5,20],["a",0,5]]"#
    );
    let mut rig = open(cx, &batch, &[10, 20]);
    let first = height(rig.bounds(10));
    rig.batch(r#"[["x",21,"one two three four five six seven eight nine ten eleven twelve thirteen fourteen"]]"#);
    let tall = height(rig.bounds(20));
    assert!(tall > first + 20.0, "the sibling wraps: {first} -> {tall}");
    assert_eq!(height(rig.bounds(10)), tall, "piece 10 stretches to the taller row");
    rig.settle();
    rig.batch(r#"[["x",21,"y"]]"#);
    assert_eq!(height(rig.bounds(10)), first, "the row is back to its first height on the first frame");
    rig.settle();
    assert_eq!(height(rig.bounds(10)), first, "and stays there");
    assert_eq!(height(rig.bounds(20)), first);
}

#[gpui::test]
fn row_shrinks_back_beside_piece_with_flex_1_child(cx: &mut TestAppContext) {
    grid_row_shrinks_back_beside(cx, r#"["c",10,"div",{"className":"flex flex-col"}],["c",12,"div",{"className":"flex-1"}],["t",13,"x"],["a",12,13],["a",10,12]"#);
}

#[gpui::test]
fn row_shrinks_back_beside_piece_with_mt_auto_child(cx: &mut TestAppContext) {
    grid_row_shrinks_back_beside(
        cx,
        r#"["c",10,"div",{"className":"flex flex-col"}],["c",12,"div",{}],["t",13,"x"],["a",12,13],["c",14,"div",{"className":"mt-auto"}],["t",15,"z"],["a",14,15],["a",10,12],["a",10,14]"#,
    );
}

#[gpui::test]
fn row_shrinks_back_beside_piece_with_absolute_inset_0_child(cx: &mut TestAppContext) {
    grid_row_shrinks_back_beside(
        cx,
        r#"["c",10,"div",{"className":"relative"}],["c",12,"div",{}],["t",13,"x"],["a",12,13],["c",14,"div",{"className":"absolute inset-0"}],["a",10,12],["a",10,14]"#,
    );
}

#[gpui::test]
fn row_shrinks_back_beside_flex_row_piece(cx: &mut TestAppContext) {
    grid_row_shrinks_back_beside(
        cx,
        r#"["c",10,"div",{"className":"flex"}],["c",12,"div",{}],["t",13,"x"],["a",12,13],["c",14,"div",{}],["t",15,"z"],["a",14,15],["a",10,12],["a",10,14]"#,
    );
}

#[gpui::test]
fn last_child_margin_counts_so_a_shrinking_row_never_cuts_it(cx: &mut TestAppContext) {
    // A flex column root (its children's margins do not collapse through it) whose last child
    // has `mb-4`: its height includes the 16px.
    let piece = r#"["c",10,"div",{"className":"flex flex-col"}],["c",12,"div",{}],["t",13,"x"],["a",12,13],["c",14,"div",{"className":"mb-4"}],["t",15,"z"],["a",14,15],["a",10,12],["a",10,14]"#;
    let batch = format!(
        r#"[["c",5,"div",{{"className":"grid grid-cols-2 w-200"}}],{piece},
            ["c",20,"div",{{}}],["t",21,"y"],["a",20,21],["a",5,10],["a",5,20],["a",0,5]]"#
    );
    let mut rig = open(cx, &batch, &[10, 20]);
    let first = rig.bounds(10);
    let gap = f32::from(first.bottom()) - f32::from(rig.bounds(14).bottom());
    assert_eq!(gap, 16.0, "the margin is inside the root");
    rig.batch(r#"[["x",21,"one two three four five six seven eight nine ten eleven twelve thirteen fourteen"]]"#);
    rig.settle();
    rig.batch(r#"[["x",21,"y"]]"#);
    assert_eq!(height(rig.bounds(10)), height(first), "no frame where the row cuts the margin");
    let gap = f32::from(rig.bounds(10).bottom()) - f32::from(rig.bounds(14).bottom());
    assert_eq!(gap, 16.0);
}

// Task 10: every style input from outside a piece reaches the cached pieces that read it.

/// Frames until piece `root` is cached and its render count holds.
fn assert_cached(rig: &mut Rig, root: u64) -> u64 {
    rig.settle();
    let renders = rig.renders(root);
    rig.frame();
    assert_eq!(rig.renders(root), renders, "piece {root} is reused before the change");
    renders
}

#[gpui::test]
fn theme_var_change_repaints_cached_descendant(cx: &mut TestAppContext) {
    // The piece sits two levels under the body; its grandchild reads the theme colour.
    let batch = r#"[["c",4,"div",{}],["c",5,"div",{}],["c",10,"div",{}],["c",11,"div",{}],["c",12,"div",{"className":"box bg-ember"}],
        ["a",11,12],["a",10,11],["a",5,10],["a",4,5],["a",0,4]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_cached(&mut rig, 10);
    assert!(green_of(&mut rig, 12) < 0.01, "the fallback colour first");
    rig.batch(r##"[["v","--color-ember","#00ff00"]]"##);
    assert!(green_of(&mut rig, 12) > 0.99, "the batch's own frame drew the new theme colour");
}

#[gpui::test]
fn accent_colour_change_repaints_every_cached_piece(cx: &mut TestAppContext) {
    let mut batch = String::from("[");
    for root in [10u64, 20, 30] {
        batch += &format!(r#"["c",{root},"div",{{}}],["c",{},"div",{{"className":"box bg-ember"}}],["a",{root},{}],["a",0,{root}],"#, root + 1, root + 1);
    }
    batch.pop();
    batch.push(']');
    let mut rig = open(cx, &batch, &[10, 20, 30]);
    for root in [10, 20, 30] {
        assert_cached(&mut rig, root);
        assert!(green_of(&mut rig, root + 1) < 0.01);
    }
    rig.batch(r##"[["v","--color-ember","#00ff00"]]"##);
    for root in [10, 20, 30] {
        assert!(green_of(&mut rig, root + 1) > 0.99, "piece {root} drew the new accent");
    }
}

#[gpui::test]
fn root_attr_change_repaints_cached_piece(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"div",{"className":"box [[data-mode]_&]:bg-on"}],["a",10,11],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_cached(&mut rig, 10);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(11)), None);
    rig.batch(r#"[["rattr","data-mode","dark"]]"#);
    assert!(green_of(&mut rig, 11) > 0.99, "the root attribute's variant applies in the cached piece");
    rig.batch(r#"[["rattr","data-mode",null]]"#);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(11)), None, "and goes when the attribute does");
}

#[gpui::test]
fn group_hover_on_ancestor_restyles_cached_descendant(cx: &mut TestAppContext) {
    // 30: a spacer above. 5: the `group`, outside the piece: a box 6 and piece 10, whose child
    // 11 has `group-hover:`. The pointer goes over 6 (the group, not the piece) and back out.
    let batch = r#"[["c",30,"div",{"className":"box"}],["c",5,"div",{"className":"group"}],["c",6,"div",{"className":"box"}],
        ["c",10,"div",{}],["c",11,"div",{"className":"box group-hover:bg-on"}],["a",10,11],["a",5,6],["a",5,10],["a",0,30],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    let outside = rig.bounds(30).center();
    rig.cx.simulate_mouse_move(outside, None, Modifiers::none());
    rig.cx.run_until_parked();
    let renders = assert_cached(&mut rig, 10);
    let measures = rig.view.read_with(rig.cx, |v, _| v.piece_measures(10));
    let over = rig.bounds(6).center();
    rig.cx.simulate_mouse_move(over, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert!(rig.renders(10) > renders, "entering the group drew the piece again");
    assert!(rig.view.read_with(rig.cx, |v, _| v.piece_measures(10)) > measures, "uncached, so it paints with the group's hover");
    let renders = assert_cached(&mut rig, 10);
    rig.cx.simulate_mouse_move(outside, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert!(rig.renders(10) > renders, "leaving the group drew it again");
}

#[gpui::test]
fn inherited_text_colour_change_reaches_cached_descendant(cx: &mut TestAppContext) {
    // The colour is set two levels above the piece: no touched node is the piece's parent.
    let batch = r#"[["c",4,"div",{"className":"text-red"}],["c",5,"div",{}],["c",10,"div",{}],["c",11,"span",{}],["t",12,"x"],
        ["a",11,12],["a",10,11],["a",5,10],["a",4,5],["a",0,4]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_cached(&mut rig, 10);
    let text = |rig: &mut Rig| rig.view.read_with(rig.cx, |v, _| v.text_color_of(11)).expect("a text colour").to_rgb();
    assert!(text(&mut rig).r > 0.99);
    rig.batch(r#"[["p",4,{"className":"text-green"},[]]]"#);
    let now = text(&mut rig);
    assert!(now.g > 0.99 && now.r < 0.01, "the cached descendant inherits the new colour: {now:?}");
}

#[gpui::test]
fn inherited_font_size_change_remeasures_cached_piece_in_the_same_frame(cx: &mut TestAppContext) {
    // GPUI's view cache follows the inherited text style, but a cached piece keeps its measured
    // size: a larger inherited font must measure it again, in the batch's frame.
    let batch = r#"[["c",4,"div",{"className":"text-12"}],["c",5,"div",{}],["c",10,"div",{}],["c",11,"span",{}],["t",12,"x"],
        ["a",11,12],["a",10,11],["a",5,10],["a",4,5],["a",0,4]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_cached(&mut rig, 10);
    let before = height(rig.bounds(10));
    rig.batch(r#"[["p",4,{"className":"text-40"},[]]]"#);
    let after = height(rig.bounds(10));
    assert!(after > before * 2.0, "the piece grew with the inherited font: {before} -> {after}");
}

#[gpui::test]
fn focus_within_state_change_repaints_cached_piece(cx: &mut TestAppContext) {
    // A `group` outside the piece holds a text field and the piece; focusing the field makes the
    // group focus-within.
    let batch = r#"[["c",5,"div",{"className":"group"}],["c",6,"input",{"type":"text","value":""}],
        ["c",10,"div",{}],["c",11,"div",{"className":"box group-focus-within:bg-on"}],["a",10,11],["a",5,6],["a",5,10],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[10]);
    assert_cached(&mut rig, 10);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(11)), None);
    let view = rig.view.clone();
    rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(6), window, cx)));
    rig.cx.run_until_parked();
    let focused = rig.cx.update(|window, app| view.read(app).focused(window, app));
    assert_eq!(focused, Some(6));
    assert!(green_of(&mut rig, 11) > 0.99, "the cached piece drew group-focus-within");
}

#[gpui::test]
fn has_checked_change_repaints_ancestor_piece(cx: &mut TestAppContext) {
    // Outer piece 10 has `has-[:checked]:`; the checkbox is in inner piece 20; the page checks it.
    let batch = r#"[["c",10,"div",{"className":"box has-[:checked]:bg-on"}],["c",20,"div",{}],["c",21,"input",{"type":"checkbox","checked":false}],
        ["a",20,21],["a",10,20],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10, 20]);
    assert_cached(&mut rig, 10);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(10)), None);
    rig.batch(r#"[["p",21,{"checked":true},[]]]"#);
    assert!(green_of(&mut rig, 10) > 0.99, "the outer piece drew has-[:checked]");
}

#[gpui::test]
fn hover_inside_cached_piece_repaints(cx: &mut TestAppContext) {
    let batch = r#"[["c",30,"div",{"className":"box"}],["c",10,"div",{}],["c",11,"div",{"className":"box hover:bg-on"}],["a",10,11],["a",0,30],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    let outside = rig.bounds(30).center();
    rig.cx.simulate_mouse_move(outside, None, Modifiers::none());
    rig.cx.run_until_parked();
    let renders = assert_cached(&mut rig, 10);
    let over = rig.bounds(11).center();
    rig.cx.simulate_mouse_move(over, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert!(rig.view.read_with(rig.cx, |v, _| v.is_hovered(11)));
    assert!(rig.renders(10) > renders, "the hover drew the piece again");
    let hover = rig.view.read_with(rig.cx, |v, _| v.hover_background(11)).expect("its hover refinement").to_rgb();
    assert!(hover.g > 0.99);
    let renders = assert_cached(&mut rig, 10);
    rig.cx.simulate_mouse_move(outside, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert!(!rig.view.read_with(rig.cx, |v, _| v.is_hovered(11)));
    assert!(rig.renders(10) > renders, "and leaving it");
}

fn resize(rig: &mut Rig, width: f32) {
    rig.cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(700.)));
    rig.cx.run_until_parked();
}

#[gpui::test]
fn width_variant_restyles_cached_piece_on_resize(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{"className":"box"}],["c",11,"div",{"className":"box max-[1000px]:bg-on"}],["a",10,11],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    resize(&mut rig, 1200.);
    assert_cached(&mut rig, 10);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(11)), None);
    resize(&mut rig, 900.);
    assert!(green_of(&mut rig, 11) > 0.99, "the resize frame applied the width variant");
    resize(&mut rig, 1100.);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.background_of(11)), None, "and dropped it when wider again");
}

#[gpui::test]
fn resize_within_a_breakpoint_band_keeps_fixed_width_piece_cached(cx: &mut TestAppContext) {
    // A fixed-width piece whose classes use no width variant the resize crosses keeps its cached
    // layout: the resize frame does not measure it again.
    let batch = r#"[["c",10,"div",{"className":"box"}],["c",11,"div",{"className":"box max-[1000px]:bg-on"}],["a",10,11],["a",0,10]]"#;
    let mut rig = open(cx, batch, &[10]);
    resize(&mut rig, 1200.);
    assert_cached(&mut rig, 10);
    let measures = rig.view.read_with(rig.cx, |v, _| v.piece_measures(10));
    resize(&mut rig, 1100.);
    rig.frame();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_measures(10)), measures, "not measured again");
    assert_eq!(width(rig.bounds(10)), 100.0);
}

#[gpui::test]
fn resize_relays_fluid_piece_in_the_same_frame(cx: &mut TestAppContext) {
    // A piece as wide as the window, and one sized in viewport units, follow a resize in its own
    // frame, with no correction frame.
    let batch = r#"[["c",10,"div",{}],["t",11,"x"],["a",10,11],["c",20,"div",{"className":"w-100"}],["c",21,"div",{"className":"w-vw h-vw"}],["a",20,21],
        ["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10, 20]);
    resize(&mut rig, 1200.);
    assert_cached(&mut rig, 10);
    assert_eq!(width(rig.bounds(10)), 1200.0);
    assert_eq!(width(rig.bounds(21)), 600.0);
    assert_eq!(height(rig.bounds(20)), 60.0);
    resize(&mut rig, 1100.);
    assert_eq!(width(rig.bounds(10)), 1100.0, "the resize frame laid the fluid piece out at the new width");
    assert_eq!(width(rig.bounds(21)), 550.0, "and the viewport-sized one");
    assert_eq!(height(rig.bounds(20)), 55.0, "whose fixed-width root takes its new height");
    assert_eq!(next_frame(&mut rig), 0, "no correction frame");
}


/// An auto-fill grid (`repeat(auto-fill, minmax(148px, 1fr))`, 16px gaps) of eight cards, each a
/// cached piece.
fn autofill_grid(cx: &mut TestAppContext) -> Rig<'_> {
    let mut batch = String::from(r#"[["c",5,"div",{"className":"grid autofill-148 gap-4"}],["a",0,5]"#);
    for n in 0..8u64 {
        let (card, text) = (10 + n, 110 + n);
        batch += &format!(r#",["c",{card},"div",{{}}],["t",{text},"card"],["a",{card},{text}],["a",5,{card}]"#);
    }
    batch.push(']');
    open(cx, &batch, &(10..18).collect::<Vec<_>>())
}

/// Every card sits in its column of a grid `width` wide, as wide as one track.
fn assert_columns(rig: &mut Rig, width: f32, cols: usize, when: &str) {
    let track = (width - 16.0 * (cols as f32 - 1.0)) / cols as f32;
    let left = f32::from(rig.bounds(5).origin.x);
    let top = f32::from(rig.bounds(10).origin.y);
    for n in 0..8usize {
        let b = rig.bounds(10 + n as u64);
        let (col, row) = (n % cols, n / cols);
        let x = f32::from(b.origin.x) - left;
        assert!((x - col as f32 * (track + 16.0)).abs() < 0.5, "{when}: card {n} at x {x}, want column {col} of {cols} (track {track})");
        assert!((width_of(b) - track).abs() < 0.5, "{when}: card {n} is {} wide, want {track}", width_of(b));
        let below = f32::from(b.origin.y) > top + 0.5;
        assert_eq!(below, row > 0, "{when}: card {n} is in row {row}");
    }
}

fn width_of(b: Bounds<Pixels>) -> f32 {
    width(b)
}

#[gpui::test]
fn autofill_grid_of_cached_pieces_reflows_in_the_resize_frame(cx: &mut TestAppContext) {
    let mut rig = autofill_grid(cx);
    resize(&mut rig, 1200.);
    for root in 10..18 {
        assert_cached(&mut rig, root);
    }
    // (1200 + 16) / (148 + 16): 7 columns.
    assert_columns(&mut rig, 1200., 7, "at 1200");
    // 700: 4 columns, on the resize frame itself (no frame after it).
    resize(&mut rig, 700.);
    assert_columns(&mut rig, 700., 4, "the 700 resize frame");
    assert_eq!(next_frame(&mut rig), 0, "no correction frame");
    assert_columns(&mut rig, 700., 4, "after it");
}

#[gpui::test]
fn autofill_grid_of_cached_pieces_reflows_when_the_window_widens(cx: &mut TestAppContext) {
    let mut rig = autofill_grid(cx);
    resize(&mut rig, 700.);
    for root in 10..18 {
        assert_cached(&mut rig, root);
    }
    assert_columns(&mut rig, 700., 4, "at 700");
    resize(&mut rig, 1200.);
    assert_columns(&mut rig, 1200., 7, "the 1200 resize frame");
    assert_eq!(next_frame(&mut rig), 0, "no correction frame");
    assert_columns(&mut rig, 1200., 7, "after it");
}

// ---------------------------------------------------------------------------------------------
// The default policy (`Auto`): each element child of an element with 24 or more element
// children roots a piece (Task 8's checkpoint, decision 3).
// ---------------------------------------------------------------------------------------------

/// `n` list items `first..first + n` under `list`, each a `row` with a text child (`first + 1000 + i`).
fn items(list: u64, first: u64, n: u64, class: &str) -> String {
    (0..n)
        .map(|i| {
            let (id, text) = (first + i, first + 1000 + i);
            format!(r#",["c",{id},"li",{{"className":"{class}"}}],["t",{text},"item {i}"],["a",{id},{text}],["a",{list},{id}]"#)
        })
        .collect()
}

fn roots_of(rig: &mut Rig) -> Vec<u64> {
    rig.view.read_with(rig.cx, |v, _| v.piece_roots())
}

#[gpui::test]
fn auto_policy_makes_chosen_boundaries_pieces(cx: &mut TestAppContext) {
    // A scroller holding a 30-item list (4) and a 23-item list (5).
    let mut batch = String::from(r#"[["c",3,"div",{"className":"scroller"}],["a",0,3],["c",4,"ul",{}],["a",3,4],["c",5,"ul",{}],["a",3,5]"#);
    batch += &items(4, 100, 30, "row");
    batch += &items(5, 200, 23, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    assert_eq!(roots_of(&mut rig), (100..130).collect::<Vec<_>>(), "exactly the 30 items; not the 23-item list, the lists or the scroller");
    // Every item is drawn where an uncached build puts it.
    assert_eq!(height(rig.bounds(129)), 30.0);
    assert_eq!(f32::from(rig.bounds(101).origin.y) - f32::from(rig.bounds(100).origin.y), 30.0);
}

#[gpui::test]
fn auto_policy_skips_text_fields_and_nests_lists(cx: &mut TestAppContext) {
    // List 6: 29 items and a text field (30 element children). Item 300 holds list 7 of 24 items.
    let mut batch = String::from(r#"[["c",6,"ul",{}],["a",0,6]"#);
    batch += &items(6, 300, 29, "");
    batch += r#",["c",340,"input",{"className":"box","value":"","onChange":true}],["a",6,340],["c",7,"ul",{}],["a",300,7]"#;
    batch += &items(7, 400, 24, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    let want: Vec<u64> = (300..329).chain(400..424).collect();
    assert_eq!(roots_of(&mut rig), want, "the items and the nested list's items; not the text field");
    let nested = rig.view.read_with(rig.cx, |v, _| v.piece_nodes(300));
    assert!(nested.contains(&7) && !nested.contains(&400), "the nested items are pieces of their own: {nested:?}");
}

#[gpui::test]
fn scroll_frame_rebuilds_less(cx: &mut TestAppContext) {
    // A 100 px scroller holding a 30-item list (4), and beside it a 30-item list (6).
    let mut batch = String::from(r#"[["c",3,"div",{"className":"scroller"}],["a",0,3],["c",4,"ul",{}],["a",3,4],["c",6,"ul",{}],["a",0,6]"#);
    batch += &items(4, 100, 30, "row");
    batch += &items(6, 300, 30, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    assert_eq!(roots_of(&mut rig).len(), 60);
    let outside = |rig: &mut Rig| (300..330).map(|r| rig.renders(r)).sum::<u64>();
    let before = outside(&mut rig);
    let top = rig.bounds(100).origin.y;
    let at = rig.bounds(3).center();
    rig.profiles();
    for _ in 0..3 {
        rig.cx.update(|window, app| {
            let event = gpui::ScrollEvent {
                source: Default::default(),
                position: at,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-40.))),
                modifiers: Modifiers::none(),
                touch_phase: gpui::TouchPhase::Moved,
            };
            window.dispatch_event(gpui::PlatformInput::Scroll(event), app);
        });
        rig.cx.run_until_parked();
    }
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the wheel frames were profiled");
    assert!(rig.bounds(100).origin.y < top, "the scroller scrolled");
    assert_eq!(outside(&mut rig), before, "the outside list's items (which did not move) were reused");
    // The page's 123 nodes less the outside list's 60 (30 items and their text). The scrolled
    // items re-render (their bounds moved, ruling F4), but none is invalidated, so none renders
    // twice (Task 9 M1).
    for p in &profiles {
        assert!(p.nodes_built <= 123 - 60, "a wheel frame built none of the outside list's nodes: {profiles:?}");
    }
}

#[gpui::test]
fn typing_frame_reuses_every_list_item(cx: &mut TestAppContext) {
    // A controlled text field (5) and a 30-item list (6) beside it.
    let mut batch = String::from(r#"[["c",5,"input",{"className":"box","value":"","onChange":true,"autoFocus":true}],["a",0,5],["c",6,"ul",{}],["a",0,6]"#);
    batch += &items(6, 300, 30, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    rig.frame();
    // The first key turns the input modality to the keyboard (`:focus-visible`), a page-wide
    // input that draws every piece again once; the keys after it are the typing being measured.
    rig.cx.simulate_input("a");
    rig.batch(r#"[["p",5,{"className":"box","value":"a","onChange":true,"autoFocus":true},[]]]"#);
    rig.settle();
    let renders = |rig: &mut Rig| (300..330).map(|r| rig.renders(r)).sum::<u64>();
    let before = renders(&mut rig);
    rig.profiles();
    rig.cx.simulate_input("b");
    rig.cx.run_until_parked();
    assert_eq!(rig.events("input").last().map(|e| e["value"].clone()), Some(Value::from("ab")), "the keystroke was sent");
    // The page's answer touches only the field.
    rig.batch(r#"[["p",5,{"className":"box","value":"ab","onChange":true,"autoFocus":true},[]]]"#);
    rig.cx.run_until_parked();
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the keystroke and answer frames were profiled");
    assert_eq!(renders(&mut rig), before, "no list item rendered");
    // Outside the items: the field and the list (2 of the page's 62 nodes). No piece was
    // invalidated, so none renders twice (Task 9 M1).
    for p in &profiles {
        assert!(p.nodes_built <= 2, "a typing frame built only what is outside the items: {profiles:?}");
    }
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(5, cx)).as_deref(), Some("ab"));
}

/// A grid of two `flex flex-col` cards (10, 20), 150 px tracks: a 3/4 cover (11, 21) and a name
/// (12, 22) that wraps in the second card. HML's game cards have this shape.
const CARDS: &str = r#"[["c",5,"ul",{"className":"grid grid-cols-2 w-300"}],["a",0,5],
    ["c",10,"li",{"className":"flex flex-col"}],["c",11,"div",{"className":"aspect-[3/4]"}],["c",12,"span",{}],["t",13,"ab"],["a",12,13],["a",10,11],["a",10,12],["a",5,10],
    ["c",20,"li",{"className":"flex flex-col"}],["c",21,"div",{"className":"aspect-[3/4]"}],["c",22,"span",{}],["t",23,"a name long enough to wrap at the track"],["a",22,23],["a",20,21],["a",20,22],["a",5,20]]"#;

#[gpui::test]
fn flex_col_card_piece_in_a_grid_measures_at_its_track_width(cx: &mut TestAppContext) {
    let ids = [10u64, 11, 12, 20, 21, 22];
    let uncached: Vec<Bounds<Pixels>> = {
        let mut rig = open(cx, CARDS, &[]);
        ids.iter().map(|id| rig.bounds(*id)).collect()
    };
    assert_eq!(width(uncached[0]), 150.0, "the tracks are 150 px");
    assert_eq!(height(uncached[1]), 200.0, "a 3/4 cover at the track width");
    assert!(height(uncached[5]) > height(uncached[2]) * 1.5, "the long name wraps: {uncached:?}");
    let mut rig = open(cx, CARDS, &[10, 20]);
    for root in [10, 20] {
        assert_cached(&mut rig, root);
    }
    rig.frame();
    for (id, want) in ids.iter().zip(&uncached) {
        let got = rig.bounds(*id);
        assert!(
            (width(got) - width(*want)).abs() < 0.5 && (height(got) - height(*want)).abs() < 0.5,
            "cached node {id} is {got:?}, uncached {want:?}"
        );
    }
}

#[gpui::test]
fn list_that_falls_under_24_items_builds_them_in_place(cx: &mut TestAppContext) {
    let mut batch = String::from(r#"[["c",4,"ul",{}],["a",0,4]"#);
    batch += &items(4, 100, 24, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    assert_eq!(roots_of(&mut rig).len(), 24);
    // The page removes the first item: the 23 left are built in place, where they now sit.
    rig.batch(r#"[["r",4,100]]"#);
    rig.frame();
    rig.frame();
    assert!(roots_of(&mut rig).is_empty(), "no pieces are left: {:?}", roots_of(&mut rig));
    assert_eq!(f32::from(rig.bounds(101).origin.y), f32::from(rig.bounds(4).origin.y), "the new first item is at the top");
    assert_eq!(f32::from(rig.bounds(123).origin.y) - f32::from(rig.bounds(4).origin.y), 22.0 * 30.0, "and the last 22 rows below it");
}


#[gpui::test]
fn focusing_a_field_and_the_first_key_render_no_list_item(cx: &mut TestAppContext) {
    // A controlled text field (5) and a 30-item list (6). The window starts under mouse input;
    // the field takes focus, then the first key switches the input modality to the keyboard.
    // Neither redraws every piece: the vendored GPUI keeps cached views on focus and modality
    // changes, and the host redraws only the pieces those reach (none here).
    let mut batch = String::from(r#"[["c",5,"input",{"className":"box","value":"","onChange":true}],["a",0,5],["c",6,"ul",{}],["a",0,6]"#);
    batch += &items(6, 300, 30, "row");
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    let renders = |rig: &mut Rig| (300..330).map(|r| rig.renders(r)).sum::<u64>();
    let before = renders(&mut rig);
    rig.profiles();
    let view = rig.view.clone();
    rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(5), window, cx)));
    rig.cx.run_until_parked();
    rig.cx.simulate_input("a");
    rig.cx.run_until_parked();
    rig.batch(r#"[["p",5,{"className":"box","value":"a","onChange":true},[]]]"#);
    rig.cx.run_until_parked();
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the focus, key and answer frames were profiled");
    assert_eq!(renders(&mut rig), before, "no list item rendered");
    for p in &profiles {
        assert!(p.nodes_built <= 2, "a frame built only the field and the list: {profiles:?}");
        assert_eq!(p.pieces_rendered, 0, "{profiles:?}");
    }
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(5, cx)).as_deref(), Some("a"));
}

#[gpui::test]
fn focus_style_inside_a_cached_piece_follows_focus(cx: &mut TestAppContext) {
    // Piece 10 holds button 11 (`focus:`); piece 20 holds button 21; piece 30 is elsewhere.
    let batch = r#"[["c",10,"div",{}],["c",11,"button",{"className":"box focus:wide"}],["a",10,11],["a",0,10],
        ["c",20,"div",{}],["c",21,"button",{"className":"box"}],["a",20,21],["a",0,20],["c",30,"div",{"className":"box"}],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10, 20, 30]);
    for root in [10, 20, 30] {
        assert_cached(&mut rig, root);
    }
    let other = rig.renders(30);
    let view = rig.view.clone();
    let focus = |rig: &mut Rig, id| {
        rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(id), window, cx)));
        rig.cx.run_until_parked();
    };
    focus(&mut rig, 11);
    assert_eq!(width(rig.bounds(11)), 50.0, "the focused button in the cached piece drew its focus style");
    focus(&mut rig, 21);
    assert_eq!(width(rig.bounds(11)), 100.0, "and dropped it when focus moved away");
    assert_eq!(rig.renders(30), other, "a piece focus never reached was reused");
}

#[gpui::test]
fn keyboard_modality_redraws_only_the_pieces_it_reaches(cx: &mut TestAppContext) {
    // Piece 10 (`has-[:focus-visible]:`) holds the focused button 11 (`focus-visible:`, a
    // `group`), which holds piece 20 (`group-focus-visible:`). Piece 30 is elsewhere.
    let batch = r#"[["c",10,"div",{"className":"box has-[:focus-visible]:wide"}],["c",11,"button",{"className":"group box focus-visible:wide"}],
        ["c",20,"div",{"className":"box group-focus-visible:wide"}],["a",11,20],["a",10,11],["a",0,10],
        ["c",30,"div",{"className":"box"}],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10, 20, 30]);
    let view = rig.view.clone();
    rig.cx.update(|window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(11), window, cx)));
    rig.settle();
    for root in [10, 20, 30] {
        assert_cached(&mut rig, root);
    }
    let widths = |rig: &mut Rig| (width(rig.bounds(10)), width(rig.bounds(11)), width(rig.bounds(20)));
    assert_eq!(widths(&mut rig), (100.0, 100.0, 100.0), "focused, but not from the keyboard");
    let other = rig.renders(30);
    rig.cx.simulate_keystrokes("shift");
    rig.cx.run_until_parked();
    assert_eq!(widths(&mut rig), (50.0, 50.0, 50.0), "the last input was the keyboard: focus-visible shows in the pieces");
    rig.cx.simulate_mouse_move(gpui::point(gpui::px(900.), gpui::px(600.)), None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(widths(&mut rig), (50.0, 50.0, 50.0), "moving the mouse keeps the ring");
    rig.cx.simulate_click(gpui::point(gpui::px(900.), gpui::px(600.)), Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(widths(&mut rig), (100.0, 100.0, 100.0), "a press removes it, in the pieces too");
    assert_eq!(rig.renders(30), other, "a piece the modality never reached was reused");
}

/// A focused field (5) whose `focus-visible:` style narrows it, under mouse input.
const VISIBLE_FIELD: &str = r#"[["c",5,"input",{"className":"box focus-visible:wide","value":"","onChange":true,"autoFocus":true}],["a",0,5]]"#;

fn field_under_the_mouse(cx: &mut TestAppContext) -> Rig<'_> {
    let mut rig = open_auto(cx, VISIBLE_FIELD);
    rig.cx.simulate_mouse_move(gpui::point(gpui::px(900.), gpui::px(600.)), None, Modifiers::none());
    rig.cx.run_until_parked();
    rig.settle();
    assert_eq!(width(rig.bounds(5)), 100.0, "focused, but the last input was the mouse");
    rig.profiles();
    rig
}

/// The first key after mouse input switches the input modality to the keyboard, which only
/// changes state styles: GPUI routes the key without drawing first (it used to draw before it
/// routed a key into a dirty window, M3 Task 15). The one draw comes after the key.
#[gpui::test]
fn first_key_after_mouse_input_is_not_preceded_by_a_draw(cx: &mut TestAppContext) {
    let mut rig = field_under_the_mouse(cx);
    let draws = |rig: &mut Rig| rig.cx.update(|window, _| window.karui_draws().0);
    let before = draws(&mut rig);
    // One keystroke (`simulate_input` adds empty ones around it).
    let key = gpui::Keystroke::parse("a").unwrap();
    rig.cx.update(|window, app| window.dispatch_keystroke(key, app));
    assert_eq!(rig.events("input").len(), 1, "the key reached the page: {:?}", rig.sent.borrow());
    assert_eq!(draws(&mut rig) - before, 1, "one draw, after the key: none before it was routed");
    assert_eq!(width(rig.bounds(5)), 50.0, "and that draw shows focus-visible");
}

/// Deferred, the modality's styles still show by the frame that draws the key's answer.
#[gpui::test]
fn focus_visible_shows_by_the_frame_that_draws_the_first_keys_answer(cx: &mut TestAppContext) {
    let mut rig = field_under_the_mouse(cx);
    let key = gpui::Keystroke::parse("a").unwrap();
    rig.cx.update(|window, app| window.dispatch_keystroke(key, app));
    rig.batch(r#"[["p",5,{"className":"box focus-visible:wide","value":"a","onChange":true,"autoFocus":true},[]]]"#);
    rig.cx.run_until_parked();
    assert!(!rig.profiles().is_empty(), "the answer was drawn");
    assert_eq!(width(rig.bounds(5)), 50.0, "focus-visible shows");
    assert_eq!(rig.view.read_with(rig.cx, |v, cx| v.input_text(5, cx)).as_deref(), Some("a"));
}

#[gpui::test]
fn keyboard_input_redraws_the_hovered_piece(cx: &mut TestAppContext) {
    // GPUI drops hover styles under keyboard input: the piece under the pointer draws again.
    let batch = r#"[["c",10,"div",{}],["c",11,"div",{"className":"box hover:bg-on"}],["a",10,11],["a",0,10],
        ["c",30,"div",{"className":"box"}],["a",0,30]]"#;
    let mut rig = open(cx, batch, &[10, 30]);
    let over = rig.bounds(11).center();
    rig.cx.simulate_mouse_move(over, None, Modifiers::none());
    rig.cx.run_until_parked();
    let (hovered, other) = (assert_cached(&mut rig, 10), rig.renders(30));
    rig.cx.simulate_keystrokes("shift");
    rig.cx.run_until_parked();
    assert!(rig.renders(10) > hovered, "the hovered piece drew again");
    assert_eq!(rig.renders(30), other, "the other piece was reused");
}

#[gpui::test]
fn card_stretched_by_its_row_does_not_remeasure_the_grid_again(cx: &mut TestAppContext) {
    // A two-column grid (5): a text field (9, built in place) first, then 29 cards, each holding
    // a 30 px row. The field grows from 40 to 80 px. The grid's cards are measured in that frame (a touched node in
    // a grid); card 100, beside the box, comes out taller only because its row stretches it, so
    // its own height did not change and its siblings are not measured again for it.
    let mut batch = String::from(r#"[["c",5,"ul",{"className":"grid grid-cols-2 w-200"}],["a",0,5],["c",9,"input",{"className":"box","value":"","onChange":true}],["a",5,9]"#);
    for i in 0..29u64 {
        let (id, inner) = (100 + i, 200 + i);
        batch += &format!(r#",["c",{id},"li",{{}}],["c",{inner},"div",{{"className":"row"}}],["a",{id},{inner}],["a",5,{id}]"#);
    }
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    assert_eq!(roots_of(&mut rig).len(), 29);
    assert_eq!(height(rig.bounds(100)), 40.0, "card 100 stretches to the box's row");
    let before: Vec<u64> = (100..129).map(|r| rig.renders(r)).collect();
    rig.batch(r#"[["p",9,{"className":"box h-80","value":"","onChange":true},[]]]"#);
    rig.settle();
    assert_eq!(height(rig.bounds(100)), 80.0);
    assert_eq!(height(rig.bounds(101)), 30.0, "the next row keeps its height");
    let renders: Vec<u64> = (100..129).zip(&before).map(|(r, b)| rig.renders(r) - b).collect();
    assert!(renders.iter().all(|n| *n <= 2), "no card measured again after the box's frame (renders per card): {renders:?}");
}

#[gpui::test]
fn flex_row_piece_narrowed_by_a_sibling_piece_wraps_to_its_new_height_in_the_next_frame(cx: &mut TestAppContext, reference: &mut TestAppContext) {
    // A 200 px flex row: piece 10 as wide as its one-word text, piece 20 (`flex-1`) with text that
    // wraps. Piece 10's word grows: 10 widens without getting taller, and 20, narrower, wraps to
    // more lines. 20's height must be what a fresh build gives, once 10's new size is known.
    let page = |word: &str| {
        format!(
            r#"[["c",5,"div",{{"className":"flex w-200"}}],["c",10,"div",{{}}],["t",11,"{word}"],["a",10,11],
            ["c",20,"div",{{"className":"flex-1"}}],["t",21,"one two three four five six seven eight nine ten"],["a",20,21],["a",5,10],["a",5,20],["a",0,5]]"#
        )
    };
    let wide = "wwwwwwwwwwwwwwww";
    let want = {
        let mut rig = open(reference, &page(wide), &[10, 20]);
        (height(rig.bounds(20)), width(rig.bounds(20)))
    };
    let mut rig = open(cx, &page("w"), &[10, 20]);
    let (h, w) = (height(rig.bounds(20)), width(rig.bounds(20)));
    assert!(w > want.1 && h < want.0, "the reference page has 20 narrower and taller: {h}x{w} -> {want:?}");
    rig.batch(&format!(r#"[["x",11,"{wide}"]]"#));
    rig.frame();
    assert_eq!((height(rig.bounds(20)), width(rig.bounds(20))), want, "20 at its new width and wrapped height");
    rig.settle();
    assert_eq!((height(rig.bounds(20)), width(rig.bounds(20))), want, "and it stays there");
}

#[gpui::test]
fn measured_card_cached_again_moves_no_card_after_it(cx: &mut TestAppContext) {
    // A three-column grid 200 px wide (66.67 px tracks) of 30 cards, each a 3:4 box and a word:
    // card and row heights are fractions of a pixel. Card 100's word changes: it is measured, then
    // cached again. Its cached box takes the size it was measured at, fraction included, so the
    // rows after it stay where they were and no other card renders.
    let mut batch = String::from(r#"[["c",5,"ul",{"className":"grid grid-cols-3 w-200"}],["a",0,5]"#);
    for i in 0..30u64 {
        let (id, cover, text) = (100 + i, 200 + i, 300 + i);
        batch += &format!(r#",["c",{id},"li",{{}}],["c",{cover},"div",{{"className":"aspect-[3/4]"}}],["a",{id},{cover}],["t",{text},"card"],["a",{id},{text}],["a",5,{id}]"#);
    }
    batch.push(']');
    let mut rig = open_auto(cx, &batch);
    assert_eq!(roots_of(&mut rig).len(), 30);
    let tops = |rig: &mut Rig| (100..130).map(|r| rig.bounds(r).origin.y).collect::<Vec<_>>();
    let before_tops = tops(&mut rig);
    let before: Vec<u64> = (101..130).map(|r| rig.renders(r)).collect();
    rig.batch(r#"[["x",300,"word"]]"#);
    rig.settle();
    assert_eq!(tops(&mut rig), before_tops, "no card moved");
    let after: Vec<u64> = (101..130).map(|r| rig.renders(r)).collect();
    assert_eq!(after, before, "no other card rendered");
}

// ---------------------------------------------------------------------------------------------
// Task 12: a cached piece that moved is replayed at its new origin (vendored GPUI), so a wheel
// step renders only the items whose visible part changed.
// ---------------------------------------------------------------------------------------------

/// A 100 px `scroller` (3) holding a 3-column grid (4, 300 px wide) of `n` items `100..`. Each
/// item is a clickable 30 px `row` li with a background, holding a span (`2000 + i`) and its text
/// (`3000 + i`): 3 nodes an item, 2 nodes outside the items.
fn scrolled_grid(n: u64) -> String {
    scrolled_grid_with(n, "row bg-accent", "")
}

/// [`scrolled_grid`] with these classes on each item and on its span.
fn scrolled_grid_with(n: u64, item: &str, span: &str) -> String {
    let mut batch = String::from(r#"[["c",3,"div",{"className":"scroller"}],["a",0,3],["c",4,"ul",{"className":"grid grid-cols-3 w-300"}],["a",3,4]"#);
    for i in 0..n {
        let (id, span_id, text) = (100 + i, 2000 + i, 3000 + i);
        batch += &format!(
            r#",["c",{id},"li",{{"className":"{item}","onClick":true}}],["c",{span_id},"span",{{"className":"{span}"}}],["t",{text},"item {i}"],["a",{span_id},{text}],["a",{id},{span_id}],["a",4,{id}]"#
        );
    }
    batch.push(']');
    batch
}

/// One wheel step of `dy` px over the scroller.
fn wheel(rig: &mut Rig, dy: f32) {
    let at = rig.bounds(3).center();
    wheel_at(rig, at, dy);
}

/// One wheel step of `dy` px at `at`.
fn wheel_at(rig: &mut Rig, at: gpui::Point<Pixels>, dy: f32) {
    rig.cx.update(|window, app| {
        let event = gpui::ScrollEvent {
            source: Default::default(),
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
        };
        window.dispatch_event(gpui::PlatformInput::Scroll(event), app);
    });
    rig.cx.run_until_parked();
}

#[gpui::test]
fn scroll_frame_rebuilds_no_list_item(cx: &mut TestAppContext) {
    let mut rig = open_auto(cx, &scrolled_grid(369));
    assert_eq!(roots_of(&mut rig).len(), 369);
    let top = f32::from(rig.bounds(100).origin.y);
    rig.profiles();
    let steps = 60;
    for _ in 0..steps {
        wheel(&mut rig, -40.0);
    }
    let profiles = rig.profiles();
    assert!(profiles.len() >= steps, "every wheel step drew a frame: {}", profiles.len());
    assert_eq!(f32::from(rig.bounds(100).origin.y), top - 40.0 * steps as f32, "the grid scrolled 2400 px");
    // A 40 px step in a 100 px viewport over 30 px rows: the rows whose visible part changed are
    // those cut by an edge, coming into view or leaving it, at most 2 × (⌈40 / 30⌉ + 1) = 6. Every
    // other row is fully in view on both frames, or out of it on both, and is replayed. Each row
    // is 3 items of 3 nodes; the scroller and the grid are built on every frame.
    let (rows, per_row, outside) = (6, 3 * 3, 2);
    let built: u32 = profiles.iter().map(|p| p.nodes_built).sum();
    let bound = steps as u32 * (rows * per_row + outside);
    assert!(built <= bound, "the wheel frames built {built} nodes; at most {bound} (all items: {})", steps * 369 * 3);
}

#[gpui::test]
fn layout_read_after_scroll_matches_drawn_position(cx: &mut TestAppContext) {
    let mut rig = open_auto(cx, &scrolled_grid(369));
    let store = rig.core.borrow().layout_store(1).unwrap();
    // Item 106 (third row) is 60..90 in the scroller, then 20..50: in view on both frames.
    let (before, renders) = (rig.bounds(2006), rig.renders(106));
    wheel(&mut rig, -40.0);
    assert_eq!(rig.renders(106), renders, "the item was replayed at its new place");
    let drawn = rig.bounds(2006);
    assert_eq!(f32::from(drawn.origin.y), f32::from(before.origin.y) - 40.0, "drawn 40 px higher");
    let generation = rig.core.borrow().layout_generation(1).unwrap();
    let read = store.read(2006, generation, Duration::from_millis(500)).expect("the item's span is published");
    assert!(read.visible, "{read:?}");
    assert_eq!((read.x, read.y, read.w, read.h), (f32::from(drawn.origin.x), f32::from(drawn.origin.y), width(drawn), height(drawn)), "the layout store has the drawn position");
}

#[gpui::test]
fn layout_read_of_node_in_reused_piece_is_current_after_origin_moves(cx: &mut TestAppContext) {
    // Piece 10 sits below node 5, which grows from 40 to 80 px and moves the piece down 40 px.
    let batch = r#"[["c",5,"div",{"className":"h-40"}],["c",10,"div",{"className":"w-200"}],["c",11,"div",{"className":"box"}],["a",10,11],
        ["c",20,"div",{"className":"box"}],["a",0,5],["a",0,10],["a",0,20]]"#;
    let mut rig = open(cx, batch, &[10]);
    let store = rig.core.borrow().layout_store(1).unwrap();
    assert_eq!(f32::from(rig.bounds(11).origin.y), 40.0);
    let renders = rig.renders(10);
    rig.profiles();
    rig.batch(r#"[["p",5,{"className":"h-80"},[]]]"#);
    rig.frame();
    assert_eq!(rig.renders(10), renders, "the piece was replayed");
    let built: Vec<u32> = rig.profiles().iter().map(|p| p.nodes_built).collect();
    assert!(built.iter().all(|n| *n <= 2), "no frame built the piece's nodes, only 5 and 20: {built:?}");
    let generation = rig.core.borrow().layout_generation(1).unwrap();
    let read = store.read(11, generation, Duration::from_millis(500)).expect("node 11 is published");
    assert!(read.visible, "{read:?}");
    assert_eq!(read.y, 80.0, "the read follows the moved piece: {read:?}");
    assert_eq!(f32::from(rig.bounds(11).origin.y), 80.0);
}

#[gpui::test]
fn click_in_replayed_piece_after_scroll_hits_moved_item(cx: &mut TestAppContext) {
    let mut rig = open_auto(cx, &scrolled_grid(369));
    let renders = rig.renders(106);
    wheel(&mut rig, -40.0);
    assert_eq!(rig.renders(106), renders, "the item was replayed at its new place");
    // Right of its text, inside the item and away from its span.
    let b = rig.bounds(106);
    let at = gpui::point(b.right() - gpui::px(5.), b.center().y);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(106));
    rig.cx.simulate_click(at, Modifiers::none());
    let clicks = rig.events("click");
    assert_eq!(clicks.len(), 1, "{:?}", rig.sent.borrow());
    assert_eq!(clicks[0]["target"], 106, "the click reached the item drawn there");
}

/// What the frame drew inside `clip`: its quads and glyphs, each with its mask narrowed to what
/// of it shows (a replayed primitive keeps its mask moved with it; a fresh one gets the
/// scroller's, which clips it the same), sorted by place.
fn drawn_in(rig: &mut Rig, clip: Bounds<Pixels>) -> (Vec<String>, Vec<String>) {
    rig.cx.update(|window, _| {
        let s = window.scale_factor();
        let clip = Bounds::new(gpui::point(gpui::ScaledPixels(f32::from(clip.origin.x) * s), gpui::ScaledPixels(f32::from(clip.origin.y) * s)), gpui::size(gpui::ScaledPixels(width(clip) * s), gpui::ScaledPixels(height(clip) * s)));
        let key = |b: &Bounds<gpui::ScaledPixels>| (b.origin.y.0, b.origin.x.0);
        let mut quads: Vec<_> = window
            .painted_quads()
            .into_iter()
            .map(|mut q| {
                q.content_mask.bounds = q.bounds.intersect(&q.content_mask.bounds);
                q.order = 0;
                q
            })
            .filter(|q| !q.content_mask.bounds.is_empty() && clip.contains(&q.content_mask.bounds.center()))
            .collect();
        quads.sort_by(|a, b| key(&a.bounds).partial_cmp(&key(&b.bounds)).unwrap());
        let mut glyphs: Vec<_> = window
            .painted_monochrome_sprites()
            .into_iter()
            .map(|mut g| {
                g.content_mask.bounds = g.bounds.intersect(&g.content_mask.bounds);
                g.order = 0;
                g
            })
            .filter(|g| !g.content_mask.bounds.is_empty() && clip.contains(&g.content_mask.bounds.center()))
            .collect();
        glyphs.sort_by(|a, b| key(&a.bounds).partial_cmp(&key(&b.bounds)).unwrap());
        (quads.iter().map(|q| format!("{q:?}")).collect(), glyphs.iter().map(|g| format!("{g:?}")).collect())
    })
}

#[gpui::test]
fn replayed_list_items_draw_what_a_fresh_render_draws(cx: &mut TestAppContext) {
    let mut rig = open_auto(cx, &scrolled_grid(369));
    let clip = rig.bounds(3);
    wheel(&mut rig, -40.0);
    let renders = rig.total_renders();
    wheel(&mut rig, -60.0);
    assert!(rig.total_renders() - renders < 369, "most items were replayed");
    let replayed = drawn_in(&mut rig, clip);
    // The test platform's text system draws no glyphs, so the comparison rests on the quads.
    assert!(replayed.0.len() >= 9, "items are drawn in the scroller: {replayed:?}");
    // The same frame drawn with every piece rendered afresh (a refresh renders every cached view).
    let before = rig.total_renders();
    rig.cx.update(|window, _| window.refresh());
    rig.cx.run_until_parked();
    assert!(rig.total_renders() >= before + 369, "every item rendered again");
    let fresh = drawn_in(&mut rig, clip);
    assert_eq!(replayed.0, fresh.0, "the replayed quads are the fresh render's");
    assert_eq!(replayed.1, fresh.1, "the replayed glyphs are the fresh render's");
}

/// The middle of the grid's part of the scroller: column 2 (100..200), 50 px down.
fn grid_centre(rig: &mut Rig) -> gpui::Point<Pixels> {
    let b = rig.bounds(3);
    gpui::point(b.left() + gpui::px(150.), b.top() + gpui::px(50.))
}

/// Whether the frame painted a green (`bg-on`) quad over all of node `id`.
fn painted_green(rig: &mut Rig, id: u64) -> bool {
    let b = rig.bounds(id);
    rig.cx.update(|window, _| {
        let s = window.scale_factor();
        window.painted_quads().iter().any(|q| {
            let same = |a: gpui::ScaledPixels, b: Pixels| (a.0 - f32::from(b) * s).abs() < 0.01;
            same(q.bounds.origin.x, b.origin.x)
                && same(q.bounds.origin.y, b.origin.y)
                && same(q.bounds.size.width, b.size.width)
                && same(q.bounds.size.height, b.size.height)
                && q.background.as_solid().is_some_and(|c| c.to_rgb().g > 0.99)
        })
    })
}

#[gpui::test]
fn hover_follows_cards_scrolled_under_a_still_pointer(cx: &mut TestAppContext) {
    // A still pointer over the grid's centre (column 2, row 2 at first: item 104), then a
    // 30 px wheel step there (a wheel event is where the pointer is): item 107 is now under the
    // pointer, 104 above it. Both are fully in view before and after, so both could be replayed.
    let mut rig = open_auto(cx, &scrolled_grid_with(369, "row bg-accent hover:bg-on", ""));
    let at = grid_centre(&mut rig);
    rig.cx.simulate_mouse_move(at, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(2004), "item 104 (its span) is under the pointer");
    assert!(painted_green(&mut rig, 104), "and painted hovered");
    wheel_at(&mut rig, at, -30.0);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.topmost_at(at)), Some(2007), "item 107 (its span) is under the pointer now");
    assert!(painted_green(&mut rig, 107), "the card now under the pointer is painted hovered in the scroll frame");
    assert!(!painted_green(&mut rig, 104), "the card that left the pointer is not");
    assert!(rig.view.read_with(rig.cx, |v, _| v.is_hovered(107) && !v.is_hovered(104)), "the host's hover state follows");
    rig.frame();
    assert!(painted_green(&mut rig, 107) && !painted_green(&mut rig, 104), "and the next frame draws the same");
}

#[gpui::test]
fn group_hover_follows_cards_scrolled_under_a_still_pointer(cx: &mut TestAppContext) {
    // As above, with each card a `group` and its span (as big as it) green on `group-hover:`.
    let mut rig = open_auto(cx, &scrolled_grid_with(369, "row group", "row w-100 group-hover:bg-on"));
    let at = grid_centre(&mut rig);
    rig.cx.simulate_mouse_move(at, None, Modifiers::none());
    rig.cx.run_until_parked();
    assert!(painted_green(&mut rig, 2004), "item 104's span is painted with its group's hover");
    wheel_at(&mut rig, at, -30.0);
    assert!(painted_green(&mut rig, 2007), "the card now under the pointer is painted with its group's hover in the scroll frame");
    assert!(!painted_green(&mut rig, 2004), "the card that left the pointer is not");
    // The groups' hover listeners ran in that frame's fresh paints (marking their users), so a
    // later frame, which replays both cards, draws the same.
    rig.frame();
    assert!(painted_green(&mut rig, 2007) && !painted_green(&mut rig, 2004), "and the next frame too");
}

#[gpui::test]
fn lazy_image_in_replayed_piece_loads_when_moved_near_the_viewport(cx: &mut TestAppContext) {
    use karui_host::images::ImageStatus;
    let register = |mut core: HostCore| {
        let scheme = karui_electron::Scheme {
            scheme: "hml-art".into(),
            standard: true,
            secure: true,
            support_fetch_api: true,
            cors_enabled: true,
        };
        core.handle(karui_electron::UiCommand::RegisterSchemes { schemes: vec![scheme] }, &mut Backend::default());
        core
    };
    // Piece 10, a lazy image, sits 1800 px down, far out of range of the viewport.
    let batch = r#"[["c",5,"div",{"className":"h-1800"}],["c",10,"div",{}],["c",11,"img",{"src":"hml-art://steam/1","loading":"lazy","className":"cover"}],["a",10,11],["a",0,5],["a",0,10]]"#;
    let mut rig = open_with(cx, batch, &[10], register);
    let viewport = rig.cx.update(|window, _| window.viewport_size().height);
    assert!(f32::from(rig.bounds(11).origin.y) > f32::from(viewport) + 600.0, "{:?} in {viewport:?}", rig.bounds(11));
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.image_status(11)), ImageStatus::Idle);
    // The spacer shrinks: the piece moves to 1200 px, still out of view (nothing of it shows on
    // either frame, so GPUI replays it moved), but within the lazy margin.
    let renders = rig.renders(10);
    rig.batch(r#"[["p",5,{"className":"h-1200"},[]]]"#);
    assert_eq!(rig.renders(10), renders, "the batch's frame replayed the piece at its new place");
    // It asked for the frame that draws it again, as its own recorder would have.
    rig.frame();
    assert!(rig.renders(10) > renders, "the piece was drawn again for its image");
    assert_eq!(f32::from(rig.bounds(11).origin.y), 1200.0);
    assert_eq!(rig.view.read_with(rig.cx, |v, _| v.image_status(11)), ImageStatus::Loading, "the image near the viewport is requested");
}

// ---------------------------------------------------------------------------------------------
// Task 12b: a container of cached pieces that moves by a fraction of a device pixel replays its
// cards (HML's first search key hides two sections above the game grid).
// ---------------------------------------------------------------------------------------------

/// A page with, if `sibling`, a 100 px wide 3:4 box (6, 133.33 px tall: 266.67 device pixels at
/// the test window's scale factor 2) above a 3-column grid (5, 200 px wide: 66.67 px tracks) of
/// 24 cards `100..124` (8 rows, all in the test window). Each card has a background, a 3:4 cover (`200 + i`) and a word, so the
/// card and row heights are fractions of a device pixel. Removing the box moves the grid up by a
/// fraction of a device pixel.
fn subpixel_page(sibling: bool) -> String {
    let mut batch = String::from("[");
    if sibling {
        batch += r#"["c",6,"div",{"className":"w-100"}],["c",7,"div",{"className":"aspect-[3/4]"}],["a",6,7],["a",0,6],"#;
    }
    batch += r#"["c",5,"ul",{"className":"grid grid-cols-3 w-200"}],["a",0,5]"#;
    for i in 0..24u64 {
        let (id, cover, text) = (100 + i, 200 + i, 300 + i);
        batch += &format!(r#",["c",{id},"li",{{"className":"bg-accent"}}],["c",{cover},"div",{{"className":"aspect-[3/4]"}}],["a",{id},{cover}],["t",{text},"card"],["a",{id},{text}],["a",5,{id}]"#);
    }
    batch.push(']');
    batch
}

fn card_bounds(rig: &mut Rig) -> Vec<Bounds<Pixels>> {
    (100..124).chain(200..224).map(|id| rig.bounds(id)).collect()
}

/// Opens [`subpixel_page`] with the box, the pointer resting right of the grid (a card that came
/// under it would render for its hover styles, see `hover_follows_cards_scrolled_under_a_still_pointer`).
fn open_subpixel_page(cx: &mut TestAppContext) -> Rig<'_> {
    let mut rig = open_auto(cx, &subpixel_page(true));
    rig.cx.simulate_mouse_move(gpui::point(gpui::px(600.), gpui::px(300.)), None, Modifiers::none());
    rig.cx.run_until_parked();
    rig.settle();
    rig
}

/// Removes the box above the grid (see [`subpixel_page`]) and checks the grid moved by a fraction
/// of a device pixel.
fn remove_box_above_grid(rig: &mut Rig) {
    let s = rig.cx.update(|window, _| window.scale_factor());
    let before = f32::from(rig.bounds(5).origin.y);
    rig.batch(r#"[["r",0,6]]"#);
    let moved = (before - f32::from(rig.bounds(5).origin.y)) * s;
    assert!(moved > 0.0, "the grid moved up: {moved} device pixels");
    // The box was 266.67 device pixels tall, so the grid's unsnapped origin moved by a fraction.
    assert!((moved - 266.67).abs() < 1.0, "it moved by the box's height: {moved} device pixels");
}

#[gpui::test]
fn subpixel_container_move_replays_every_card(cx: &mut TestAppContext, reference: &mut TestAppContext) {
    let want = {
        let mut rig = open_auto(reference, &subpixel_page(false));
        card_bounds(&mut rig)
    };
    let mut rig = open_subpixel_page(cx);
    assert_eq!(roots_of(&mut rig).len(), 24);
    let before: Vec<u64> = (100..124).map(|r| rig.renders(r)).collect();
    rig.profiles();
    remove_box_above_grid(&mut rig);
    let profiles = rig.profiles();
    assert!(!profiles.is_empty(), "the batch drew a frame");
    let rendered: Vec<u64> = (100..124).zip(&before).filter(|(r, b)| rig.renders(*r) != **b).map(|(r, _)| r).collect();
    assert!(rendered.is_empty(), "no card rendered on the move ({} of 24 did: {rendered:?})", rendered.len());
    let pieces: Vec<u32> = profiles.iter().map(|p| p.pieces_rendered).collect();
    assert!(pieces.iter().all(|n| *n == 0), "the move's frame rendered no piece: {pieces:?}");
    assert_eq!(card_bounds(&mut rig), want, "every card is where a fresh build puts it");
    rig.settle();
    assert_eq!(card_bounds(&mut rig), want, "and stays there");
}

#[gpui::test]
fn replayed_card_after_subpixel_move_matches_fresh_render(cx: &mut TestAppContext) {
    let mut rig = open_subpixel_page(cx);
    let renders = rig.total_renders();
    remove_box_above_grid(&mut rig);
    assert_eq!(rig.total_renders(), renders, "the cards were replayed at their new place");
    let all = rig.cx.update(|window, _| Bounds::new(gpui::point(gpui::px(0.), gpui::px(0.)), window.viewport_size()));
    let replayed = drawn_in(&mut rig, all);
    assert!(replayed.0.len() >= 24, "the cards' backgrounds are drawn: {}", replayed.0.len());
    let before = rig.total_renders();
    rig.cx.update(|window, _| window.refresh());
    rig.cx.run_until_parked();
    assert!(rig.total_renders() >= before + 24, "every card rendered again");
    let fresh = drawn_in(&mut rig, all);
    assert_eq!(replayed.0, fresh.0, "the replayed quads are a fresh render's");
    assert_eq!(replayed.1, fresh.1, "the replayed glyphs are a fresh render's");
}

#[gpui::test]
fn tab_reaches_a_button_inside_a_reused_piece(cx: &mut TestAppContext) {
    // A list long enough that each item is a piece, a button in each.
    let mut ops = vec![r#"["c",10,"div",{}]"#.to_owned(), r#"["a",0,10]"#.to_owned()];
    for i in 0..24 {
        let (item, button) = (100 + i, 200 + i);
        ops.push(format!(r#"["c",{item},"div",{{}}]"#));
        ops.push(format!(r#"["c",{button},"button",{{}}]"#));
        ops.push(format!(r#"["a",{item},{button}]"#));
        ops.push(format!(r#"["a",10,{item}]"#));
    }
    let mut rig = open_auto(cx, &format!("[{}]", ops.join(",")));
    let renders = rig.renders(101);
    rig.frame();
    assert!(renders > 0 && rig.renders(101) == renders, "the piece is reused");
    let focused = |rig: &mut Rig| {
        let view = rig.view.clone();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    for expect in [200, 201] {
        rig.batch(r#"[["p",0,{"__focusNext":1},[]]]"#);
        rig.settle();
        assert_eq!(focused(&mut rig), Some(expect));
        assert_eq!(rig.events("focus").last().expect("a focus event")["target"], expect);
    }
    // Backwards past the start: the last item, in a piece nothing has touched.
    for expect in [200, 223] {
        rig.batch(r#"[["p",0,{"__focusNext":-1},[]]]"#);
        rig.settle();
        assert_eq!(focused(&mut rig), Some(expect));
    }
    rig.frame();
    rig.frame();
    assert_eq!(focused(&mut rig), Some(223), "focus stays over frames that reuse the piece");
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

/// The common HML keyboard case (M3 final review M7): Tab onto a `transition-colors
/// focus-visible:ring-2` button, then Space toggles it, so its background transitions and it
/// becomes an animated piece root (Task 13). Its ring is painted outside its own piece's bounds,
/// in the paint-only frames that splice the root, and must stay in place over them.
#[gpui::test]
fn focus_ring_on_an_animated_piece_root_holds_over_splice_frames(cx: &mut TestAppContext) {
    let batch = r#"[["c",11,"button",{"className":"box m-20 bg-accent transition-colors focus-visible:ring-2"}],
        ["c",20,"div",{"className":"box"}],["c",5,"div",{}],["a",5,11],["a",5,20],["a",0,5]]"#;
    let mut rig = open(cx, batch, &[]);
    let ringed = |rig: &mut Rig| rig.cx.update(|window, _| red_rect(window));
    let tick = |rig: &mut Rig| {
        rig.cx.executor().advance_clock(Duration::from_millis(16));
        let n = rig.cx.update(|window, cx| window.simulate_next_frame(cx));
        rig.cx.run_until_parked();
        n
    };
    assert_eq!(ringed(&mut rig), None);
    rig.cx.simulate_keystrokes("tab");
    rig.settle();
    rig.batch(r#"[["p",0,{"__focusNext":1},[]]]"#);
    rig.frame();
    let focused = {
        let view = rig.view.clone();
        rig.cx.update(|window, app| view.read(app).focused(window, app))
    };
    assert_eq!(focused, Some(11), "Tab focused the button");
    let button = rig.bounds(11);
    let around = Some((f32::from(button.origin.x) - 2.0, f32::from(button.origin.y) - 2.0, width(button) + 4.0, height(button) + 4.0));
    assert_eq!(ringed(&mut rig), around, "the ring shows on the next frame");
    // Space: the page toggles the button on, and its background starts to transition.
    rig.batch(r#"[["p",11,{"className":"box m-20 bg-accent transition-colors focus-visible:ring-2 bg-on"},[]]]"#);
    rig.frame();
    assert_eq!(ringed(&mut rig), around, "the ring holds in the frame the transition starts");
    let (_, splices_before) = rig.cx.update(|window, _| window.karui_draws());
    let mut frames = 0;
    while tick(&mut rig) > 0 {
        frames += 1;
        assert!(frames < 30, "the transition never ended");
        assert_eq!(rig.view.read_with(rig.cx, |v, _| v.piece_roots()), [11], "the animating button is a piece");
        assert_eq!(ringed(&mut rig), around, "the ring holds in animation frame {frames}");
    }
    let (_, splices) = rig.cx.update(|window, _| window.karui_draws());
    assert!(frames >= 5, "the background transition ran: {frames} frames");
    assert!(splices > splices_before, "the animation frames spliced the root");
    rig.settle();
    rig.frame();
    assert_eq!(ringed(&mut rig), around, "and stays once the piece is cached");
}

#[gpui::test]
fn focus_ring_inside_cached_piece_shows(cx: &mut TestAppContext) {
    let batch = r#"[["c",10,"div",{}],["c",11,"button",{"className":"box m-20 focus-visible:ring-2"}],["a",10,11],
        ["c",20,"div",{}],["c",21,"span",{}],["t",22,"other"],["a",21,22],["a",20,21],["c",5,"div",{}],["a",5,10],["a",5,20],["a",0,5]]"#;
    // (In a wrapper: `__focusNext` is an op on node 0, which would re-measure its own children.)
    let mut rig = open(cx, batch, &[10, 20]);
    let ringed = |rig: &mut Rig| rig.cx.update(|window, _| red_rect(window));
    let (focused, other) = (rig.renders(10), rig.renders(20));
    rig.frame();
    assert_eq!((rig.renders(10), rig.renders(20), ringed(&mut rig)), (focused, other, None), "both pieces reused, no ring");
    // The Tab key itself switches the input modality; the page's answer then moves the focus.
    rig.cx.simulate_keystrokes("tab");
    rig.settle();
    let (focused, other) = (rig.renders(10), rig.renders(20));
    rig.batch(r#"[["p",0,{"__focusNext":1},[]]]"#);
    rig.frame();
    let button = rig.bounds(11);
    let around = Some((f32::from(button.origin.x) - 2.0, f32::from(button.origin.y) - 2.0, width(button) + 4.0, height(button) + 4.0));
    assert_eq!(ringed(&mut rig), around, "the ring shows on the next frame");
    assert!(rig.renders(10) > focused, "the focused piece drew again");
    assert_eq!(rig.renders(20), other, "the untouched piece was reused");
    // And stays while the piece is replayed.
    rig.settle();
    let cached = rig.renders(10);
    rig.frame();
    assert_eq!((rig.renders(10), ringed(&mut rig)), (cached, around));
}
