//! Whole-app interaction scenarios: HML's real main process and renderer on the real `Host`, on
//! GPUI's `HeadlessAppContext` (no window on any desktop), driven with `PlatformInput` and checked
//! on the page's tree, focus, drawn colours and (where a headless renderer exists) screenshots.
//!
//! They need the staged HML (`node scripts/stage-hml.mjs`); without it they print `SKIPPED` (and
//! fail under `KARUI_REQUIRE_STAGE=1`). Each scenario runs in a child process of this test binary
//! with its own profile, `XDG_CONFIG_HOME`/`APPDATA`, and an app folder whose `fetch` is answered
//! from fixtures (tests/fixtures/hml-interact), so nothing touches the network or the user's data.
//! At most `KARUI_INTERACT_JOBS` (default 2) children run at once. Screenshots go to
//! `KARUI_INTERACT_DIR` (default target/hml-interact/<scenario>).

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, ExternalPaths, FileDropEvent, HeadlessAppContext, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point, ScrollDelta,
    ScrollEvent, point, px,
};
use karui_host::images::{KEEP_MARGIN, LAZY_MARGIN};
use karui_host::launch::{AppOptions, Host};
use karui_host::view::WindowView;
use karui_tree::{NodeKind, Tag, Tree};

const SCENARIOS: &[&str] = &[
    "open_settings_modal_and_escape_closes",
    "escape_closes_context_menu_then_dialog",
    "ctrl_f_focuses_game_search_and_filters_grid",
    "toggle_mod_checkbox_round_trips_ipc",
    "open_package_readme_renders_markdown_table",
    "log_viewer_follows_tail_until_scrolled_up",
    "config_editor_ctrl_s_saves",
    "drop_zip_on_mod_list_starts_install",
    "accent_colour_change_restyles_live",
    "title_bar_menus_open_over_the_page",
    "thunderstore_toolbar_fits_one_row",
];

const CHILD_ENV: &str = "KARUI_INTERACT_CHILD";
/// What entry.js prints for each uncaught exception or unhandled rejection in the main process.
const MAIN_ERROR: &str = "karui-interact: main-error";
const DATA_ENV: &str = "KARUI_INTERACT_DATA";
const CHILD_TIMEOUT: Duration = Duration::from_secs(300);
const WAIT: Duration = Duration::from_secs(30);
const GAME: &str = "lethal-company";
const PROFILE: &str = "default";
const MOD: &str = "KaruiTest-TableMod";
const PLUGIN: &str = "BepInEx/plugins/KaruiTest-TableMod/TableMod.dll";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn stage_dir() -> PathBuf {
    repo().join("target/stage/karui")
}

/// The staged KarUI build of HML, or `None` after printing why not.
fn stage() -> Option<PathBuf> {
    let dir = stage_dir();
    if dir.join("package.json").exists() {
        return Some(dir);
    }
    if std::env::var("KARUI_REQUIRE_STAGE").as_deref() == Ok("1") {
        panic!("no stage at {} (KARUI_REQUIRE_STAGE=1)", dir.display());
    }
    println!("SKIPPED: no stage");
    None
}

// ---------------------------------------------------------------------------------------------
// Parent side: one child process per scenario, run once and shared by its test and the error sum.
// ---------------------------------------------------------------------------------------------

struct Outcome {
    passed: bool,
    /// The child's `js-errors=N` line: renderer errors and rejected batches (printed even when
    /// the scenario fails).
    js_errors: Option<usize>,
    /// Uncaught exceptions and unhandled rejections in HML's main process (entry.js logs each).
    main_errors: usize,
    output: String,
}

static OUTCOMES: LazyLock<HashMap<&'static str, OnceLock<Outcome>>> =
    LazyLock::new(|| SCENARIOS.iter().map(|s| (*s, OnceLock::new())).collect());
static SLOTS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

fn jobs() -> usize {
    std::env::var("KARUI_INTERACT_JOBS").ok().and_then(|j| j.parse().ok()).filter(|&j| j > 0).unwrap_or(2)
}

fn outcome(name: &'static str) -> &'static Outcome {
    OUTCOMES[name].get_or_init(|| {
        let (lock, cvar) = &SLOTS;
        let mut running = cvar.wait_while(lock.lock().unwrap(), |n| *n >= jobs()).unwrap();
        *running += 1;
        drop(running);
        let result = run_child(name);
        *lock.lock().unwrap() -= 1;
        cvar.notify_one();
        result
    })
}

fn run_child(name: &str) -> Outcome {
    let data = std::env::temp_dir().join(format!("karui-interact-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["scenario_child", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, name)
        .env(DATA_ENV, &data)
        // userData is <appData>/hml on every OS, so HML's single-instance lock is per scenario.
        .env("XDG_CONFIG_HOME", &data)
        .env("APPDATA", &data)
        .env("LOCALAPPDATA", &data)
        // HML notifies about mod updates: never through the desktop's session bus (Linux).
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/karui-test-bus")
        // Covers are https URLs the host's own image loader would fetch: fail them at once.
        .env(karui_host::images::OFFLINE_ENV, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starting the scenario's child process");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let readers: Vec<_> = [
        Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ]
    .into_iter()
    .map(|pipe| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        })
    })
    .collect();
    drop(tx);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > CHILD_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    for reader in readers {
        let _ = reader.join();
    }
    let lines: Vec<String> = rx.try_iter().collect();
    let js_errors = lines.iter().rev().find_map(|l| l.strip_prefix("js-errors=")?.trim().parse().ok());
    let main_errors = lines.iter().filter(|l| l.contains(MAIN_ERROR)).count();
    let passed = status.is_some_and(|s| s.success()) && lines.iter().any(|l| l == &format!("scenario-passed {name}"));
    let mut output = lines.join("\n");
    if status.is_none() {
        output.push_str(&format!("\n(killed after {CHILD_TIMEOUT:?})"));
    }
    println!("----- {name} ({:.1}s) -----", start.elapsed().as_secs_f32());
    if passed {
        println!("{output}");
    }
    if passed {
        let _ = std::fs::remove_dir_all(&data);
    }
    Outcome { passed, js_errors, main_errors, output }
}

