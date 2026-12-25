//! `backdrop-filter: blur()` and `filter: blur()` drawn by the real renderer (Task 24), captured
//! offscreen: wgpu's headless renderer on Linux, Direct3D 11's on Windows. A hard black/white edge
//! must come out as a ramp of greys about 2 sigma wide each side, inside the blurred box only.
#![cfg(any(target_os = "linux", target_os = "windows"))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AppContext as _, HeadlessAppContext, PlatformHeadlessRenderer, px, size};
use image::RgbaImage;
use karui_host::commands::HostCore;
use karui_host::view::WindowView;
use karui_tree::{StyleTable, Tree, decode_batch};
use tokio::sync::mpsc::unbounded_channel;

const W: u32 = 240;
const H: u32 = 120;

fn styles() -> StyleTable {
    StyleTable::from_json(
        r##"{"classes":{
        "root":{"variant":"base","order":1,"decl":{"position":"relative","width":{"px":240},"height":{"px":120},"background":{"color":[0,0,0,1]}}},
        "white-half":{"variant":"base","order":2,"decl":{"position":"absolute","left":{"px":0},"top":{"px":0},"width":{"px":120},"height":{"px":120},"background":{"color":[1,1,1,1]}}},
        "glass":{"variant":"base","order":3,"decl":{"position":"absolute","left":{"px":60},"top":{"px":40},"width":{"px":120},"height":{"px":40},"radius":8,"backdropBlur":8}},
        "soft":{"variant":"base","order":4,"decl":{"blur":8}},
        "softer":{"variant":"base","order":6,"decl":{"blur":40}},
        "small-square":{"variant":"base","order":7,"decl":{"position":"absolute","left":{"px":150},"top":{"px":40},"width":{"px":40},"height":{"px":40},"background":{"color":[1,1,1,1]},"blur":6}},
        "tint":{"variant":"base","order":5,"decl":{"background":{"color":[1,0,0,0.5]}}}
    },"root":{"fontSize":14}}"##,
    )
    .unwrap()
}

fn renderer() -> anyhow::Result<Option<Box<dyn PlatformHeadlessRenderer>>> {
    #[cfg(target_os = "linux")]
    {
        gpui_platform::current_headless_renderer()
    }
    #[cfg(target_os = "windows")]
    {
        Ok(Some(Box::new(gpui_renderer_d3d11::D3D11HeadlessRenderer::new()?)))
    }
}

/// Draws `batch` (a page whose root is node 2, class `root`) and returns the window's pixels.
fn capture(batch: &str) -> RgbaImage {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));

    #[cfg(target_os = "linux")]
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    #[cfg(target_os = "windows")]
    let text = Arc::new(gpui::NoopTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), renderer);
    let window = cx
        .open_window(size(px(W as f32), px(H as f32)), |_, app| app.new(|_| WindowView::new(core, 1)))
        .expect("opening the window");
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, app| window.simulate_next_frame(app)).unwrap();
    }
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into()).expect("rendering the window");
    if let Some(dir) = std::env::var_os("KARUI_BLUR_PNG_DIR") {
        let name = format!("blur-{:08x}.png", batch.len() as u32 ^ batch.bytes().map(u32::from).sum::<u32>());
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
    image
}

/// The window's scale factor (the test platform's is 2): coordinates below are logical px.
fn scale(image: &RgbaImage) -> u32 {
    image.width() / W
}

fn rgba(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let s = scale(image);
    image.get_pixel(x * s, y * s).0
}

fn grey(image: &RgbaImage, x: u32, y: u32) -> u8 {
    rgba(image, x, y)[1]
}

/// The pixels in row `y`, from `x0` to `x1`, that are neither black nor white.
fn ramp(image: &RgbaImage, y: u32, x0: u32, x1: u32) -> Vec<(u32, u8)> {
    (x0..x1).map(|x| (x, grey(image, x, y))).filter(|&(_, g)| g > 12 && g < 243).collect()
}

/// The edge at x = 120 is a ramp about 2 sigma (16 px) wide each side, falling from left to right.
fn assert_blurred_edge(image: &RgbaImage, y: u32) {
    let ramp = ramp(image, y, 90, 150);
    assert!(ramp.len() >= 16, "row {y}: only {} grey pixels across the edge: {ramp:?}", ramp.len());
    let (left, right) = (grey(image, 112, y), grey(image, 128, y));
    assert!(left > 150 && left < 250, "row {y}: 8 px left of the edge is {left}");
    assert!(right > 5 && right < 105, "row {y}: 8 px right of the edge is {right}");
    let middle = grey(image, 120, y);
    assert!((90..=165).contains(&middle), "row {y}: the edge itself is {middle}, not mid-grey");
    let falling = (100..140).all(|x| grey(image, x, y) + 2 >= grey(image, x + 1, y));
    assert!(falling, "row {y}: the ramp is not monotonic");
}

fn assert_hard_edge(image: &RgbaImage, y: u32) {
    let ramp = ramp(image, y, 90, 150);
    assert!(ramp.len() <= 2, "row {y}: the edge outside the blur is soft: {ramp:?}");
}

