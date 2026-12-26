//! The host-side image pipeline: decode and downscale, the loader's sources, and the view's
//! lazy loading, `load`/`error` events and memory release, on GPUI's test platform.

use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use gpui::{TestAppContext, VisualTestContext, px, size};
use karui_electron::{Scheme, UiCommand, UiEvent, WindowOp};
use karui_host::commands::{HostCore, WindowBackend};
use karui_host::images::{ImageDone, ImageKey, ImageLoader, ImageStatus, decode_to_render_image, decode_to_render_image_at};
use karui_host::view::{EventSink, WindowView};
use karui_tree::{StyleTable, Tree, decode_batch};
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;

fn encode(image: image::DynamicImage, format: image::ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// A `w` x `h` image whose colour changes along both axes.
fn gradient(w: u32, h: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90])
    }))
}

fn png_data_url(w: u32, h: u32) -> String {
    let bytes = encode(gradient(w, h), image::ImageFormat::Png);
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn dims(image: &gpui::RenderImage) -> (i32, i32) {
    let s = image.size(0);
    (s.width.0, s.height.0)
}

#[test]
fn downscales_to_target() {
    let jpeg = encode(gradient(600, 900), image::ImageFormat::Jpeg);
    let cover = decode_to_render_image(&jpeg, (160, 214), true).unwrap();
    assert_eq!(cover.frame_count(), 1);
    assert_eq!(dims(&cover), (160, 214));
    let (w, h) = dims(&decode_to_render_image(&jpeg, (160, 214), false).unwrap());
    assert_eq!(h, 214);
    assert!(w <= 160 && w > 100, "contain width {w}");
}

#[test]
fn decodes_every_format() {
    for format in [
        image::ImageFormat::Png,
        image::ImageFormat::Jpeg,
        image::ImageFormat::Gif,
        image::ImageFormat::WebP,
    ] {
        let image = match format {
            image::ImageFormat::Gif | image::ImageFormat::WebP => {
                image::DynamicImage::ImageRgba8(gradient(40, 30).to_rgba8())
            }
            _ => gradient(40, 30),
        };
        let bytes = encode(image, format);
        let decoded = decode_to_render_image(&bytes, (32, 32), false)
            .unwrap_or_else(|e| panic!("{format:?}: {e:#}"));
        assert_eq!(dims(&decoded).0, 32, "{format:?}");
    }
    assert!(decode_to_render_image(b"not an image", (32, 32), true).is_err());
}

#[test]
fn bgra_order() {
    let red = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 0, 0, 255]),
    ));
    let png = encode(red, image::ImageFormat::Png);
    let image = decode_to_render_image(&png, (1, 1), true).unwrap();
    assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
}

fn key(url: &str, w: u32, h: u32) -> ImageKey {
    ImageKey {
        url: url.into(),
        width_px: w,
        height_px: h,
        cover: true,
        position: ImageKey::CENTER,
        shrink_only: false,
    }
}

#[test]
fn object_position_picks_the_cover_crop() {
    // 200 x 100: the left half red, the right half blue. A 100 x 100 cover keeps one half.
    let img = image::RgbaImage::from_fn(200, 100, |x, _| if x < 100 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) });
    let png = encode(image::DynamicImage::ImageRgba8(img), image::ImageFormat::Png);
    let first = |pos: [u16; 2]| decode_to_render_image_at(&png, (100, 100), true, pos).unwrap().as_bytes(0).unwrap()[..4].to_vec();
    // BGRA.
    assert_eq!(first([0, 500]), [0, 0, 255, 255], "object-position: left keeps the red half");
    assert_eq!(first([1000, 500]), [255, 0, 0, 255], "object-position: right keeps the blue half");
}