fn scenario(name: &'static str) {
    if std::env::var_os(CHILD_ENV).is_some() || stage().is_none() {
        return;
    }
    let o = outcome(name);
    assert!(o.passed, "scenario {name} failed:\n{}", tail(&o.output, 60));
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[test]
fn open_settings_modal_and_escape_closes() {
    scenario("open_settings_modal_and_escape_closes");
}

#[test]
fn escape_closes_context_menu_then_dialog() {
    scenario("escape_closes_context_menu_then_dialog");
}

#[test]
fn ctrl_f_focuses_game_search_and_filters_grid() {
    scenario("ctrl_f_focuses_game_search_and_filters_grid");
}

#[test]
fn toggle_mod_checkbox_round_trips_ipc() {
    scenario("toggle_mod_checkbox_round_trips_ipc");
}

#[test]
fn open_package_readme_renders_markdown_table() {
    scenario("open_package_readme_renders_markdown_table");
}

#[test]
fn log_viewer_follows_tail_until_scrolled_up() {
    scenario("log_viewer_follows_tail_until_scrolled_up");
}

#[test]
fn config_editor_ctrl_s_saves() {
    scenario("config_editor_ctrl_s_saves");
}

#[test]
fn drop_zip_on_mod_list_starts_install() {
    scenario("drop_zip_on_mod_list_starts_install");
}

#[test]
fn accent_colour_change_restyles_live() {
    scenario("accent_colour_change_restyles_live");
}

#[test]
fn title_bar_menus_open_over_the_page() {
    scenario("title_bar_menus_open_over_the_page");
}

#[test]
fn thunderstore_toolbar_fits_one_row() {
    scenario("thunderstore_toolbar_fits_one_row");
}

/// Every scenario's JS errors, summed: there must be none. That is the renderer's errors and
/// rejected batches (`HostCore::error_count`) and the main process's uncaught exceptions and
/// unhandled rejections (logged by entry.js). It shares the scenarios' runs (a scenario another
/// test already ran is not run again).
#[test]
fn zero_js_errors_across_all_scenarios() {
    if std::env::var_os(CHILD_ENV).is_some() || stage().is_none() {
        return;
    }
    let mut report = Vec::new();
    for name in SCENARIOS {
        let o = outcome(name);
        report.push(format!("{name}: renderer {:?}, main {}", o.js_errors, o.main_errors));
    }
    let missing: Vec<_> = SCENARIOS.iter().filter(|n| outcome(n).js_errors.is_none()).collect();
    assert!(missing.is_empty(), "no error count from {missing:?}:\n{}", report.join("\n"));
    let total: usize = SCENARIOS.iter().map(|n| outcome(n).js_errors.unwrap() + outcome(n).main_errors).sum();
    assert_eq!(total, 0, "JS errors per scenario:\n{}", report.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// Child side.
// ---------------------------------------------------------------------------------------------

/// Runs the scenario named by `KARUI_INTERACT_CHILD`; does nothing in a normal test run.
#[test]
fn scenario_child() {
    let Ok(name) = std::env::var(CHILD_ENV) else { return };
    let data = PathBuf::from(std::env::var_os(DATA_ENV).expect("the scenario's data dir"));
    let stage = stage_dir();
    let status = Command::new("node")
        .arg(repo().join("crates/karui-host/tests/fixtures/hml-interact/prepare.mjs"))
        .arg(&data)
        .arg(&stage)
        .status()
        .expect("running node");
    assert!(status.success(), "prepare.mjs failed");
    let mut rig = Rig::start(&data, &name);
    match name.as_str() {
        "open_settings_modal_and_escape_closes" => open_settings_modal_and_escape_closes_body(&mut rig),
        "escape_closes_context_menu_then_dialog" => escape_closes_context_menu_then_dialog_body(&mut rig),
        "ctrl_f_focuses_game_search_and_filters_grid" => ctrl_f_body(&mut rig),
        "toggle_mod_checkbox_round_trips_ipc" => toggle_body(&mut rig),
        "open_package_readme_renders_markdown_table" => readme_body(&mut rig),
        "log_viewer_follows_tail_until_scrolled_up" => log_body(&mut rig),
        "config_editor_ctrl_s_saves" => config_body(&mut rig),
        "drop_zip_on_mod_list_starts_install" => drop_body(&mut rig),
        "accent_colour_change_restyles_live" => accent_body(&mut rig),
        "title_bar_menus_open_over_the_page" => title_menus_body(&mut rig),
        "thunderstore_toolbar_fits_one_row" => toolbar_body(&mut rig),
        other => panic!("no scenario {other}"),
    }
    // Let anything the last step started settle, so its errors count too.
    rig.settle(500);
    // A clean exit is part of passing: the app quits within the timeout, with code 0.
    let code = rig.finish();
    assert_eq!(code, Some(0), "the app did not quit cleanly after the scenario");
    println!("scenario-passed {name}");
}

// --- tree queries ---

fn element_of(tree: &Tree, id: u64) -> Option<(&Tag, &karui_tree::Props)> {
    match &tree.node(id)?.kind {
        NodeKind::Element { tag, props } => Some((tag, props)),
        _ => None,
    }
}

/// Every element under the root, depth first, in document order.
fn elements(tree: &Tree) -> Vec<u64> {
    let mut out = Vec::new();
    let mut stack: Vec<u64> = vec![1, 0];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if element_of(tree, id).is_some() {
            out.push(id);
            stack.extend(tree.children(id).iter().rev().copied());
        }
    }
    out
}

/// An element's own text (its text children, joined).
fn own_text(tree: &Tree, id: u64) -> String {
    tree.children(id)
        .iter()
        .filter_map(|&c| match &tree.node(c)?.kind {
            NodeKind::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// All the text under an element.
fn deep_text(tree: &Tree, id: u64) -> String {
    let mut out = String::new();
    for &c in tree.children(id) {
        match tree.node(c).map(|n| &n.kind) {
            Some(NodeKind::Text(t)) => out.push_str(t),
            Some(NodeKind::Element { .. }) => out.push_str(&deep_text(tree, c)),
            None => {}
        }
    }
    out
}

/// The first element whose own text contains `needle`.
fn find_text(tree: &Tree, needle: &str) -> Option<u64> {
    elements(tree).into_iter().find(|&id| own_text(tree, id).contains(needle))
}

/// The first element whose own text is exactly `needle` (trimmed).
fn find_exact(tree: &Tree, needle: &str) -> Option<u64> {
    elements(tree).into_iter().find(|&id| own_text(tree, id).trim() == needle)
}

fn find_where(tree: &Tree, pred: impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
    elements(tree).into_iter().find(|&id| element_of(tree, id).is_some_and(|(t, p)| pred(t, p)))
}

fn find_title(tree: &Tree, title: &str) -> Option<u64> {
    find_where(tree, |_, p| p.title.as_deref() == Some(title))
}

fn find_placeholder(tree: &Tree, placeholder: &str) -> Option<u64> {
    find_where(tree, |_, p| p.placeholder.as_deref() == Some(placeholder))
}

/// The nearest ancestor (or `id` itself) matching `pred`.
fn ancestor(tree: &Tree, mut id: u64, pred: impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
    loop {
        if element_of(tree, id).is_some_and(|(t, p)| pred(t, p)) {
            return Some(id);
        }
        id = tree.parent(id)?;
    }
}

/// The first descendant of `id` matching `pred`.
fn descendant(tree: &Tree, id: u64, pred: &impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
    for &c in tree.children(id) {
        if element_of(tree, c).is_some_and(|(t, p)| pred(t, p)) {
            return Some(c);
        }
        if let Some(found) = descendant(tree, c, pred) {
            return Some(found);
        }
    }
    None
}

/// The switch button (HML's `Toggle`) in the row around the text `label`: the nearest ancestor
/// holding a button, then that button.
fn toggle_near(tree: &Tree, label: &str) -> Option<u64> {
    let mut id = find_exact(tree, label)?;
    let is_button = |t: &Tag, _: &karui_tree::Props| matches!(t, Tag::Button);
    loop {
        id = tree.parent(id)?;
        if let Some(button) = descendant(tree, id, &is_button) {
            return Some(button);
        }
    }
}

/// The "N games" line's number.
fn games_count(tree: &Tree) -> Option<usize> {
    elements(tree).into_iter().find_map(|id| {
        let text = deep_text(tree, id);
        let n = text.strip_suffix(" games").or_else(|| text.strip_suffix(" game"))?;
        n.trim().parse().ok()
    })
}

fn profile_manifest(data: &Path) -> serde_json::Value {
    let file = data.join("hml/games").join(GAME).join("profiles").join(PROFILE).join("hml-profile.json");
    serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
}

fn profile_dir(data: &Path) -> PathBuf {
    data.join("hml/games").join(GAME).join("profiles").join(PROFILE)
}

fn mod_enabled(data: &Path, id: &str) -> Option<bool> {
    profile_manifest(data)["mods"].as_array()?.iter().find(|m| m["id"] == id)?["enabled"].as_bool()
}

fn rgb(fill: &gpui::Fill) -> Option<gpui::Rgba> {
    let gpui::Fill::Color(background) = fill;
    background.as_solid().map(gpui::Rgba::from)
}

// --- the rig ---

struct Rig {
    cx: HeadlessAppContext,
    host: Option<Host>,
    window: AnyWindowHandle,
    wc: u32,
    data: PathBuf,
    out: PathBuf,
    shots: bool,
    /// Real time the dispatcher's clock was last brought up to.
    clock: Instant,
}

fn headless_cx() -> HeadlessAppContext {
    #[cfg(target_os = "linux")]
    {
        HeadlessAppContext::with_platform(
            Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans")),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        // No headless renderer here: no screenshots, the rest is the same.
        HeadlessAppContext::with_platform(gpui_platform::current_platform(true).text_system(), Arc::new(()), || Ok(None))
    }
}

impl Rig {
    fn start(data: &Path, name: &str) -> Rig {
        let host = Host::start(AppOptions { app_dir: data.join("app"), ..Default::default() }).expect("starting the host");
        let mut cx = headless_cx();
        cx.update(|app| host.attach(app));
        let start = Instant::now();
        let first = |host: &Host| (0..8).find(|wc| host.core().borrow().tree(*wc).is_some_and(|t| t.count_reachable(Tag::Img) >= 10));
        let wc = loop {
            if let Some(wc) = first(&host) {
                break wc;
            }
            assert!(start.elapsed() < Duration::from_secs(120), "no first screen within 120 s");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        };
        let window = *host.windows().first().expect("a window is open");
        let out = std::env::var_os("KARUI_INTERACT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| repo().join("target/hml-interact"))
            .join(name);
        let _ = std::fs::remove_dir_all(&out);
        let mut rig = Rig { cx, host: Some(host), window, wc, data: data.to_owned(), out, shots: cfg!(target_os = "linux"), clock: Instant::now() };
        rig.wait_for("the game grid", |t| games_count(t).is_some());
        rig.settle(500);
        rig
    }

    fn host(&self) -> &Host {
        self.host.as_ref().unwrap()
    }

    fn tree<R>(&self, f: impl FnOnce(&Tree) -> R) -> R {
        let core = self.host().core();
        let core = core.borrow();
        f(core.tree(self.wc).expect("the page's tree"))
    }

    /// Lets the host, the page and the window run for `ms`, drawing as it goes.
    fn settle(&mut self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            // The test dispatcher's clock (GPUI timers, animation time) only moves when told:
            // keep it with real time, as a real platform's is.
            let now = Instant::now();
            self.cx.advance_clock(now.saturating_duration_since(self.clock));
            self.clock = now;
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

    /// Settles until `cond` holds on the tree, or fails (with a screenshot) after [`WAIT`].
    fn wait_for(&mut self, what: &str, cond: impl Fn(&Tree) -> bool) {
        self.wait_until(what, |rig| rig.tree(&cond));
    }

    fn wait_until(&mut self, what: &str, cond: impl Fn(&mut Rig) -> bool) {
        let start = Instant::now();
        loop {
            if cond(self) {
                println!("ok: {what} ({} ms)", start.elapsed().as_millis());
                return;
            }
            if start.elapsed() > WAIT {
                self.shot("timeout");
                panic!("timed out waiting for {what}");
            }
            self.settle(50);
        }
    }

    fn find(&self, what: &str, f: impl FnOnce(&Tree) -> Option<u64>) -> u64 {
        self.tree(f).unwrap_or_else(|| panic!("no {what} on the page"))
    }

    fn view<R>(&mut self, f: impl FnOnce(&WindowView, &gpui::Window, &gpui::App) -> R) -> R {
        let window = self.window;
        self.cx
            .update_window(window, |root, window, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view");
                f(view.read(app), window, app)
            })
            .unwrap()
    }

    fn take_profiles(&mut self) -> Vec<karui_host::frame_profile::FrameProfile> {
        let window = self.window;
        self.cx
            .update_window(window, |root, _, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view");
                view.update(app, |v, _| v.take_frame_profiles())
            })
            .unwrap()
    }

    fn bounds(&mut self, id: u64) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.view(|v, _, _| v.bounds_of(id))
    }

    fn centre(&mut self, id: u64) -> Point<gpui::Pixels> {
        self.bounds(id).unwrap_or_else(|| panic!("node {id} was not laid out")).center()
    }

    fn focused(&mut self) -> Option<u64> {
        self.view(|v, window, app| v.focused(window, app))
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

    fn click(&mut self, id: u64) {
        let at = self.centre(id);
        self.press(at, MouseButton::Left);
    }

    fn keystroke(&mut self, keystroke: Keystroke) {
        // `dispatch_keystroke` is what a platform does for a key: bindings, then the text field.
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_keystroke(keystroke, app)).unwrap();
        self.settle(60);
    }

    fn key(&mut self, key: &str) {
        self.keystroke(Keystroke { modifiers: Modifiers::none(), key: key.into(), key_char: None });
    }

    fn ctrl(&mut self, key: &str) {
        let modifiers = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
        self.keystroke(Keystroke { modifiers, key: key.into(), key_char: None });
    }

    fn key_char(&mut self, c: &str) {
        self.keystroke(Keystroke { modifiers: Modifiers::none(), key: c.into(), key_char: Some(c.into()) });
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            self.keystroke(Keystroke { modifiers: Modifiers::none(), key: s.clone(), key_char: Some(s) });
        }
    }

    fn scroll(&mut self, at: Point<gpui::Pixels>, dy: f32) {
        self.event(PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        }));
    }

    /// Wheels the scrolling ancestor of `id` until `id` is fully inside it.
    fn scroll_into_view(&mut self, id: u64) {
        let list = self.find("a scrolling ancestor", |t| {
            ancestor(t, id, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("overflow-y-auto")))
        });
        for _ in 0..40 {
            let (Some(b), Some(l)) = (self.bounds(id), self.bounds(list)) else { break };
            if b.top() >= l.top() && b.bottom() <= l.bottom() {
                return;
            }
            let dy = if b.bottom() > l.bottom() { -120.0 } else { 120.0 };
            let at = l.center();
            self.scroll(at, dy);
        }
        panic!("could not scroll node {id} into view");
    }

    fn shot(&mut self, name: &str) {
        if !self.shots {
            return;
        }
        self.settle(100);
        let window = self.window;
        match self.cx.capture_screenshot(window) {
            Ok(image) => {
                std::fs::create_dir_all(&self.out).unwrap();
                let path = self.out.join(format!("{name}.png"));
                image.save(&path).unwrap();
                println!("shot {}", path.display());
            }
            Err(err) => println!("no screenshot ({err:#})"),
        }
    }

    /// The pixel at `at` in a fresh screenshot, when this platform can take one.
    fn pixel(&mut self, at: Point<gpui::Pixels>) -> Option<[u8; 4]> {
        if !self.shots {
            return None;
        }
        self.settle(100);
        let window = self.window;
        let image = self.cx.capture_screenshot(window).ok()?;
        let scale = image.width() as f32 / self.view(|_, w, _| f32::from(w.viewport_size().width));
        Some(image.get_pixel((f32::from(at.x) * scale) as u32, (f32::from(at.y) * scale) as u32).0)
    }

    /// Opens the Lethal Company card from the grid and waits for its mod list.
    fn open_game(&mut self) {
        // The card is the cover button above the name.
        let card = self.find("Lethal Company card", |t| {
            let name = find_exact(t, "Lethal Company")?;
            let li = ancestor(t, name, |tag, _| matches!(tag, Tag::Li))?;
            descendant(t, li, &|tag, _| matches!(tag, Tag::Button))
        });
        self.click(card);
        self.wait_for("TableMod in the mod list", |t| find_exact(t, "TableMod").is_some());
        self.wait_for("the enabled count", |t| find_text(t, "1 of 1 enabled").is_some());
        self.settle(300);
    }

    /// Closes the window as the close button would and waits (10 s) for the app to quit; the
    /// exit code once it has, `None` if it never did.
    fn finish(mut self) -> Option<i32> {
        let host = self.host.take().unwrap();
        host.request_close();
        let start = Instant::now();
        while host.exited().is_none() && start.elapsed() < Duration::from_secs(10) {
            self.settle(40);
        }
        let errors = host.core().borrow().error_count();
        println!("js-errors={errors}");
        host.exited()?;
        let code = host.finish();
        println!("exit {code}");
        Some(code)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // A failed scenario still reports its errors.
        if let Some(host) = &self.host {
            println!("js-errors={}", host.core().borrow().error_count());
        }
    }
}

// --- scenarios ---

fn open_settings_modal_and_escape_closes_body(rig: &mut Rig) {
    rig.shot("1-grid");
    let gear = rig.find("Settings button", |t| find_title(t, "Settings"));
    rig.click(gear);
    rig.wait_for("the Settings dialog", |t| find_exact(t, "Settings").is_some() && find_exact(t, "Game colors").is_some());
    rig.settle(600);
    // Drawn, not just in the tree: the dialog's entry animation has finished at full opacity.
    let dialog = rig.find("the dialog element", |t| {
        let h2 = find_exact(t, "Settings")?;
        ancestor(t, h2, |tag, _| matches!(tag, Tag::Dialog))
    });
    rig.wait_until("the dialog drawn opaque", |rig| rig.view(|v, _, _| v.opacity_of(dialog)).is_none_or(|o| o > 0.99));
    rig.shot("2-settings");
    rig.key("escape");
    rig.wait_for("the Settings dialog to close", |t| find_exact(t, "Game colors").is_none() && find_exact(t, "Settings").is_none());
    rig.shot("3-closed");
}

fn escape_closes_context_menu_then_dialog_body(rig: &mut Rig) {
    let gear = rig.find("Settings button", |t| find_title(t, "Settings"));
    rig.click(gear);
    rig.wait_for("the Settings dialog", |t| find_exact(t, "Game colors").is_some());
    let field = rig.find("Steam folder field", |t| find_placeholder(t, "Detected automatically"));
    let at = rig.centre(field);
    rig.press(at, MouseButton::Right);
    rig.wait_for("the edit menu", |t| find_exact(t, "Paste").is_some() && find_exact(t, "Select all").is_some());
    rig.shot("1-menu-over-dialog");
    rig.key("escape");
    rig.wait_for("the menu to close", |t| find_exact(t, "Paste").is_none());
    rig.settle(300);
    assert!(rig.tree(|t| find_exact(t, "Game colors").is_some()), "the first Escape closed the dialog too");
    rig.shot("2-dialog-still-open");
    rig.key("escape");
    rig.wait_for("the dialog to close", |t| find_exact(t, "Game colors").is_none());
}

fn ctrl_f_body(rig: &mut Rig) {
    let search = rig.find("game search", |t| find_placeholder(t, "Search games"));
    // Focus somewhere else first, so Ctrl+F has to move it.
    let heading = rig.find("Favorites heading", |t| find_exact(t, "Favorites"));
    rig.click(heading);
    assert_ne!(rig.focused(), Some(search), "the search box already had focus");
    let before = rig.tree(games_count).unwrap();
    // The grid's cards are cached pieces: the default policy makes each item of a list of 24 or
    // more elements one (Task 11).
    let cards: Vec<u64> = rig.tree(|t| {
        elements(t)
            .into_iter()
            .filter(|&id| matches!(element_of(t, id), Some((Tag::Li, _))) && t.parent(id).is_some_and(|p| t.children(p).len() >= 24))
            .collect()
    });
    let pieces = rig.view(|v, _, _| v.piece_roots());
    assert!(cards.len() >= 24, "a grid of at least 24 cards: {}", cards.len());
    let missing: Vec<&u64> = cards.iter().filter(|c| pieces.binary_search(c).is_err()).collect();
    assert!(missing.is_empty(), "cards that are not pieces: {missing:?}");
    rig.ctrl("f");
    rig.wait_until("Ctrl+F to focus the game search", |rig| rig.focused() == Some(search));
    // The first key hides Favorites and Your games, which moves the grid up by a fraction of a
    // pixel (their cards' heights are fractional). Each card that is fully in the scroller's view
    // on both frames, or out of it on both, and not under the pointer, is replayed at its new
    // place, not rendered (Task 12b); before, the move changed most cards' snapped heights and
    // over 200 rendered. The cards that come into view or leave it render, and so do those the
    // host draws again for their covers.
    rig.settle(300);
    let scroller = rig.find("the grid's scroller", |t| ancestor(t, cards[0], |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("overflow-y-auto"))));
    let state = |rig: &mut Rig| -> Vec<(gpui::Bounds<gpui::Pixels>, u64)> {
        let at = cards.clone();
        rig.view(|v, _, _| at.iter().map(|c| (v.bounds_of(*c).expect("the card is laid out"), v.piece_renders(*c))).collect())
    };
    let view_before = rig.bounds(scroller).expect("the scroller is drawn");
    let before_cards = state(rig);
    let mouse = rig.view(|_, w, _| w.mouse_position());
    rig.take_profiles();
    rig.key_char("l");
    rig.wait_for("the first key to hide Favorites", |t| find_exact(t, "Favorites").is_none());
    let profiles = rig.take_profiles();
    assert_eq!(rig.tree(games_count), Some(before), "the grid is not filtered yet");
    let view_after = rig.bounds(scroller).expect("the scroller is drawn");
    let after_cards = state(rig);
    let shows = |view: gpui::Bounds<gpui::Pixels>, b: gpui::Bounds<gpui::Pixels>| {
        let fully_in = b.top() >= view.top() && b.bottom() <= view.bottom() && b.left() >= view.left() && b.right() <= view.right();
        let out = b.bottom() <= view.top() || b.top() >= view.bottom();
        if fully_in { Some(true) } else if out { Some(false) } else { None }
    };
    let (mut kept, mut rendered, mut changed) = (0, Vec::new(), 0);
    for (i, ((b0, r0), (b1, r1))) in before_cards.iter().zip(&after_cards).enumerate() {
        // The host draws a card again when it comes into the lazy-image range or leaves the keep
        // range (its cover is requested or released), not for the move.
        let zones = |view: gpui::Bounds<gpui::Pixels>, b: gpui::Bounds<gpui::Pixels>| {
            [LAZY_MARGIN, KEEP_MARGIN].map(|m| view.dilate(gpui::px(m)).intersects(&b))
        };
        let same = shows(view_before, *b0).is_some()
            && shows(view_before, *b0) == shows(view_after, *b1)
            && zones(view_before, *b0) == zones(view_after, *b1);
        if !same || b0.contains(&mouse) || b1.contains(&mouse) {
            changed += 1;
            continue;
        }
        kept += 1;
        if r1 != r0 {
            rendered.push((cards[i], *b0, *b1));
        }
    }
    let pieces: Vec<u32> = profiles.iter().map(|p| p.pieces_rendered).collect();
    println!("first key: {kept} cards kept their visible part and image range, {changed} did not or are under the pointer; pieces rendered per frame {pieces:?}");
    assert!(kept > cards.len() / 2, "most cards kept what of them shows: {kept} of {}", cards.len());
    assert!(rendered.is_empty(), "{} cards whose visible part did not change rendered on the first key: {:?}", rendered.len(), &rendered[..rendered.len().min(5)]);
    rig.type_text("ethal");
    rig.wait_for("the grid to filter", |t| games_count(t).is_some_and(|n| n < before) && find_exact(t, "R.E.P.O.").is_none());
    let after = rig.tree(games_count).unwrap();
    assert!(rig.tree(|t| find_exact(t, "Lethal Company").is_some()), "Lethal Company was filtered out");
    // The card left in the filtered grid (no longer a piece: its list is short now) is drawn in
    // the grid's first cell, not where it was cached.
    let (card, grid, first) = rig.tree(|t| {
        let name = find_exact(t, "Lethal Company").unwrap();
        let card = ancestor(t, name, |tag, _| *tag == Tag::Li).expect("its card");
        let grid = t.parent(card).unwrap();
        (card, grid, t.children(grid).first() == Some(&card))
    });
    if first {
        let (card_at, grid_at) = (rig.bounds(card).expect("the card is drawn"), rig.bounds(grid).expect("the grid is drawn"));
        assert_eq!(card_at.origin, grid_at.origin, "the card sits in the grid's first cell");
        assert!(f32::from(card_at.size.height) > 0.0, "and has its height: {card_at:?}");
    }
    println!("games before {before}, after typing lethal {after}");
    rig.shot("1-filtered");
}