#[test]
fn backdrop_blur_spreads_a_hard_edge_under_the_box_only() {
    let batch = r#"[["c",2,"div",{"className":"root"}],["c",3,"div",{"className":"white-half"}],["c",4,"div",{"className":"glass"}],["a",2,3],["a",2,4],["a",0,2]]"#;
    let image = capture(batch);
    assert_eq!((image.width(), image.height()), (W * scale(&image), H * scale(&image)));
    // The box is y 40..80: its middle rows are blurred, the rows above and below are not.
    for y in [52, 60, 68] {
        assert_blurred_edge(&image, y);
    }
    for y in [10, 30, 90, 110] {
        assert_hard_edge(&image, y);
    }
    // Far from the edge the colours are unchanged, inside the box too.
    assert!(grey(&image, 70, 60) > 250 && grey(&image, 170, 60) < 5);
}

#[test]
fn backdrop_blur_goes_under_the_nodes_own_background() {
    // A half-transparent red background on the glass box is painted over the blurred backdrop.
    let batch = r#"[["c",2,"div",{"className":"root"}],["c",3,"div",{"className":"white-half"}],["c",4,"div",{"className":"glass tint"}],["a",2,3],["a",2,4],["a",0,2]]"#;
    let image = capture(batch);
    let px = rgba(&image, 120, 60);
    assert!(px[0] > 150, "the tint is on top: {px:?}");
    assert!((40..=100).contains(&px[1]), "the blurred grey shows through the tint: {px:?}");
}

#[test]
fn layer_blur_spreads_the_subtree() {
    // The white half itself is blurred: its edge at x = 120 spreads on every row (it is the
    // window's full height), and the black root behind it is not blurred.
    let batch = r#"[["c",2,"div",{"className":"root"}],["c",3,"div",{"className":"white-half soft"}],["a",2,3],["a",0,2]]"#;
    let image = capture(batch);
    for y in [30, 60, 90] {
        assert_blurred_edge(&image, y);
    }
    assert!(grey(&image, 40, 60) > 250, "the white is still white far from its edge");
    assert!(grey(&image, 200, 60) < 5, "the black root is not lightened far from the edge");
    for y in [4, 60, 116] {
        for x in [0, 8, 112, 116, 120, 124, 128, 136] {
            let (got, want) = (f64::from(grey(&image, x, y)), expected_white(f64::from(x), f64::from(y), 8.0));
            // At the window's edges the half-resolution texels are coarser against the cut-off.
            let tolerance = if x < 8 || y < 8 || y > 112 { 16.0 } else { 8.0 };
            assert!((got - want).abs() <= tolerance, "({x}, {y}) is {got}, the Gaussian gives {want:.0}");
        }
    }
    // CSS blurs the layer with transparency around it, so its edge at the window's edge fades.
    let edge = grey(&image, 0, 60);
    assert!((90..=180).contains(&edge), "the layer's edge at x = 0 is {edge}, not faded");
}

/// The standard normal CDF (Abramowitz and Stegun 7.1.26, error below 1.5e-7).
fn phi(z: f64) -> f64 {
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    let erf = 1.0 - poly * (-x * x).exp();
    0.5 * (1.0 + if z < 0.0 { -erf } else { erf })
}

/// What CSS draws at (x, y) for the white half (x 0..120, y 0..120) blurred with `sigma` on
/// black: the Gaussian of the box, with transparency around it.
fn expected_white(x: f64, y: f64, sigma: f64) -> f64 {
    let along = |p: f64| phi((120.0 - p) / sigma) - phi((0.0 - p) / sigma);
    255.0 * along(x) * along(y)
}

#[test]
fn a_large_layer_blur_keeps_its_gaussian_shape() {
    // blur-2xl (sigma 40) is blurred at a lower resolution; it must still match the Gaussian.
    let batch = r#"[["c",2,"div",{"className":"root"}],["c",3,"div",{"className":"white-half softer"}],["a",2,3],["a",0,2]]"#;
    let image = capture(batch);
    for y in [20, 60, 100] {
        for x in [10, 40, 80, 120, 160, 200, 230] {
            let (got, want) = (f64::from(grey(&image, x, y)), expected_white(f64::from(x), f64::from(y), 40.0));
            assert!((got - want).abs() <= 10.0, "({x}, {y}) is {got}, the Gaussian gives {want:.0}");
        }
    }
    let falling = (60..200).all(|x| grey(&image, x, 60) + 2 >= grey(&image, x + 1, 60));
    assert!(falling, "the ramp is not monotonic");
}

#[test]
fn a_small_layer_away_from_the_origin_blurs_in_place() {
    // A 40 px white square at (150, 40), blurred with sigma 6: its layer texture covers only
    // its region, offset from the window's origin, and must land at the same pixels.
    let batch = r#"[["c",2,"div",{"className":"root"}],["c",3,"div",{"className":"small-square"}],["a",2,3],["a",0,2]]"#;
    let image = capture(batch);
    let along = |p: f64, low: f64, high: f64| phi((high - p) / 6.0) - phi((low - p) / 6.0);
    let expected = |x: f64, y: f64| 255.0 * along(x, 150.0, 190.0) * along(y, 40.0, 80.0);
    for (x, y) in [(170, 60), (150, 60), (190, 60), (170, 40), (170, 80), (144, 60), (196, 60), (170, 34), (170, 86), (150, 40), (160, 50)] {
        let (got, want) = (f64::from(grey(&image, x, y)), expected(f64::from(x), f64::from(y)));
        assert!((got - want).abs() <= 10.0, "({x}, {y}) is {got}, the Gaussian gives {want:.0}");
    }
    // Nothing outside the blur's reach.
    for (x, y) in [(120, 60), (220, 60), (170, 10), (170, 110), (40, 60)] {
        assert!(grey(&image, x, y) < 3, "({x}, {y}) is lit");
    }
}