fn wait_done(rx: &async_channel::Receiver<ImageDone>) -> ImageDone {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(done) = rx.try_recv() {
            return done;
        }
        assert!(Instant::now() < deadline, "no ImageDone within 20 s");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn data_url_decodes_inline() {
    let (tx, rx) = async_channel::unbounded();
    let loader = ImageLoader::new(vec![], tx);
    loader.request(key(&png_data_url(64, 64), 32, 32), None);
    match wait_done(&rx) {
        ImageDone::Ready(k, image) => assert_eq!((k.width_px, dims(&image)), (32, (32, 32))),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unreachable_src_emits_one_error() {
    let (tx, rx) = async_channel::unbounded();
    let loader = ImageLoader::new(vec![], tx);
    loader.request(key("https://127.0.0.1:9/x.png", 32, 32), None);
    assert!(matches!(wait_done(&rx), ImageDone::Failed(..)));
    std::thread::sleep(Duration::from_millis(200));
    assert!(rx.try_recv().is_err(), "a second ImageDone");
    // An unsupported scheme fails at once, also once.
    loader.request(key("ftp://example.invalid/x.png", 32, 32), None);
    assert!(matches!(wait_done(&rx), ImageDone::Failed(..)));
    assert!(rx.try_recv().is_err());
}

struct NoWindows;

impl WindowBackend for NoWindows {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, _: u32, _: &[u64], _: karui_tree::Cascade) {}
    fn quit(&mut self, _: i32) {}
}

#[test]
fn protocol_scheme_goes_to_main() {
    let (events, mut main_events) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let scheme = Scheme {
        scheme: "hml-art".into(),
        standard: true,
        secure: true,
        support_fetch_api: true,
        cors_enabled: true,
    };
    core.handle(
        UiCommand::RegisterSchemes {
            schemes: vec![scheme],
        },
        &mut NoWindows,
    );
    assert_eq!(core.image_schemes(), vec!["hml-art".to_owned()]);

    let (tx, rx) = async_channel::unbounded();
    let loader = Arc::new(ImageLoader::new(core.image_schemes(), tx));
    core.attach_image_loader(&loader);
    let url = "hml-art://steam/1";
    assert!(loader.is_protocol_url(url) && !loader.is_protocol_url("https://x/y.png"));
    let request_id = core.next_protocol_request(url.into());
    loader.request(key(url, 32, 32), Some(request_id));

    let UiEvent::ProtocolRequest {
        request_id: got,
        url: got_url,
        method,
        ..
    } = main_events.try_recv().expect("a request to main")
    else {
        panic!("not a ProtocolRequest");
    };
    assert_eq!(
        (got, got_url.as_str(), method.as_str()),
        (request_id, url, "GET")
    );

    let png = encode(gradient(50, 80), image::ImageFormat::Png);
    core.handle(
        UiCommand::ProtocolResponse {
            request_id,
            status: 200,
            headers: vec![],
            body: png,
        },
        &mut NoWindows,
    );
    match wait_done(&rx) {
        ImageDone::Ready(k, image) => {
            assert_eq!((k.url.as_str(), dims(&image).0 <= 32), (url, true))
        }
        other => panic!("{other:?}"),
    }
    // A 404 from the handler is a failure.
    let request_id = core.next_protocol_request("hml-art://steam/2".into());
    loader.request(key("hml-art://steam/2", 32, 32), Some(request_id));
    core.handle(
        UiCommand::ProtocolResponse {
            request_id,
            status: 404,
            headers: vec![],
            body: vec![],
        },
        &mut NoWindows,
    );
    assert!(matches!(wait_done(&rx), ImageDone::Failed(..)));
}

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "spacer":{"variant":"base","order":1,"decl":{"height":{"px":3000},"width":{"px":50}}},
            "cover":{"variant":"base","order":2,"decl":{"width":{"px":100},"height":{"px":150},"objectFitCover":true}},
            "art":{"variant":"base","order":5,"decl":{"width":{"px":90},"height":{"px":135},"objectFitCover":true}},
            "scroller":{"variant":"base","order":3,"decl":{"height":{"px":400},"overflowY":"scroll"}},
            "icon":{"variant":"base","order":4,"decl":{"width":{"px":20},"height":{"px":20}}}
        },"root":{"fontSize":14}}"#,
    )
    .unwrap()
}

struct Rig {
    sent: Rc<RefCell<Vec<Value>>>,
    core: Rc<RefCell<HostCore>>,
}

impl Rig {
    fn events(&self, kind: &str, target: u64) -> usize {
        self.sent
            .borrow()
            .iter()
            .filter(|e| e["type"] == kind && e["target"] == target)
            .count()
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    batch: &str,
) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext, Rig) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    let page = core.clone();
    let (view, cx) = cx.add_window_view(move |_, _| {
        WindowView::new(core, 1)
            .with_polled_images()
            .with_sink(sink)
    });
    cx.run_until_parked();
    (view, cx, Rig { sent, core: page })
}