fn mod_toggle(rig: &Rig) -> u64 {
    rig.find("TableMod's switch", |t| toggle_near(t, "TableMod"))
}

fn toggle_body(rig: &mut Rig) {
    rig.open_game();
    rig.shot("1-enabled");
    let data = rig.data.clone();
    let plugin = profile_dir(&data).join(PLUGIN);
    let toggle = mod_toggle(rig);
    rig.click(toggle);
    rig.wait_for("0 of 1 enabled", |t| find_text(t, "0 of 1 enabled").is_some());
    rig.wait_until("main to save the mod disabled", |_| mod_enabled(&data, MOD) == Some(false));
    assert!(!plugin.exists() && plugin.with_extension("dll.old").exists(), "the plugin was not switched off on disk");
    rig.shot("2-disabled");
    let toggle = mod_toggle(rig);
    rig.click(toggle);
    rig.wait_for("1 of 1 enabled again", |t| find_text(t, "1 of 1 enabled").is_some());
    rig.wait_until("main to save the mod enabled", |_| mod_enabled(&data, MOD) == Some(true));
    assert!(plugin.exists(), "the plugin was not switched back on on disk");
}

fn readme_body(rig: &mut Rig) {
    rig.open_game();
    let details = rig.find("TableMod's details button", |t| find_title(t, "Details for TableMod"));
    rig.click(details);
    let md_of = |t: &Tree| find_where(t, |tag, p| matches!(tag, Tag::Markdown) && p.source.as_deref().is_some_and(|s| s.contains("| Setting")));
    rig.wait_for("the README", |t| md_of(t).is_some());
    let md = rig.find("README markdown", md_of);
    let cell = |rig: &mut Rig, text: &str| -> Option<gpui::Bounds<gpui::Pixels>> {
        rig.view(|v, _, _| v.markdown_texts(md)).into_iter().find(|(t, _)| t == text).and_then(|(_, b)| b)
    };
    rig.wait_until("the README's table cells drawn", |rig| ["Setting", "Default", "Glow", "Speed", "1.5"].iter().all(|c| cell(rig, c).is_some()));
    let [setting, default, glow, speed, one] = ["Setting", "Default", "Glow", "Speed", "1.5"].map(|c| cell(rig, c).unwrap());
    // Header cells side by side, rows stacked below it, the first column lined up.
    assert_eq!(setting.top(), default.top(), "header cells not on one row");
    assert!(default.left() > setting.right(), "header cells overlap");
    assert!(glow.top() > setting.top() && speed.top() > glow.top(), "rows not stacked");
    assert_eq!(glow.left(), setting.left(), "first column not lined up");
    assert_eq!(speed.top(), one.top(), "a body row's cells not on one row");
    let frame = rig.bounds(md).expect("the README laid out");
    assert!(one.right() <= frame.right() + px(0.5), "the table overflows the README");
    rig.shot("1-readme");
}

