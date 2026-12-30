//! The rig the HML scenario binaries share: HML's real main process and renderer on the real
//! `Host`, on GPUI's `HeadlessAppContext` (no window on any desktop), and the queries on its tree.
//!
//! They need the staged HML (`node scripts/stage-hml.mjs`); without it they print `SKIPPED` (and
//! fail under `KARUI_REQUIRE_STAGE=1`). Each scenario runs in a child process of its test binary
//! with its own profile, `XDG_CONFIG_HOME`/`APPDATA`, and an app folder whose `fetch` is answered
//! from fixtures (tests/fixtures/hml-interact), so nothing touches the network or the user's data.
//! At most `KARUI_INTERACT_JOBS` (default 2) children run at once. Screenshots go to
//! `KARUI_INTERACT_DIR` (default target/hml-interact/<scenario>).
// Each binary uses its own part of this.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, HeadlessAppContext, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, PlatformTextSystem as _, Point, ScrollDelta, ScrollEvent, point, px,
};
use karui_electron::WindowOp;
use karui_host::dialog::{FAKE_PICKER_MISUSE, FakePicker};
use karui_host::launch::{AppOptions, Host};
use karui_host::view::WindowView;
use karui_tree::{NodeKind, Tag, Tree};

pub const CHILD_ENV: &str = "KARUI_INTERACT_CHILD";
/// What entry.js prints for each uncaught exception or unhandled rejection in the main process.
pub const MAIN_ERROR: &str = "karui-interact: main-error";
/// What entry.js prints for a request its fixtures don't answer: any such line fails the run.
pub const UNEXPECTED_NETWORK: &str = "karui-interact: unexpected-network";
pub const DATA_ENV: &str = "KARUI_INTERACT_DATA";
pub const CHILD_TIMEOUT: Duration = Duration::from_secs(300);
pub const WAIT: Duration = Duration::from_secs(30);
pub const GAME: &str = "lethal-company";
pub const PROFILE: &str = "default";
pub const MOD: &str = "KaruiTest-TableMod";
pub const PLUGIN: &str = "BepInEx/plugins/KaruiTest-TableMod/TableMod.dll";

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn stage_dir() -> PathBuf {
    repo().join("target/stage/karui")
}