/// Draws frames (the test platform has no frame loop) until `done` or 20 s pass; the image
/// workers are real threads.
fn settle(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.update(|window, app| {
            window.refresh();
            window.simulate_next_frame(app);
        });
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "did not settle within 20 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn frames(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        settle(cx, |_| true);
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[gpui::test]
fn unreachable_src_sends_one_error_event(cx: &mut TestAppContext) {
    let batch =
        r#"[["c",3,"img",{"src":"https://127.0.0.1:9/x.png","className":"cover"}],["a",0,3]]"#;
    let (view, cx, rig) = open(cx, batch);
    settle(cx, |cx| {
        view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Failed
    });
    frames(cx, 3);
    assert_eq!(rig.events("error", 3), 1, "{:?}", rig.sent.borrow());
    assert_eq!(rig.events("load", 3), 0);
    assert_eq!(
        view.read_with(cx, |v, _| v.image_request_count()),
        1,
        "never retried"
    );
}

#[gpui::test]
fn image_loads_once_and_is_released_with_its_node(cx: &mut TestAppContext) {
    let url = png_data_url(300, 450);
    let batch = format!(r#"[["c",3,"img",{{"src":"{url}","className":"cover"}}],["a",0,3]]"#);
    let (view, cx, rig) = open(cx, &batch);
    settle(cx, |cx| {
        view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Ready
    });
    frames(cx, 3);
    assert_eq!(rig.events("load", 3), 1);
    assert_eq!(rig.events("error", 3), 0);
    // Decoded at the drawn size: 100 x 150 at the test platform's scale of 2 is 200 x 300; the
    // height goes up to a multiple of 64 and the width follows the box's shape.
    let (count, bytes) = view.read_with(cx, |v, _| v.decoded_images());
    assert_eq!(count, 1);
    assert_eq!(cx.update(|window, _| window.scale_factor()), 2.0);
    assert_eq!(bytes, 216 * 320 * 4);
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 1);

    // The node goes away: its decoded image is released.
    let mut empty = Tree::new();
    empty
        .apply(decode_batch(r#"[["c",4,"div",{}],["a",0,4]]"#).unwrap())
        .unwrap();
    rig.core
        .borrow_mut()
        .attach_static_page(1, 1, empty, styles());
    frames(cx, 2);
    assert_eq!(view.read_with(cx, |v, _| v.decoded_images()), (0, 0));
}

#[gpui::test]
fn lazy_image_loads_when_visible(cx: &mut TestAppContext) {
    let url = png_data_url(200, 300);
    // The image sits 3000 px down; the window is 1024 x 768 at first.
    let batch = format!(
        r#"[["c",3,"div",{{"className":"spacer"}}],["c",4,"img",{{"src":"{url}","loading":"lazy","className":"cover"}}],
            ["a",0,3],["a",0,4]]"#
    );
    let (view, cx, rig) = open(cx, &batch);
    frames(cx, 4);
    assert!(
        view.read_with(cx, |v, _| v.bounds_of(4))
            .is_some_and(|b| f32::from(b.origin.y) > 2900.0)
    );
    assert_eq!(
        view.read_with(cx, |v, _| (v.image_status(4), v.image_request_count())),
        (ImageStatus::Idle, 0)
    );
    assert_eq!(rig.events("load", 4) + rig.events("error", 4), 0);

    // A taller window brings it into range: it is requested, loads and says so.
    cx.simulate_resize(size(px(1024.), px(3400.)));
    settle(cx, |cx| {
        view.read_with(cx, |v, _| v.image_status(4)) == ImageStatus::Ready
    });
    frames(cx, 2);
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 1);
    assert_eq!(rig.events("load", 4), 1);

    // Far out of range again: the decoded image is released.
    cx.simulate_resize(size(px(1024.), px(768.)));
    frames(cx, 3);
    assert_eq!(
        view.read_with(cx, |v, _| (v.image_status(4), v.decoded_images())),
        (ImageStatus::Idle, (0, 0))
    );
}

fn scale_of(cx: &mut VisualTestContext) -> f32 {
    cx.update(|window, _| window.scale_factor())
}

#[gpui::test]
fn coloured_svg_is_rasterised_at_its_laid_out_size(cx: &mut TestAppContext) {
    let batch = r##"[["c",3,"svg",{"viewBox":"0 0 1024 1024","className":"icon"}],
        ["c",4,"circle",{"cx":"512","cy":"512","r":"500","fill":"#ff9a3c"}],["a",3,4],["a",0,3]]"##;
    let (view, cx, _rig) = open(cx, batch);
    frames(cx, 4);
    let scale = scale_of(cx);
    let side = (20.0 * scale).ceil() as usize;
    let (count, bytes) = view.read_with(cx, |v, _| v.decoded_images());
    assert_eq!((count, bytes), (1, side * side * 4), "a 20 px logo at scale {scale}, not 1024 x 1024");
}