/// The scrolling list around a log line, and whether the line is inside it.
fn log_line_visible(rig: &mut Rig, n: usize) -> Option<bool> {
    let (line, list) = rig.tree(|t| {
        let line = find_exact(t, &format!("log line {n}"))?;
        let list = ancestor(t, line, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("overflow-y-auto")))?;
        Some((line, list))
    })?;
    let (Some(line), Some(list)) = (rig.bounds(line), rig.bounds(list)) else { return Some(false) };
    Some(line.top() >= list.top() - px(1.) && line.bottom() <= list.bottom() + px(1.))
}

fn follow_checked(t: &Tree) -> Option<bool> {
    let label = find_exact(t, "Follow")?;
    let input = descendant(t, label, &|tag, p| matches!(tag, Tag::Input) && p.input_type.as_deref() == Some("checkbox"))?;
    element_of(t, input).map(|(_, p)| p.checked)
}

fn append_log(data: &Path, from: usize, to: usize) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().append(true).open(profile_dir(data).join("BepInEx/LogOutput.log")).unwrap();
    for i in from..=to {
        writeln!(file, "[Info   :TableMod] log line {i}").unwrap();
    }
}

fn log_body(rig: &mut Rig) {
    rig.open_game();
    let tab = rig.find("Log tab", |t| find_exact(t, "Log"));
    rig.click(tab);
    rig.wait_until("the log's last line in view", |rig| log_line_visible(rig, 150) == Some(true));
    assert_eq!(rig.tree(follow_checked), Some(true), "Follow is off at first");
    rig.shot("1-log-tail");
    let data = rig.data.clone();
    append_log(&data, 151, 160);
    rig.wait_until("the appended line followed into view", |rig| log_line_visible(rig, 160) == Some(true));

    // Scrolling up stops following.
    let list = rig.find("log list", |t| {
        let line = find_exact(t, "log line 150")?;
        ancestor(t, line, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("overflow-y-auto")))
    });
    let at = rig.centre(list);
    for _ in 0..5 {
        rig.scroll(at, 400.0);
    }
    rig.wait_for("Follow to switch off", |t| follow_checked(t) == Some(false));
    assert_eq!(log_line_visible(rig, 160), Some(false), "still at the end after scrolling up");
    append_log(&data, 161, 170);
    rig.wait_for("the next lines to arrive", |t| find_exact(t, "log line 170").is_some());
    rig.settle(1500);
    assert_eq!(log_line_visible(rig, 170), Some(false), "the view jumped to the new line after scrolling up");
    assert_eq!(rig.tree(follow_checked), Some(false));
    rig.shot("2-scrolled-up");
}

