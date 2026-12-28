//! Draws HML's real first screen through the GPUI view and saves it as a PNG, rendered offscreen
//! by GPUI itself (so only the app's own pixels are captured, never the desktop).
//!
//! `KARUI_SCREENSHOT_DIR=<dir> XDG_CONFIG_HOME=<prepared profile> cargo test --release -p
//! karui-host --test screenshot -- --nocapture`. Without the variable it prints SKIPPED. On Windows
//! the profile is in `APPDATA`. The app is target/stage/karui, or the one in `KARUI_SCREENSHOT_APP`,
//! such as an unpacked installer's `resources/app`.
#![cfg(any(target_os = "linux", windows))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::HeadlessAppContext;
use karui_host::launch::{AppOptions, Host};
use karui_tree::Tag;

const TIMEOUT: Duration = Duration::from_secs(120);

fn stage() -> Option<PathBuf> {
    if let Some(app) = std::env::var_os("KARUI_SCREENSHOT_APP") {
        return Some(app.into());
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stage/karui");
    dir.join("package.json").exists().then_some(dir)
}

#[test]
fn first_screen_png() {
    let Some(out) = std::env::var_os("KARUI_SCREENSHOT_DIR").map(PathBuf::from) else {
        println!("SKIPPED: KARUI_SCREENSHOT_DIR is not set");
        return;
    };
    let Some(stage) = stage() else {
        panic!("no stage; run node scripts/stage-hml.mjs");
    };
    let host = Host::start(AppOptions { app_dir: stage, ..Default::default() }).expect("starting the host");
    #[cfg(target_os = "linux")]
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans"));
    #[cfg(windows)]
    let text = gpui_platform::current_platform(false).text_system();
    let renderer = || {
        #[cfg(target_os = "linux")]
        return gpui_platform::current_headless_renderer();
        #[cfg(windows)]
        return Ok(Some(Box::new(gpui_renderer_d3d11::D3D11HeadlessRenderer::new()?) as Box<dyn gpui::PlatformHeadlessRenderer>));
    };
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), renderer);
    cx.update(|app| host.attach(app));

    let core = host.core();
    let start = Instant::now();
    let has_first_screen = || {
        let core = core.borrow();
        (0..8).any(|wc| core.tree(wc).is_some_and(|t| t.count_reachable(Tag::Img) >= 10))
    };
    while !has_first_screen() {
        assert!(start.elapsed() < TIMEOUT, "no first screen within {TIMEOUT:?}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    // A few more turns: the window opens, draws, and the auto-fill grid settles.
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let window = *host.windows().first().expect("a window is open");
    cx.update_window(window, |_, window, app| window.simulate_next_frame(app)).unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, app| window.simulate_next_frame(app)).unwrap();
    cx.run_until_parked();
    let image = cx.capture_screenshot(window).expect("rendering the window");
    std::fs::create_dir_all(&out).unwrap();
    image.save(out.join("karui-grid.png")).unwrap();
    println!("screenshot {}x{}", image.width(), image.height());

    host.request_close();
    let start = Instant::now();
    while host.exited().is_none() && start.elapsed() < Duration::from_secs(20) {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let code = host.finish();
    println!("exit {code}");
}