#[gpui::test]
fn image_without_css_size_keeps_a_fixed_decode(cx: &mut TestAppContext) {
    let url = png_data_url(300, 300);
    let batch = format!(r#"[["c",3,"img",{{"src":"{url}"}}],["a",0,3]]"#);
    let (view, cx, rig) = open(cx, &batch);
    settle(cx, |cx| view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Ready);
    frames(cx, 2);
    let first = view.read_with(cx, |v, _| (v.decoded_images(), v.bounds_of(3)));
    frames(cx, 6);
    let later = view.read_with(cx, |v, _| (v.decoded_images(), v.bounds_of(3)));
    assert_eq!(first, later, "the layout must not feed back into the decode");
    assert_eq!(later.0, (1, 256 * 256 * 4));
    let scale = scale_of(cx);
    let height = f32::from(later.1.unwrap().size.height);
    assert!((height - 256.0 / scale).abs() < 0.5, "laid out {height} points high at scale {scale}");
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 1);
    assert_eq!(rig.events("load", 3), 1);
}

#[gpui::test]
fn a_failed_refetch_never_takes_a_loaded_picture_away(cx: &mut TestAppContext) {
    let url = png_data_url(200, 300);
    let batch = format!(r#"[["c",3,"img",{{"src":"{url}","className":"cover"}}],["a",0,3]]"#);
    let (view, cx, rig) = open(cx, &batch);
    settle(cx, |cx| view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Ready);
    frames(cx, 2);
    assert_eq!(rig.events("load", 3), 1);
    // The same URL fails later (a refetch at another size, say): the page is not told and the
    // picture stays.
    let failed = ImageDone::Failed(key(&url, 32, 32), "network down".into());
    view.update(cx, |v, cx| {
        v.feed_image_done(failed);
        cx.notify();
    });
    frames(cx, 3);
    assert_eq!(rig.events("error", 3), 0, "{:?}", rig.sent.borrow());
    assert_eq!(view.read_with(cx, |v, _| v.image_status(3)), ImageStatus::Ready);
    let before = view.read_with(cx, |v, _| v.image_request_count());
    frames(cx, 3);
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), before, "no refetch loop");
}

#[test]
fn cancelled_requests_never_fetch() {
    let (tx, rx) = async_channel::unbounded();
    let loader = ImageLoader::new(vec![], tx);
    let visible = key(&png_data_url(64, 64), 32, 32);
    loader.set_wanted([visible.clone()].into_iter().collect());
    // Thirty far-away requests (each would fail if it were fetched), then the visible one.
    for n in 0..30 {
        loader.request(key(&format!("https://127.0.0.1:9/far{n}.png"), 32, 32), None);
    }
    loader.request(visible.clone(), None);
    let (mut ready, mut cancelled) = (0, 0);
    while ready + cancelled < 31 {
        match wait_done(&rx) {
            ImageDone::Ready(k, _) => {
                assert_eq!(k, visible);
                ready += 1;
            }
            ImageDone::Cancelled(_) => cancelled += 1,
            other => panic!("a far request was fetched: {other:?}"),
        }
    }
    assert_eq!((ready, cancelled), (1, 30));
}