fn config_body(rig: &mut Rig) {
    rig.open_game();
    let tab = rig.find("Config tab", |t| find_exact(t, "Config"));
    rig.click(tab);
    rig.wait_for("the config file list", |t| find_text(t, "KaruiTest.TableMod").is_some());
    let file = rig.find("the config file", |t| find_text(t, "KaruiTest.TableMod"));
    rig.click(file);
    rig.wait_for("the config form", |t| find_exact(t, "Glow").is_some());
    let toggle = rig.find("Glow's switch", |t| toggle_near(t, "Glow"));
    rig.click(toggle);
    rig.wait_for("the edit (a Reset link)", |t| find_exact(t, "Reset").is_some());
    let cfg = profile_dir(&rig.data).join("BepInEx/config/KaruiTest.TableMod.cfg");
    assert!(std::fs::read_to_string(&cfg).unwrap().contains("Glow = true"), "saved before Ctrl+S");
    rig.ctrl("s");
    rig.wait_until("Ctrl+S to save the file", |_| std::fs::read_to_string(&cfg).unwrap().contains("Glow = false"));
    rig.wait_for("the saved toast", |t| find_text(t, "Saved KaruiTest.TableMod.cfg").is_some());
    rig.shot("1-saved");
}

fn drop_body(rig: &mut Rig) {
    rig.open_game();
    let zip = rig.data.join("drop").join("DropMod.zip");
    let row = rig.find("TableMod row", |t| find_exact(t, "TableMod"));
    let at = rig.centre(row);
    let step = |dy: f32| point(at.x, at.y + px(dy));
    rig.event(PlatformInput::FileDrop(FileDropEvent::Entered { position: at, paths: ExternalPaths([zip].into_iter().collect()) }));
    rig.event(PlatformInput::FileDrop(FileDropEvent::Pending { position: step(4.) }));
    rig.event(PlatformInput::FileDrop(FileDropEvent::Pending { position: step(8.) }));
    rig.event(PlatformInput::FileDrop(FileDropEvent::Submit { position: step(8.) }));
    rig.wait_for("DropMod in the list", |t| find_exact(t, "DropMod").is_some() && find_text(t, "2 of 2 enabled").is_some());
    let data = rig.data.clone();
    rig.wait_until("main to record DropMod", |_| profile_manifest(&data)["mods"].as_array().is_some_and(|m| m.len() == 2));
    assert!(rig.tree(|t| find_exact(t, "Local file").is_some()), "no Local file badge");
    rig.shot("1-dropped");
}

