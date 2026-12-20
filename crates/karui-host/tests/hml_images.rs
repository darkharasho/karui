//! HML's real grid with its covers: loads them, scrolls the whole grid top to bottom and back,
//! and reports the process's RSS and the decoded-image cache at each step (no real window:
//! GPUI renders offscreen).
//!
//! `KARUI_IMAGES_DIR=<dir> XDG_CONFIG_HOME=<prepared profile> cargo test --release -p karui-host
//! --test hml_images -- --nocapture`. Without the variable it prints SKIPPED.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, HeadlessAppContext, PlatformInput, Point, ScrollDelta, ScrollEvent, point, px};
use karui_host::images::ImageStatus;
use karui_host::launch::{AppOptions, Host};
use karui_host::view::WindowView;
use karui_tree::{NodeKind, Tag, Tree};

const TIMEOUT: Duration = Duration::from_secs(120);

fn stage() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stage/karui");
    dir.join("package.json").exists().then_some(dir)
}

fn rss_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn images_of(tree: &Tree) -> Vec<u64> {
    let mut out = Vec::new();
    let mut stack = vec![0u64, 1];
    while let Some(id) = stack.pop() {
        if let Some(node) = tree.node(id) {
            if matches!(&node.kind, NodeKind::Element { tag: Tag::Img, .. }) {
                out.push(id);
            }
            stack.extend(node.children.iter().copied());
        }
    }
    out
}

struct Rig {
    cx: HeadlessAppContext,
    host: Host,
    window: AnyWindowHandle,
}

impl Rig {
    fn settle(&mut self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            self.cx.run_until_parked();
            let window = self.window;
            self.cx.update_window(window, |_, window, app| window.simulate_next_frame(app)).ok();
            self.cx.run_until_parked();
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wc(&self) -> u32 {
        (0..8).find(|wc| self.host.core().borrow().tree(*wc).is_some_and(|t| t.count_reachable(Tag::Img) > 0)).unwrap_or(0)
    }

    /// (images in the tree, ready, failed, loading, idle) and (decoded images, their bytes).
    fn report(&mut self) -> ([usize; 5], (usize, usize)) {
        let ids = {
            let core = self.host.core();
            let core = core.borrow();
            images_of(core.tree(self.wc()).expect("a page"))
        };
        let window = self.window;
        self.cx
            .update_window(window, |root, _, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view").read(app);
                let mut counts = [ids.len(), 0, 0, 0, 0];
                for id in &ids {
                    counts[match view.image_status(*id) {
                        ImageStatus::Ready => 1,
                        ImageStatus::Failed => 2,
                        ImageStatus::Loading => 3,
                        ImageStatus::Idle => 4,
                    }] += 1;
                }
                (counts, view.decoded_images())
            })
            .unwrap()
    }

    fn scroll(&mut self, at: Point<gpui::Pixels>, dy: f32) {
        let event = ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() };
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_event(PlatformInput::Scroll(event), app)).unwrap();
        self.settle(60);
    }

    /// Draws until no image is loading (at most `limit`); returns how long it took.
    fn wait_loaded(&mut self, limit: Duration) -> Duration {
        let start = Instant::now();
        self.settle(400);
        while start.elapsed() < limit && self.report().0[3] > 0 {
            self.settle(100);
        }
        start.elapsed()
    }

    fn line(&mut self, what: &str) {
        let (counts, (cached, bytes)) = self.report();
        println!(
            "{what}: rss {} MB; imgs {} (ready {}, failed {}, loading {}, idle {}); decoded {cached} = {:.1} MB",
            rss_kb() / 1024,
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            bytes as f64 / 1048576.0
        );
    }
}