#[test]
fn app_scheme_bodies_are_requested_only_when_a_worker_starts_the_job() {
    let (events, mut main_events) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let scheme = Scheme { scheme: "hml-art".into(), standard: true, secure: true, support_fetch_api: true, cors_enabled: true };
    core.handle(UiCommand::RegisterSchemes { schemes: vec![scheme] }, &mut NoWindows);
    let (tx, rx) = async_channel::unbounded();
    let loader = Arc::new(ImageLoader::with_port(core.image_schemes(), tx, Some(core.protocol_port())));
    core.attach_image_loader(&loader);
    let visible = key("hml-art://steam/visible", 32, 32);
    loader.set_wanted([visible.clone()].into_iter().collect());
    for n in 0..20 {
        loader.request(key(&format!("hml-art://steam/far{n}"), 32, 32), None);
    }
    loader.request(visible.clone(), None);
    // Only the wanted one reaches the main process.
    let deadline = Instant::now() + Duration::from_secs(20);
    let event = loop {
        if let Ok(event) = main_events.try_recv() {
            break event;
        }
        assert!(Instant::now() < deadline, "no protocol request");
        std::thread::sleep(Duration::from_millis(5));
    };
    let UiEvent::ProtocolRequest { request_id, url, .. } = event else { panic!("not a ProtocolRequest") };
    assert_eq!(url, "hml-art://steam/visible");
    core.handle(
        UiCommand::ProtocolResponse { request_id, status: 200, headers: vec![], body: encode(gradient(40, 40), image::ImageFormat::Png) },
        &mut NoWindows,
    );
    let (mut ready, mut cancelled) = (0, 0);
    while ready + cancelled < 21 {
        match wait_done(&rx) {
            ImageDone::Ready(..) => ready += 1,
            ImageDone::Cancelled(_) => cancelled += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((ready, cancelled), (1, 20));
    std::thread::sleep(Duration::from_millis(100));
    assert!(main_events.try_recv().is_err(), "a cancelled job asked the main process for its body");
}

/// A folder of its own under the temp dir, with a 40 x 60 `logo.png` in `art/`.
fn app_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("karui-images-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(dir.join("art/logo.png"), encode(gradient(40, 60), image::ImageFormat::Png)).unwrap();
    // A picture beside the app folder: a page must not reach it with `..`.
    std::fs::write(dir.parent().unwrap().join(format!("karui-outside-{}.png", std::process::id())), encode(gradient(8, 8), image::ImageFormat::Png)).unwrap();
    dir
}

#[gpui::test]
fn img_loads_file_url_and_app_relative_path(cx: &mut TestAppContext) {
    let dir = app_dir("sources");
    let outside = format!("../karui-outside-{}.png", std::process::id());
    // `file:///C:/x` on Windows (forward slashes: the batch is JSON), `file:///x` elsewhere.
    let path = dir.join("art/logo.png").display().to_string().replace('\\', "/");
    let file_url = if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") };
    let batch = format!(
        r#"[["c",3,"img",{{"src":"{file_url}","className":"icon"}}],
            ["c",4,"img",{{"src":"art/logo.png","className":"icon"}}],
            ["c",5,"img",{{"src":"app://art/logo.png","className":"icon"}}],
            ["c",6,"img",{{"src":"app:///art/logo.png","className":"icon"}}],
            ["c",7,"img",{{"src":"{outside}","className":"icon"}}],
            ["c",8,"img",{{"src":"app://../karui-outside-x.png","className":"icon"}}],
            ["c",9,"img",{{"src":"art/%2e%2e/%2e%2e/karui-outside-x.png","className":"icon"}}],
            ["a",0,3],["a",0,4],["a",0,5],["a",0,6],["a",0,7],["a",0,8],["a",0,9]]"#
    );
    let (view, cx, rig) = open(cx, &batch);
    rig.core.borrow_mut().set_page_dir(1, dir.clone());
    settle(cx, |cx| {
        (3..=6).all(|id| view.read_with(cx, |v, _| v.image_status(id)) == ImageStatus::Ready)
            && (7..=9).all(|id| view.read_with(cx, |v, _| v.image_status(id)) == ImageStatus::Failed)
    });
    frames(cx, 2);
    for id in 3..=6 {
        assert_eq!(rig.events("load", id), 1, "node {id}: {:?}", rig.sent.borrow());
    }
    // Paths that climb out of the app folder are refused (and the page hears the error), the
    // file next to it is never read.
    for id in 7..=9 {
        assert_eq!((rig.events("error", id), rig.events("load", id)), (1, 0), "node {id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_loader_reads_file_urls() {
    let dir = app_dir("loader");
    let (tx, rx) = async_channel::unbounded();
    let loader = ImageLoader::new(vec![], tx);
    loader.request(key(&format!("file://{}", dir.join("art/logo.png").display()), 32, 32), None);
    assert!(matches!(wait_done(&rx), ImageDone::Ready(..)));
    loader.request(key(&format!("file://{}", dir.join("art/missing.png").display()), 32, 32), None);
    assert!(matches!(wait_done(&rx), ImageDone::Failed(..)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn offline_mode_reads_only_a_set_variable() {
    use karui_host::images::offline_from_env;
    assert!(!offline_from_env(None), "inert unless the variable is set");
    assert!(!offline_from_env(Some("")));
    assert!(!offline_from_env(Some("0")));
    assert!(offline_from_env(Some("1")));
}

#[test]
fn an_offline_loader_fails_http_images_without_connecting() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/cover.png", listener.local_addr().unwrap());
    let (tx, rx) = async_channel::unbounded();
    let loader = ImageLoader::new(vec![], tx).offline(true);
    loader.request(key(&url, 32, 32), None);
    loader.request(key(&url.replace("http://", "https://"), 32, 32), None);
    for _ in 0..2 {
        match wait_done(&rx) {
            ImageDone::Failed(_, message) => assert!(message.contains("offline"), "{message}"),
            _ => panic!("an offline http(s) image must fail"),
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(listener.accept().is_err(), "the offline loader opened a connection");
    // data: and file: images still load offline.
    let dir = app_dir("offline");
    loader.request(key(&format!("file://{}", dir.join("art/logo.png").display()), 32, 32), None);
    assert!(matches!(wait_done(&rx), ImageDone::Ready(..)));
    let _ = std::fs::remove_dir_all(&dir);
    // Without offline mode the same URL is fetched: the listener sees the connection.
    let (tx, rx) = async_channel::unbounded();
    let online = ImageLoader::new(vec![], tx).offline(false);
    online.request(key(&url, 32, 32), None);
    let start = Instant::now();
    let conn = loop {
        if let Ok((conn, _)) = listener.accept() {
            break conn;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the online loader never connected");
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(conn);
    assert!(matches!(wait_done(&rx), ImageDone::Failed(..)));
}

/// The decoded bytes of a `source` cover drawn in a box of class `class`.
fn cover_bytes(cx: &mut TestAppContext, source: (u32, u32), class: &str) -> usize {
    let url = png_data_url(source.0, source.1);
    let batch = format!(r#"[["c",3,"img",{{"src":"{url}","className":"{class}"}}],["a",0,3]]"#);
    let (view, cx, _rig) = open(cx, &batch);
    settle(cx, |cx| view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Ready);
    frames(cx, 2);
    view.read_with(cx, |v, _| v.decoded_images()).1
}

#[gpui::test]
fn cover_decoded_at_drawn_size_not_source_size(cx: &mut TestAppContext) {
    // 90 x 135 at scale 2: 180 x 270 device pixels.
    let bytes = cover_bytes(cx, (1024, 1536), "art");
    assert_eq!(bytes, 192 * 288 * 4);
    assert!(bytes <= 192 * 320 * 4);
}

#[gpui::test]
fn cover_never_decoded_larger_than_source(cx: &mut TestAppContext) {
    assert_eq!(cover_bytes(cx, (64, 96), "art"), 64 * 96 * 4);
}

#[test]
fn a_small_source_is_cropped_to_the_box_shape_not_enlarged() {
    let png = encode(gradient(100, 100), image::ImageFormat::Png);
    let cover = decode_to_render_image(&png, (192, 288), true).unwrap();
    assert_eq!(dims(&cover), (67, 100));
}

#[gpui::test]
fn cover_redecoded_when_drawn_larger(cx: &mut TestAppContext) {
    let url = png_data_url(1024, 1536);
    let page = |class: &str| format!(r#"[["c",3,"img",{{"src":"{url}","className":"{class}"}}],["a",0,3]]"#);
    let (view, cx, rig) = open(cx, &page("art"));
    settle(cx, |cx| view.read_with(cx, |v, _| v.image_status(3)) == ImageStatus::Ready);
    frames(cx, 2);
    assert_eq!(view.read_with(cx, |v, _| v.decoded_images()), (1, 192 * 288 * 4));
    let mut larger = Tree::new();
    larger.apply(decode_batch(&page("cover")).unwrap()).unwrap();
    rig.core.borrow_mut().attach_static_page(1, 1, larger, styles());
    settle(cx, |cx| view.read_with(cx, |v, _| v.decoded_images()) == (1, 216 * 320 * 4));
    assert_eq!(view.read_with(cx, |v, _| v.image_request_count()), 2);
}

/// As [`open`], with finished images coming in through the view's own pump (as in the app), not
/// polled at each frame, and the window's keys going to the page. Image `hml-art://` URLs go to a
/// protocol handler that never answers: the test reports their decodes itself, from its own
/// thread (GPUI's test scheduler refuses wake-ups from worker threads).
fn open_pumped<'a>(cx: &'a mut TestAppContext, batch: &str) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext, Rig) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let scheme = Scheme { scheme: "hml-art".into(), standard: true, secure: true, support_fetch_api: true, cors_enabled: true };
    core.handle(UiCommand::RegisterSchemes { schemes: vec![scheme] }, &mut NoWindows);
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let sink: EventSink = {
        let sent = sent.clone();
        Rc::new(move |json| sent.borrow_mut().push(serde_json::from_str(&json).unwrap()))
    };
    cx.update(karui_host::text_input::bind_keys);
    let page = core.clone();
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let mut view = WindowView::new(core, 1).with_sink(sink);
        view.attach(window, cx);
        view
    });
    cx.update(|window, _| window.activate_window());
    for _ in 0..2 {
        cx.update(|window, app| {
            window.refresh();
            window.simulate_next_frame(app);
        });
        cx.run_until_parked();
    }
    (view, cx, Rig { sent, core: page })
}

/// Frames built since the last call.
fn frames_built(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext) -> usize {
    cx.update(|window, app| {
        view.update(app, |v, _| {
            v.close_frame_profile(window);
            v.take_frame_profiles().len()
        })
    })
}

/// Reports image node `id`'s decode to the view's pump, as a worker would, and lets the pump run
/// (no frame).
fn decode_arrives(view: &gpui::Entity<WindowView>, cx: &mut VisualTestContext, id: u64) {
    let key = view.read_with(cx, |v, _| v.image_wanted_key(id)).expect("the image wants a decode");
    let png = encode(gradient(8, 12), image::ImageFormat::Png);
    let picture = Arc::new(karui_host::images::decode_for_key(&png, &key).unwrap());
    assert!(view.read_with(cx, |v, _| v.send_image_done(ImageDone::Ready(key, picture))), "the pump is running");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.decoded_images().0), 1, "the pump took the decode in");
}

/// A decode that comes in between frames draws nothing there and then: the next frame draws the
/// cover (its `load` event goes out at the end of that frame).
#[gpui::test]
fn decoded_cover_is_drawn_by_the_next_frame(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"img",{"src":"hml-art://steam/1","className":"cover"}],["a",0,3]]"#;
    let (view, cx, rig) = open_pumped(cx, batch);
    assert_eq!(view.read_with(cx, |v, _| v.image_status(3)), ImageStatus::Loading);
    frames_built(&view, cx);
    decode_arrives(&view, cx, 3);
    assert_eq!(frames_built(&view, cx), 0, "the decode drew nothing between frames");
    assert_eq!(rig.events("load", 3), 0);
    cx.update(|window, app| window.simulate_next_frame(app));
    cx.run_until_parked();
    assert!(frames_built(&view, cx) >= 1, "the next frame drew");
    assert_eq!(view.read_with(cx, |v, _| v.image_status(3)), ImageStatus::Ready);
    assert_eq!(rig.events("load", 3), 1, "the next frame drew the cover: {:?}", rig.sent.borrow());
}

/// A key that comes after a decode and before the next frame is not held behind a draw of the
/// cover (GPUI draws a dirty window before it routes a key): the window is not dirty then.
#[gpui::test]
fn key_after_a_decode_is_not_preceded_by_a_draw(cx: &mut TestAppContext) {
    let batch = r#"[["c",3,"img",{"src":"hml-art://steam/1","className":"cover"}],["a",0,3],
        ["c",5,"input",{"className":"icon","value":"","onChange":true,"autoFocus":true}],["a",0,5]]"#;
    let (view, cx, rig) = open_pumped(cx, batch);
    assert_eq!(rig.events("focus", 5), 1, "the field has focus: {:?}", rig.sent.borrow());
    frames_built(&view, cx);
    decode_arrives(&view, cx, 3);
    assert_eq!(frames_built(&view, cx), 0, "nothing was drawn before the key");
    cx.simulate_input("a");
    assert_eq!(rig.events("input", 5), 1, "the key reached the page: {:?}", rig.sent.borrow());
    cx.update(|window, app| window.simulate_next_frame(app));
    cx.run_until_parked();
    assert_eq!(rig.events("load", 3), 1, "the cover was drawn: {:?}", rig.sent.borrow());
}