fn accent_body(rig: &mut Rig) {
    rig.open_game();
    let stock = gpui::rgb(0xff9a3c);
    let near = |a: gpui::Rgba, b: gpui::Rgba| (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02;
    let track = |rig: &mut Rig| {
        let id = mod_toggle(rig);
        rig.view(|v, _, _| v.background_of(id)).as_ref().and_then(rgb)
    };
    rig.wait_for("the game's accent applied", |t| t.root_attrs().contains_key("data-game-colors"));
    // The cover fixture is blue: the accent is a blue, far from the stock orange.
    rig.wait_until("the switch drawn in the game's accent", |rig| track(rig).is_some_and(|c| c.b > c.r + 0.2));
    let accent = track(rig).unwrap();
    // A point on the switch's track (left of its knob), from where it is laid out now.
    let sample = |rig: &mut Rig| {
        let b = rig.bounds(mod_toggle(rig)).unwrap();
        point(b.left() + px(4.), b.center().y)
    };
    let at = sample(rig);
    if let Some(p) = rig.pixel(at) {
        assert!(p[2] > p[0] + 60, "the switch isn't drawn blue: {p:?}");
    }
    rig.shot("1-game-accent");

    let settings = rig.find("Settings button", |t| find_exact(t, "Settings"));
    rig.click(settings);
    rig.wait_for("the Settings dialog", |t| find_exact(t, "Game colors").is_some());
    let colours = rig.find("Game colors switch", |t| toggle_near(t, "Game colors"));
    // It is below the fold of the dialog's body: wheel down to it, as a user would.
    rig.scroll_into_view(colours);
    rig.click(colours);
    rig.wait_for("game colours off", |t| !t.root_attrs().contains_key("data-game-colors"));
    rig.key("escape");
    rig.wait_for("the Settings dialog to close", |t| find_exact(t, "Game colors").is_none());
    rig.wait_until("the switch restyled to the stock accent", |rig| track(rig).is_some_and(|c| near(c, stock)));
    assert!(!near(accent, stock));
    rig.shot("2-stock-accent");
    // Without game colours the banner goes too, so the switch has moved up.
    let at = sample(rig);
    if let Some(p) = rig.pixel(at) {
        assert!(p[0] > p[2] + 60, "the switch isn't drawn orange after the change: {p:?}");
    }
}

/// Opens title bar menu `trigger` (a `<details>` summary, by title) and waits for its row
/// `row_text` to be drawn. Returns the row and the menu panel. The panel (`absolute z-20` in the
/// `relative z-[60]` title bar) hangs over the sidebar and page below the bar, which come later
/// in the tree: it must be drawn over them, opaque, with the page not showing through.
fn open_title_menu(rig: &mut Rig, trigger: &str, row_text: &str) -> (u64, u64) {
    let summary = rig.find(trigger, |t| find_title(t, trigger));
    rig.click(summary);
    let row = rig.find(row_text, |t| find_exact(t, row_text));
    rig.wait_until(&format!("the {row_text} row drawn"), |rig| rig.bounds(row).is_some_and(|b| b.size.height > px(0.)));
    rig.settle(300);
    let panel = rig.find("the menu panel", |t| ancestor(t, row, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("z-20"))));
    let header = rig.find("the title bar", |t| ancestor(t, summary, |tag, _| matches!(tag, Tag::Header)));
    let (panel_b, header_b) = (rig.bounds(panel).unwrap(), rig.bounds(header).unwrap());
    assert!(panel_b.bottom() > header_b.bottom() + px(20.), "the menu does not hang below the bar: {panel_b:?} {header_b:?}");
    let want = rig.view(|v, _, _| v.background_of(panel)).as_ref().and_then(rgb).expect("the panel's background");
    // A point in the panel's bottom padding, below the bar: the panel's colour, not the page's.
    let at = point(panel_b.center().x, panel_b.bottom() - px(2.5));
    if let Some(p) = rig.pixel(at) {
        let got = [want.r, want.g, want.b].map(|c| (c * 255.0).round() as i32);
        let close = got.iter().zip(&p[..3]).all(|(w, g)| (w - i32::from(*g)).abs() <= 6);
        assert!(close, "the page shows through the {trigger} menu at {at:?}: drawn {p:?}, panel is {got:?}");
    }
    (row, panel)
}