/// The staged KarUI build of HML, or `None` after printing why not.
pub fn stage() -> Option<PathBuf> {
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

pub struct Outcome {
    passed: bool,
    /// The child's `js-errors=N` line: renderer errors and rejected batches (printed even when
    /// the scenario fails).
    js_errors: Option<usize>,
    /// Uncaught exceptions and unhandled rejections in HML's main process (entry.js logs each).
    main_errors: usize,
    output: String,
}

static SLOTS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

pub fn jobs() -> usize {
    std::env::var("KARUI_INTERACT_JOBS").ok().and_then(|j| j.parse().ok()).filter(|&j| j > 0).unwrap_or(2)
}

pub fn run_child(name: &str) -> Outcome {
    let data = std::env::temp_dir().join(format!("karui-interact-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    for dir in ["home", "run"] {
        std::fs::create_dir_all(data.join(dir)).unwrap();
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["scenario_child", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, name)
        .env(DATA_ENV, &data)
        // userData is <appData>/hml on every OS, so HML's single-instance lock is per scenario.
        .env("XDG_CONFIG_HOME", &data)
        .env("APPDATA", &data)
        .env("LOCALAPPDATA", &data)
        // HML looks for Steam (and keeps desktop files) under the home folder: an empty one, so
        // no scenario sees the user's Steam, settings or files.
        .env("HOME", data.join("home"))
        .env("USERPROFILE", data.join("home"))
        .env("XDG_DATA_HOME", data.join("xdg-data"))
        .env("XDG_CACHE_HOME", data.join("xdg-cache"))
        .env("XDG_STATE_HOME", data.join("xdg-state"))
        // Nothing can reach the desktop's displays.
        .env("XDG_RUNTIME_DIR", data.join("run"))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        // HML's Worker is the fixtures' (entry.js answers its default address only).
        .env_remove("HML_SHARE_URL")
        // HML notifies about mod updates: never through the desktop's session bus (Linux).
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/karui-test-bus")
        // Covers are https URLs the host's own image loader would fetch: fail them at once.
        .env(karui_host::images::OFFLINE_ENV, "1")
        // `shell.openExternal`, `openPath` and clicked links are printed, not opened (they are
        // started from Rust, past entry.js's guard).
        .env("KARUI_TEST_NO_OPENERS", "1")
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
    let network: Vec<&String> = lines.iter().filter(|l| l.contains(UNEXPECTED_NETWORK)).collect();
    // A dialog the scenario queued no answer for (or one of the wrong kind).
    let dialogs: Vec<&String> = lines.iter().filter(|l| l.contains(FAKE_PICKER_MISUSE)).collect();
    let passed = status.is_some_and(|s| s.success())
        && lines.iter().any(|l| l == &format!("scenario-passed {name}"))
        && network.is_empty()
        && dialogs.is_empty();
    let mut output = lines.join("\n");
    for line in &network {
        output.push_str(&format!("\nUNEXPECTED NETWORK: {line}"));
    }
    for line in &dialogs {
        output.push_str(&format!("\nUNANSWERED DIALOG: {line}"));
    }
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

/// One test binary's scenarios and their runs: each binary makes one static from its own list.
pub struct Outcomes {
    names: &'static [&'static str],
    runs: HashMap<&'static str, OnceLock<Outcome>>,
}

impl Outcomes {
    pub fn new(names: &'static [&'static str]) -> Outcomes {
        Outcomes { names, runs: names.iter().map(|s| (*s, OnceLock::new())).collect() }
    }

    fn outcome(&self, name: &'static str) -> &Outcome {
        self.runs[name].get_or_init(|| {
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

    /// What the scenario printed, running it first if no test has.
    pub fn output(&self, name: &'static str) -> &str {
        &self.outcome(name).output
    }

    /// The test of scenario `name`: runs it in a child process and fails if it failed.
    pub fn scenario(&self, name: &'static str) {
        if std::env::var_os(CHILD_ENV).is_some() || stage().is_none() {
            return;
        }
        let o = self.outcome(name);
        assert!(o.passed, "scenario {name} failed:\n{}", tail(&o.output, 60));
    }

    /// Every scenario's JS errors, summed: there must be none. That is the renderer's errors and
    /// rejected batches (`HostCore::error_count`) and the main process's uncaught exceptions and
    /// unhandled rejections (logged by entry.js). It shares the scenarios' runs (a scenario
    /// another test already ran is not run again).
    pub fn zero_js_errors(&self) {
        if std::env::var_os(CHILD_ENV).is_some() || stage().is_none() {
            return;
        }
        let mut report = Vec::new();
        for name in self.names {
            let o = self.outcome(name);
            report.push(format!("{name}: renderer {:?}, main {}", o.js_errors, o.main_errors));
        }
        let missing: Vec<_> = self.names.iter().filter(|n| self.outcome(n).js_errors.is_none()).collect();
        assert!(missing.is_empty(), "no error count from {missing:?}:\n{}", report.join("\n"));
        let total: usize = self.names.iter().map(|n| self.outcome(n).js_errors.unwrap() + self.outcome(n).main_errors).sum();
        assert_eq!(total, 0, "JS errors per scenario:\n{}", report.join("\n"));
    }
}

/// The child's side of a scenario: does nothing in a normal test run. In the child it seeds the
/// world (prepare.mjs, then `seed`), starts the app, runs `body` and requires a clean exit.
pub fn child(seed: impl FnOnce(&str, &Path), body: impl FnOnce(&mut Rig, &str)) {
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
    seed(&name, &data);
    let mut rig = Rig::start(&data, &name);
    body(&mut rig, &name);
    // Let anything the last step started settle, so its errors count too.
    rig.settle(500);
    // A clean exit is part of passing: the app quits within the timeout, with code 0.
    let code = rig.finish();
    assert_eq!(code, Some(0), "the app did not quit cleanly after the scenario");
    println!("scenario-passed {name}");
}

pub fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

// --- tree queries ---

pub fn element_of(tree: &Tree, id: u64) -> Option<(&Tag, &karui_tree::Props)> {
    match &tree.node(id)?.kind {
        NodeKind::Element { tag, props } => Some((tag, props)),
        _ => None,
    }
}

/// Every element under the root, depth first, in document order.
pub fn elements(tree: &Tree) -> Vec<u64> {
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
pub fn own_text(tree: &Tree, id: u64) -> String {
    tree.children(id)
        .iter()
        .filter_map(|&c| match &tree.node(c)?.kind {
            NodeKind::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// All the text under an element.
pub fn deep_text(tree: &Tree, id: u64) -> String {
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
pub fn find_text(tree: &Tree, needle: &str) -> Option<u64> {
    elements(tree).into_iter().find(|&id| own_text(tree, id).contains(needle))
}

/// The first element whose own text is exactly `needle` (trimmed).
pub fn find_exact(tree: &Tree, needle: &str) -> Option<u64> {
    elements(tree).into_iter().find(|&id| own_text(tree, id).trim() == needle)
}

pub fn find_where(tree: &Tree, pred: impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
    elements(tree).into_iter().find(|&id| element_of(tree, id).is_some_and(|(t, p)| pred(t, p)))
}

pub fn find_title(tree: &Tree, title: &str) -> Option<u64> {
    find_where(tree, |_, p| p.title.as_deref() == Some(title))
}

pub fn find_placeholder(tree: &Tree, placeholder: &str) -> Option<u64> {
    find_where(tree, |_, p| p.placeholder.as_deref() == Some(placeholder))
}

/// The first element with `data-bench` set to `name`.
pub fn find_bench(tree: &Tree, name: &str) -> Option<u64> {
    find_where(tree, |_, p| p.bench.as_deref() == Some(name))
}

/// The nearest ancestor (or `id` itself) matching `pred`.
pub fn ancestor(tree: &Tree, mut id: u64, pred: impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
    loop {
        if element_of(tree, id).is_some_and(|(t, p)| pred(t, p)) {
            return Some(id);
        }
        id = tree.parent(id)?;
    }
}

/// The first descendant of `id` matching `pred`.
pub fn descendant(tree: &Tree, id: u64, pred: &impl Fn(&Tag, &karui_tree::Props) -> bool) -> Option<u64> {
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
pub fn toggle_near(tree: &Tree, label: &str) -> Option<u64> {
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
pub fn games_count(tree: &Tree) -> Option<usize> {
    elements(tree).into_iter().find_map(|id| {
        let text = deep_text(tree, id);
        let n = text.strip_suffix(" games").or_else(|| text.strip_suffix(" game"))?;
        n.trim().parse().ok()
    })
}

pub fn profile_manifest(data: &Path) -> serde_json::Value {
    let file = data.join("hml/games").join(GAME).join("profiles").join(PROFILE).join("hml-profile.json");
    serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
}

pub fn profile_dir(data: &Path) -> PathBuf {
    data.join("hml/games").join(GAME).join("profiles").join(PROFILE)
}

pub fn mod_enabled(data: &Path, id: &str) -> Option<bool> {
    profile_manifest(data)["mods"].as_array()?.iter().find(|m| m["id"] == id)?["enabled"].as_bool()
}

pub fn rgb(fill: &gpui::Fill) -> Option<gpui::Rgba> {
    let gpui::Fill::Color(background) = fill;
    background.as_solid().map(gpui::Rgba::from)
}

// --- the rig ---

pub struct Rig {
    pub cx: HeadlessAppContext,
    pub host: Option<Host>,
    pub window: AnyWindowHandle,
    pub wc: u32,
    pub data: PathBuf,
    pub out: PathBuf,
    /// The app's file dialogs: never a native one. A scenario queues each answer.
    pub picker: Arc<FakePicker>,
    pub shots: bool,
    /// Real time the dispatcher's clock was last brought up to.
    clock: Instant,
}

/// A headless GPUI that measures text with the system's fonts.
pub fn headless_cx() -> HeadlessAppContext {
    #[cfg(target_os = "linux")]
    let (text, renderer) = (Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Noto Sans")), gpui_platform::current_headless_renderer);
    // No headless renderer here: no screenshots, the rest is the same. `false`: a headless
    // platform's text system is a fake (every character 0.6 em wide). No window is opened.
    #[cfg(not(target_os = "linux"))]
    let (text, renderer) = (gpui_platform::current_platform(false).text_system(), || Ok(None));
    assert!(!text.all_font_names().is_empty(), "the text system has no fonts: layout would not be the app's");
    HeadlessAppContext::with_platform(text, Arc::new(()), renderer)
}

impl Rig {
    pub fn start(data: &Path, name: &str) -> Rig {
        let picker = Arc::new(FakePicker::default());
        let options = AppOptions { app_dir: data.join("app"), dialogs: Some(picker.clone()), ..Default::default() };
        let host = Host::start(options).expect("starting the host");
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
        let mut rig = Rig { cx, host: Some(host), window, wc, data: data.to_owned(), out, picker, shots: cfg!(target_os = "linux"), clock: Instant::now() };
        rig.wait_for("the game grid", |t| games_count(t).is_some());
        rig.settle(500);
        rig
    }

    /// The IPC channels the pages used, first use first.
    pub fn ipc_channels(&self) -> Vec<String> {
        self.host().core().borrow().ipc_channels()
    }

    /// The clipboard's text: the test platform's own, never the desktop's.
    pub fn clipboard_text(&mut self) -> Option<String> {
        self.cx.update(|app| app.read_from_clipboard().and_then(|item| item.text()))
    }

    /// The window operations (window id, operation) the main process asked for.
    pub fn window_ops(&self) -> Vec<(u32, WindowOp)> {
        self.host().window_ops()
    }

    pub fn host(&self) -> &Host {
        self.host.as_ref().unwrap()
    }

    pub fn tree<R>(&self, f: impl FnOnce(&Tree) -> R) -> R {
        let core = self.host().core();
        let core = core.borrow();
        f(core.tree(self.wc).expect("the page's tree"))
    }

    /// Lets the host, the page and the window run for `ms`, drawing as it goes.
    pub fn settle(&mut self, ms: u64) {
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
    pub fn wait_for(&mut self, what: &str, cond: impl Fn(&Tree) -> bool) {
        self.wait_until(what, |rig| rig.tree(&cond));
    }

    pub fn wait_until(&mut self, what: &str, cond: impl Fn(&mut Rig) -> bool) {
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

    pub fn find(&self, what: &str, f: impl FnOnce(&Tree) -> Option<u64>) -> u64 {
        self.tree(f).unwrap_or_else(|| panic!("no {what} on the page"))
    }

    pub fn view<R>(&mut self, f: impl FnOnce(&WindowView, &gpui::Window, &gpui::App) -> R) -> R {
        let window = self.window;
        self.cx
            .update_window(window, |root, window, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view");
                f(view.read(app), window, app)
            })
            .unwrap()
    }

    pub fn take_profiles(&mut self) -> Vec<karui_host::frame_profile::FrameProfile> {
        let window = self.window;
        self.cx
            .update_window(window, |root, _, app| {
                let view = root.downcast::<WindowView>().ok().expect("the window view");
                view.update(app, |v, _| v.take_frame_profiles())
            })
            .unwrap()
    }

    pub fn bounds(&mut self, id: u64) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.view(|v, _, _| v.bounds_of(id))
    }

    pub fn centre(&mut self, id: u64) -> Point<gpui::Pixels> {
        self.bounds(id).unwrap_or_else(|| panic!("node {id} was not laid out")).center()
    }

    pub fn focused(&mut self) -> Option<u64> {
        self.view(|v, window, app| v.focused(window, app))
    }

    pub fn event(&mut self, event: PlatformInput) {
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_event(event, app)).unwrap();
        self.settle(60);
    }

    pub fn move_to(&mut self, at: Point<gpui::Pixels>) {
        self.event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::none() }));
    }

    pub fn press(&mut self, at: Point<gpui::Pixels>, button: MouseButton) {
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

    pub fn click(&mut self, id: u64) {
        let at = self.centre(id);
        self.press(at, MouseButton::Left);
    }

    pub fn keystroke(&mut self, keystroke: Keystroke) {
        // `dispatch_keystroke` is what a platform does for a key: bindings, then the text field.
        let window = self.window;
        self.cx.update_window(window, |_, window, app| window.dispatch_keystroke(keystroke, app)).unwrap();
        self.settle(60);
    }

    pub fn key(&mut self, key: &str) {
        self.keystroke(Keystroke { modifiers: Modifiers::none(), key: key.into(), key_char: None });
    }

    pub fn ctrl(&mut self, key: &str) {
        let modifiers = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
        self.keystroke(Keystroke { modifiers, key: key.into(), key_char: None });
    }

    pub fn key_char(&mut self, c: &str) {
        self.keystroke(Keystroke { modifiers: Modifiers::none(), key: c.into(), key_char: Some(c.into()) });
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            self.keystroke(Keystroke { modifiers: Modifiers::none(), key: s.clone(), key_char: Some(s) });
        }
    }

    pub fn scroll(&mut self, at: Point<gpui::Pixels>, dy: f32) {
        self.event(PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        }));
    }

    /// Wheels the scrolling ancestor of `id` until `id` is fully inside it.
    pub fn scroll_into_view(&mut self, id: u64) {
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

    pub fn shot(&mut self, name: &str) {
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
    pub fn pixel(&mut self, at: Point<gpui::Pixels>) -> Option<[u8; 4]> {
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
    pub fn open_game(&mut self) {
        self.open_game_showing("1 of 1 enabled");
    }

    /// [`Rig::open_game`] for a profile whose mod list counts as `enabled`.
    pub fn open_game_showing(&mut self, enabled: &str) {
        // The card is the cover button above the name.
        let card = self.find("Lethal Company card", |t| {
            let name = find_exact(t, "Lethal Company")?;
            let li = ancestor(t, name, |tag, _| matches!(tag, Tag::Li))?;
            descendant(t, li, &|tag, _| matches!(tag, Tag::Button))
        });
        self.click(card);
        self.wait_for("TableMod in the mod list", |t| find_exact(t, "TableMod").is_some());
        self.wait_for("the enabled count", |t| find_text(t, enabled).is_some());
        self.settle(300);
    }

    /// Closes the window as the close button would and waits (10 s) for the app to quit; the
    /// exit code once it has, `None` if it never did.
    pub fn finish(mut self) -> Option<i32> {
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
