//! Drives HML's real grid screen with simulated input (no real pointer or window: GPUI renders
//! offscreen) and saves screenshots of what it did.
//!
//! `KARUI_INTERACT_DIR=<dir> XDG_CONFIG_HOME=<prepared profile> cargo test --release -p
//! karui-host --test hml_interact -- --nocapture`. Without the variable it prints SKIPPED.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, HeadlessAppContext, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Point,
};
use karui_host::launch::{AppOptions, Host};
use karui_host::view::WindowView;
use karui_tree::{NodeKind, Tag, Tree};

const TIMEOUT: Duration = Duration::from_secs(120);

fn stage() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stage/karui");
    dir.join("package.json").exists().then_some(dir)
}

/// The element holding the first text node that contains `needle`.
fn find_text(tree: &Tree, needle: &str) -> Option<u64> {
    fn walk(tree: &Tree, id: u64, needle: &str) -> Option<u64> {
        for &child in tree.children(id) {
            match &tree.node(child)?.kind {
                NodeKind::Text(text) if text.contains(needle) => return Some(id),
                NodeKind::Element { .. } => {
                    if let Some(found) = walk(tree, child, needle) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        None
    }
    walk(tree, 0, needle).or_else(|| walk(tree, 1, needle))
}

/// The first element with this `title` prop.
fn find_title(tree: &Tree, title: &str) -> Option<u64> {
    fn walk(tree: &Tree, id: u64, title: &str) -> Option<u64> {
        for &child in tree.children(id) {
            if let Some(NodeKind::Element { props, .. }) = tree.node(child).map(|n| &n.kind) {
                if props.title.as_deref() == Some(title) {
                    return Some(child);
                }
                if let Some(found) = walk(tree, child, title) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(tree, 0, title).or_else(|| walk(tree, 1, title))
}

fn first_input(tree: &Tree) -> Option<u64> {
    fn walk(tree: &Tree, id: u64) -> Option<u64> {
        for &child in tree.children(id) {
            if let Some(NodeKind::Element { tag, .. }) = tree.node(child).map(|n| &n.kind) {
                if matches!(tag, Tag::Input) {
                    return Some(child);
                }
                if let Some(found) = walk(tree, child) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(tree, 0).or_else(|| walk(tree, 1))
}

struct Rig {
    cx: HeadlessAppContext,
    host: Host,
    window: AnyWindowHandle,
    out: PathBuf,
}

impl Rig {
    fn wc(&self) -> u32 {
        (0..8).find(|wc| self.host.core().borrow().tree(*wc).is_some_and(|t| t.count_reachable(Tag::Img) > 0)).unwrap_or(0)
    }

    fn with_tree<R>(&self, f: impl FnOnce(&Tree) -> R) -> R {
        let core = self.host.core();
        let core = core.borrow();
        f(core.tree(self.wc()).expect("a page"))
    }

    /// Lets the host, the page and the window run for `ms`, drawing as it goes.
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

    fn centre(&mut self, id: u64) -> Point<gpui::Pixels> {
        let window = self.window;
        self.cx
            .update_window(window, |root, _, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view");
                view.read(app).bounds_of(id).expect("node laid out").center()
            })
            .unwrap()
    }

    fn event(&mut self, event: PlatformInput) {
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_event(event, app)).unwrap();
        self.settle(60);
    }

    fn move_to(&mut self, at: Point<gpui::Pixels>) {
        self.event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::none() }));
    }

    fn press(&mut self, at: Point<gpui::Pixels>, button: MouseButton) {
        self.move_to(at);
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers: Modifiers::none(), click_count: 1 }));
    }

    fn key(&mut self, key: &str, key_char: Option<&str>) {
        // `dispatch_keystroke` is what a platform does for a key: bindings, then the text field.
        let keystroke = Keystroke { modifiers: Modifiers::none(), key: key.into(), key_char: key_char.map(Into::into) };
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_keystroke(keystroke, app)).unwrap();
        self.settle(60);
    }

    fn shot(&mut self, name: &str) {
        self.settle(100);
        let window = self.window;
        let image = self.cx.capture_screenshot(window).expect("rendering the window");
        std::fs::create_dir_all(&self.out).unwrap();
        image.save(self.out.join(format!("{name}.png"))).unwrap();
        println!("shot {name}: {}x{}", image.width(), image.height());
    }
}

#[test]
fn hml_interaction() {
    let Some(out) = std::env::var_os("KARUI_INTERACT_DIR").map(PathBuf::from) else {
        println!("SKIPPED: KARUI_INTERACT_DIR is not set");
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
    let mut rig = Rig { cx, host, window, out };
    rig.settle(1000);
    rig.shot("1-start");

    // Hover a card: its ring shows, and "Set folder…" appears.
    let card = rig.with_tree(|t| find_text(t, "Lethal Company")).expect("a Lethal Company card");
    let at = rig.centre(card);
    rig.move_to(at);
    rig.shot("2-hover-card");

    // Right click: HML's context menu.
    rig.press(at, MouseButton::Right);
    rig.settle(300);
    let menu = rig.with_tree(|t| find_text(t, "Add to favorites").or_else(|| find_text(t, "Remove from favorites")));
    println!("context menu item present: {}", menu.is_some());
    rig.shot("3-context-menu");
    rig.key("escape", None);
    let closed = rig.with_tree(|t| find_text(t, "Add to favorites").or_else(|| find_text(t, "Remove from favorites")).is_none());
    println!("escape closes the menu: {closed}");

    // Type in the search box.
    let before = rig.with_tree(count_line);
    let input = rig.with_tree(first_input).expect("a search input");
    let at = rig.centre(input);
    rig.press(at, MouseButton::Left);
    for c in "lethal".chars() {
        let s = c.to_string();
        rig.key(&s, Some(&s));
    }
    rig.settle(600);
    let after = rig.with_tree(count_line);
    println!("games count before {before:?}, after typing lethal {after:?}");
    rig.shot("4-search-lethal");

    // Window buttons: the test platform's window cannot minimize or zoom (it panics), so only
    // Close is pressed here; minimize and maximize are checked on a real window.
    for title in ["Minimize", "Maximize", "Close"] {
        println!("{title} button present: {}", rig.with_tree(|t| find_title(t, title)).is_some());
    }
    let close = rig.with_tree(|t| find_title(t, "Close")).expect("a close button");
    let at = rig.centre(close);
    rig.press(at, MouseButton::Left);
    let start = Instant::now();
    while rig.host.exited().is_none() && start.elapsed() < Duration::from_secs(20) {
        rig.settle(40);
    }
    println!("quit requested by the close button: {:?}", rig.host.exited());
    let Rig { host, .. } = rig;
    println!("exit {}", host.finish());
}

/// The "N games" line: the element whose own text starts with a number and ends in "games".
fn count_line(tree: &Tree) -> Option<String> {
    fn walk(tree: &Tree, id: u64) -> Option<String> {
        let mut own = String::new();
        for &child in tree.children(id) {
            match &tree.node(child)?.kind {
                NodeKind::Text(t) => own.push_str(t),
                NodeKind::Element { .. } => {
                    if let Some(found) = walk(tree, child) {
                        return Some(found);
                    }
                }
            }
        }
        (own.ends_with("games") && own.chars().next().is_some_and(|c| c.is_ascii_digit())).then_some(own)
    }
    walk(tree, 0).or_else(|| walk(tree, 1))
}