fn title_menus_body(rig: &mut Rig) {
    rig.open_game();
    open_title_menu(rig, "Switch game (Lethal Company)", "All games…");
    rig.shot("1-game-menu");
    // Close it again from its trigger.
    let summary = rig.find("the game switcher", |t| find_title(t, "Switch game (Lethal Company)"));
    rig.click(summary);
    rig.settle(300);
    let (row, _) = open_title_menu(rig, "Switch profile", "New profile…");
    rig.shot("2-profile-menu");
    // The row is over the page: the click must reach the row, not what is under it.
    rig.click(row);
    rig.wait_for("the new profile field", |t| find_placeholder(t, "Profile name").is_some());
    rig.shot("3-new-profile");
}

/// The Thunderstore browser's toolbar (`flex flex-wrap items-center gap-2`): with two source
/// tabs, the tabs, search (`min-w-44 flex-1`), sort, two checks and the refresh button fit on one
/// row in HML's 1200 px window, as in Chromium (Electron 44 on this fixture: 182.8, 176 min, 150,
/// 147.8, 117.5 and 40 px wide). With three tabs (a game with Nexus Mods) the row is 954 px
/// against 912 px of room, and both Chromium and KarUI put the refresh button on a second row.
fn toolbar_body(rig: &mut Rig) {
    rig.open_game();
    let online = rig.find("the Online tab", |t| find_exact(t, "Online"));
    rig.click(online);
    let search = rig.find("the mod search", |t| find_placeholder(t, "Search mods"));
    rig.wait_until("the mod search drawn", |rig| rig.bounds(search).is_some());
    rig.settle(500);
    let bar = rig.find("the toolbar", |t| ancestor(t, search, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("flex-wrap items-center gap-2"))));
    let items: Vec<u64> = rig.tree(|t| t.children(bar).iter().copied().filter(|&c| element_of(t, c).is_some_and(|(_, p)| !p.class_name.as_deref().unwrap_or("").contains("sr-only"))).collect());
    let mut rows = Vec::new();
    for &id in &items {
        let b = rig.bounds(id).unwrap_or_else(|| panic!("toolbar item {id} not laid out"));
        let class = rig.tree(|t| element_of(t, id).and_then(|(_, p)| p.class_name.clone()).unwrap_or_default());
        println!("toolbar item {id} x={} y={} w={} h={} class={class}", f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
        rows.push(b.top());
    }
    rig.shot("1-toolbar");
    let first = rows[0];
    assert!(rows.iter().all(|y| (*y - first).abs() < px(8.)), "the toolbar wrapped: rows at {rows:?}");
}