#[test]
fn hml_covers_and_scroll() {
    let Some(out) = std::env::var_os("KARUI_IMAGES_DIR").map(PathBuf::from) else {
        println!("SKIPPED: KARUI_IMAGES_DIR is not set");
        return;
    };
    let Some(stage) = stage() else { panic!("no stage; run node scripts/stage-hml.mjs") };
    let host = Host::start(AppOptions { app_dir: stage, ..Default::default() }).expect("starting the host");
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans")),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|app| host.attach(app));
    let start = Instant::now();
    let ready = |host: &Host| (0..8).any(|wc| host.core().borrow().tree(wc).is_some_and(|t| t.count_reachable(Tag::Img) >= 10));
    while !ready(&host) {
        assert!(start.elapsed() < TIMEOUT, "no first screen within {TIMEOUT:?}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let window = *host.windows().first().expect("a window is open");
    let mut rig = Rig { cx, host, window };
    // Covers come over the network and from the main process: give them time.
    let took = rig.wait_loaded(Duration::from_secs(60));
    rig.settle(500);
    println!("first screen's covers loaded in {took:?}");
    rig.line("first screen");
    let first = rss_kb();
    let (first_counts, (first_cached, _)) = rig.report();
    assert!(first_counts[1] > 0, "no cover was ready on the first screen: {first_counts:?}");
    let size = rig.cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
    let at = point(size.width / 2.0, size.height / 2.0);
    std::fs::create_dir_all(&out).unwrap();
    let shot = |rig: &mut Rig, name: &str| {
        rig.settle(100);
        let image = rig.cx.capture_screenshot(window).expect("rendering the window");
        image.save(out.join(format!("{name}.png"))).unwrap();
    };
    shot(&mut rig, "images-first");

    let (mut peak_cached, mut peak_bytes) = (0, 0);
    for _ in 0..120 {
        rig.scroll(at, -400.0);
        let (_, (cached, bytes)) = rig.report();
        (peak_cached, peak_bytes) = (peak_cached.max(cached), peak_bytes.max(bytes));
    }
    let took = rig.wait_loaded(Duration::from_secs(60));
    println!("bottom's covers loaded in {took:?}");
    rig.line("bottom");
    for _ in 0..120 {
        rig.scroll(at, 400.0);
        let (_, (cached, bytes)) = rig.report();
        (peak_cached, peak_bytes) = (peak_cached.max(cached), peak_bytes.max(bytes));
    }
    let took = rig.wait_loaded(Duration::from_secs(60));
    println!("back at top: covers loaded again in {took:?}");
    rig.settle(500);
    rig.line("back at top");
    shot(&mut rig, "images-back-at-top");
    let last = rss_kb();
    println!(
        "peak decoded {peak_cached} images, {:.1} MB; RSS first {} MB, after the round trip {} MB ({:+.1}%)",
        peak_bytes as f64 / 1048576.0,
        first / 1024,
        last / 1024,
        (last as f64 / first as f64 - 1.0) * 100.0
    );
    let (_, (back_cached, _)) = rig.report();
    assert!(
        back_cached * 2 >= first_cached && back_cached <= first_cached * 2,
        "decoded images at the top again: {back_cached}, first screen {first_cached}"
    );
    // Decoded pixels stay within the viewport plus the kept band on both sides (x1.5 slack for
    // rounding up to 32 px).
    let scale = rig.cx.update_window(window, |_, window, _| window.scale_factor()).unwrap();
    let (vw, vh) = (f32::from(size.width), f32::from(size.height));
    let bound = vw * (vh + 2.0 * karui_host::images::KEEP_MARGIN) * scale * scale * 4.0 * 1.5;
    assert!((peak_bytes as f32) <= bound, "peak decoded {peak_bytes} bytes > {bound}");
    assert!(last as f64 <= first as f64 * 1.2, "RSS grew more than 20%: {first} kB -> {last} kB");

    rig.host.request_close();
    let start = Instant::now();
    while rig.host.exited().is_none() && start.elapsed() < Duration::from_secs(20) {
        rig.settle(40);
    }
    let Rig { host, .. } = rig;
    println!("exit {}", host.finish());
}
