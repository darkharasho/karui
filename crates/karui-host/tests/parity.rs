//! Layout parity with Chromium: HML's key elements on six screens, laid out by KarUI (the real
//! main process and renderer on `hml_rig`'s headless host) and by Electron (the same commit's
//! Electron build, in a headless cage with its own D-Bus), must agree edge by edge within 4 px
//! (R10), and so must each one's computed font size and line height (which its box alone does not
//! show). `tests/fixtures/parity/screens.json` says what each screen does and measures, and
//! `scripts/parity/electron-bounds.mjs` is Electron's side. It also checks the karui branch's HML
//! changes in that Electron session.
//!
//! Wider tolerances in screens.json (R10: up to 8 px for an edge that depends on text shaping):
//! `heading`, `search` (library) and `game_name` (game_mods) are 7 px, because GPUI has no letter
//! spacing, so HML's `tracking-tight` headings are about 6 px wider in KarUI than in Chromium, and
//! the search box starts after the library's heading. The edges that differ by more than R10
//! allows are asserted by their own `#[ignore]`d tests ([`SCROLLBAR_GUTTER`], see
//! docs/notes/known-gaps.md).
//!
//! Needs both stages (`node scripts/stage-hml.mjs`); without them it prints `SKIPPED` (and fails
//! under `KARUI_REQUIRE_STAGE=1`). `KARUI_ELECTRON` overrides the Electron binary, which is
//! otherwise the one in the stage's `node_modules`. Screenshots of both engines go to
//! target/hml-interact/parity_<screen> and target/parity-electron.
#![cfg(target_os = "linux")]

mod hml_rig;

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, Instant};

use karui_bench::headless::Headless;
use karui_tree::{Tag, Tree, decode_batch};
use serde::{Deserialize, Serialize};

use hml_rig::*;

/// R10: how far an edge may differ.
const TOLERANCE: f32 = 4.0;
/// R10: the widest `tol` an element may set.
const MAX_TOLERANCE: f32 = 8.0;
/// The width of HML's scrollbar (`::-webkit-scrollbar`), which Chromium takes out of a scrolling
/// box that overflows. KarUI reserves no gutter, so what fills such a box is this much wider, and
/// what sits at its right edge this much further right.
const GUTTER: f32 = 10.0;
/// The elements that gap moves, and whether each sits at the right edge (its left edge moves too)
/// or fills the box (only its right edge moves). Their other edges are asserted as usual; an
/// element at the right edge has its left edge asserted at [`GUTTER`] from Chromium's.
const SCROLLBAR_GUTTER: &[(&str, &[(&str, bool)])] = &[
    ("settings_modal", &[("game_colors", false), ("game_colors_switch", true), ("update_notifications", false)]),
    ("log_viewer", &[("last_line", false)]),
];
/// What a scenario child prints before its screen's bounds.
const BOUNDS: &str = "parity-bounds ";
/// And before its elements' text metrics.
const TEXT: &str = "parity-text ";
/// How far a computed font size or line height may differ, in px. These are CSS values, not
/// shaped text, so they should agree.
const TEXT_TOLERANCE: f32 = 0.5;

#[derive(Debug, Clone, Deserialize)]
struct Screen {
    name: String,
    steps: Vec<Step>,
    elements: Vec<Element>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Click(Find),
    Key(String),
    Type(String),
    Wait(Find),
}

#[derive(Debug, Clone, Deserialize)]
struct Element {
    name: String,
    find: Find,
    tol: Option<f32>,
}

/// The finders of screens.json, meaning what `hml_rig`'s do.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum Find {
    Text { text: String },
    Exact { exact: String },
    Placeholder { placeholder: String },
    Title { title: String },
    Bench { bench: String },
    Class {
        tag: String,
        #[serde(rename = "classHas")]
        class_has: String,
    },
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn edges(&self) -> [f32; 4] {
        [self.x, self.y, self.x + self.w, self.y + self.h]
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TextMetrics {
    font_size: f32,
    /// `None` when Chromium computes `normal`.
    line_height: Option<f32>,
}

impl std::fmt::Display for TextMetrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line_height {
            Some(line) => write!(f, "{:.1}/{line:.1}", self.font_size),
            None => write!(f, "{:.1}/normal", self.font_size),
        }
    }
}

type Texts = BTreeMap<String, Option<TextMetrics>>;

/// An element's name and where it is, `None` when it isn't on the page or has no box.
type Bounds = BTreeMap<String, Option<Rect>>;

fn tag_name(tag: &Tag) -> String {
    match tag {
        Tag::Unknown(name) => name.clone(),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn find(tree: &Tree, what: &Find) -> Option<u64> {
    match what {
        Find::Text { text } => find_text(tree, text),
        Find::Exact { exact } => find_exact(tree, exact),
        Find::Placeholder { placeholder } => find_placeholder(tree, placeholder),
        Find::Title { title } => find_title(tree, title),
        Find::Bench { bench } => find_bench(tree, bench),
        Find::Class { tag, class_has } => find_where(tree, |t, p| {
            tag_name(t) == *tag && p.class_name.as_deref().unwrap_or("").contains(class_has.as_str())
        }),
    }
}

fn screens_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parity/screens.json")
}

fn screens() -> Vec<Screen> {
    let screens: Vec<Screen> = serde_json::from_str(&std::fs::read_to_string(screens_file()).unwrap()).expect("screens.json");
    for element in screens.iter().flat_map(|s| &s.elements) {
        assert!(element.tol.is_none_or(|t| t <= MAX_TOLERANCE), "{}: R10 allows no more than {MAX_TOLERANCE} px", element.name);
    }
    screens
}

// --- KarUI ---

const SCENARIOS: &[&str] = &[
    "parity_library",
    "parity_game_mods",
    "parity_browse_thunderstore",
    "parity_settings_modal",
    "parity_config_editor",
    "parity_log_viewer",
];

static KARUI: LazyLock<Outcomes> = LazyLock::new(|| Outcomes::new(SCENARIOS));

fn rect_of(rig: &mut Rig, what: &Find) -> Option<Rect> {
    let id = rig.tree(|t| find(t, what))?;
    let b = rig.bounds(id)?;
    let rect = Rect { x: b.origin.x.into(), y: b.origin.y.into(), w: b.size.width.into(), h: b.size.height.into() };
    (rect.w > 0.0 && rect.h > 0.0).then_some(rect)
}

fn text_of(rig: &mut Rig, what: &Find) -> Option<TextMetrics> {
    let id = rig.tree(|t| find(t, what))?;
    let (font_size, line_height) = rig.view(|v, window, _| v.text_metrics_of(id, window))?;
    Some(TextMetrics { font_size, line_height: Some(line_height) })
}

fn wait_shown(rig: &mut Rig, what: &Find) {
    rig.wait_until(&format!("{what:?}"), |rig| rect_of(rig, what).is_some());
}

/// The screen's steps on the rig, then where each of its elements is.
fn measure(rig: &mut Rig, name: &str) {
    let screen = screens().into_iter().find(|s| format!("parity_{}", s.name) == name).expect("the screen");
    for step in &screen.steps {
        match step {
            Step::Click(what) => {
                wait_shown(rig, what);
                // Past any entry animation and late reflow, as on the other side.
                rig.settle(600);
                let id = rig.find(&format!("{what:?}"), |t| find(t, what));
                rig.click(id);
            }
            Step::Key(key) => match key.strip_prefix("ctrl+") {
                Some(key) => rig.ctrl(key),
                None => rig.key(key),
            },
            Step::Type(text) => rig.type_text(text),
            Step::Wait(what) => wait_shown(rig, what),
        }
    }
    rig.settle(1500);
    let viewport = rig.view(|_, window, _| window.viewport_size());
    assert_eq!((f32::from(viewport.width), f32::from(viewport.height)), (1200.0, 780.0), "the window's size");
    let bounds: Bounds = screen.elements.iter().map(|e| (e.name.clone(), rect_of(rig, &e.find))).collect();
    rig.shot("parity");
    println!("{BOUNDS}{}", serde_json::to_string(&bounds).unwrap());
    let text: Texts = screen.elements.iter().map(|e| (e.name.clone(), text_of(rig, &e.find))).collect();
    println!("{TEXT}{}", serde_json::to_string(&text).unwrap());
}

/// Runs the scenario named by `KARUI_INTERACT_CHILD`; does nothing in a normal test run.
#[test]
fn scenario_child() {
    hml_rig::child(|_, _| {}, measure);
}

// --- Electron ---

struct ElectronRun {
    bounds: HashMap<String, Bounds>,
    text: HashMap<String, Texts>,
    /// Check name to why it failed.
    adaptations: BTreeMap<String, Option<String>>,
}

static ELECTRON: OnceLock<Result<ElectronRun, String>> = OnceLock::new();

fn electron_stage() -> PathBuf {
    repo().join("target/stage/electron")
}

/// Whether both stages are there; `false` after printing why not.
fn stages() -> bool {
    if stage().is_none() {
        return false;
    }
    if electron_stage().join("out/main/index.js").exists() {
        return true;
    }
    assert!(std::env::var("KARUI_REQUIRE_STAGE").as_deref() != Ok("1"), "no Electron stage at {}", electron_stage().display());
    println!("SKIPPED: no Electron stage");
    false
}

/// The processes whose command line names `needle`: only this run's own, as `needle` is its
/// profile folder.
fn processes_naming(needle: &str) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(needle))
        })
        .collect()
}

/// One Electron session for every screen and check: cage and its bus start, the script runs
/// inside them, and everything started is stopped again before this returns.
fn run_electron() -> Result<ElectronRun, String> {
    let data = std::env::temp_dir().join(format!("karui-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(data.join("home")).map_err(|e| e.to_string())?;
    let status = Command::new("node")
        .arg(repo().join("crates/karui-host/tests/fixtures/hml-interact/prepare.mjs"))
        .args([&data, &electron_stage()])
        .status()
        .map_err(|e| format!("running node: {e}"))?;
    if !status.success() {
        return Err("prepare.mjs failed".into());
    }
    let electron = std::env::var_os("KARUI_ELECTRON")
        .map(PathBuf::from)
        .unwrap_or_else(|| electron_stage().join("node_modules/electron/dist/electron"));
    let out = data.join("bounds.json");
    let shots = repo().join("target/parity-electron");

    let mut session = Headless::start().map_err(|e| format!("{e:#}"))?;
    let env = session.env();
    for (name, value) in &env {
        if std::env::var(name).is_ok_and(|owner| owner == *value) {
            return Err(format!("the headless session's {name} is the desktop's ({value})"));
        }
    }
    let (cage, bus) = (session.cage_pid(), session.bus_pid());
    println!("headless: cage {cage}, dbus-daemon {bus}, {env:?}");
    let log = data.join("electron.log");
    let log_file = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut script = Command::new("node")
        .arg(repo().join("scripts/parity/electron-bounds.mjs"))
        .arg("--electron")
        .arg(&electron)
        .arg("--app")
        .arg(electron_stage())
        .arg("--profile")
        .arg(&data)
        .arg("--screens")
        .arg(screens_file())
        .arg("--out")
        .arg(&out)
        .arg("--shots")
        .arg(&shots)
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .env("KARUI_PARITY_RUNTIME", session.runtime_dir())
        .env("XDG_CONFIG_HOME", &data)
        .env("APPDATA", &data)
        .env("HOME", data.join("home"))
        .env("XDG_DATA_HOME", data.join("xdg-data"))
        .env("XDG_CACHE_HOME", data.join("xdg-cache"))
        .env("XDG_STATE_HOME", data.join("xdg-state"))
        .env_remove("XAUTHORITY")
        .env_remove("HML_SHARE_URL")
        .stdin(Stdio::null())
        .stdout(log_file.try_clone().map_err(|e| e.to_string())?)
        .stderr(log_file)
        // A group of its own, so a hung script can be stopped with what it started.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("running node: {e}"))?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = script.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(240) {
            // The script stops its Electron on SIGTERM.
            // SAFETY: signals the group of the child started above, which is not yet reaped.
            unsafe { libc::kill(-(script.id() as libc::pid_t), libc::SIGTERM) };
            std::thread::sleep(Duration::from_secs(5));
            let _ = script.kill();
            let _ = script.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    session.shutdown();
    let mut output = String::new();
    std::fs::File::open(&log).and_then(|mut f| f.read_to_string(&mut output)).map_err(|e| e.to_string())?;
    println!("----- electron ({:.1}s) -----\n{output}", start.elapsed().as_secs_f32());

    // Helpers can outlive the main process by a moment.
    let needle = data.display().to_string();
    let end = Instant::now() + Duration::from_secs(5);
    let mut left = processes_naming(&needle);
    while !left.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
        left = processes_naming(&needle);
    }
    if !left.is_empty() {
        return Err(format!("processes of this run are left: {left:?}"));
    }
    println!("no process of this run is left (cage {cage} and dbus-daemon {bus} were stopped)");

    if !status.is_some_and(|s| s.success()) {
        return Err(format!("electron-bounds.mjs failed ({status:?}):\n{}", tail(&output, 40)));
    }
    if output.contains("karui-interact: unexpected-network") || output.contains(MAIN_ERROR) {
        return Err(format!("Electron's main process reached for the network or threw:\n{}", tail(&output, 40)));
    }
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let bounds = serde_json::from_str(&read(&out)?).map_err(|e| e.to_string())?;
    let text = serde_json::from_str(&read(&data.join("bounds.json.text.json"))?).map_err(|e| e.to_string())?;
    let adaptations = serde_json::from_str(&read(&data.join("bounds.json.adaptations.json"))?).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&data);
    Ok(ElectronRun { bounds, text, adaptations })
}

fn electron() -> &'static ElectronRun {
    match ELECTRON.get_or_init(run_electron) {
        Ok(run) => run,
        Err(why) => panic!("{why}"),
    }
}

// --- the comparison ---

fn edges(rect: Option<Rect>) -> String {
    match rect {
        Some(r) => {
            let [l, t, r, b] = r.edges();
            format!("{l:7.1} {t:7.1} {r:7.1} {b:7.1}")
        }
        None => format!("{:>31}", "not shown"),
    }
}

/// Which of a screen's elements a test asserts.
#[derive(Clone, Copy, PartialEq)]
enum Assert {
    /// All but those with a known gap.
    Matching,
    /// The edges the scrollbar gutter moves, of the elements it moves ([`SCROLLBAR_GUTTER`]).
    Gutter,
}

fn parity(screen_name: &str, scenario: &'static str, assert: Assert) {
    if std::env::var_os(CHILD_ENV).is_some() || !stages() {
        return;
    }
    KARUI.scenario(scenario);
    let line = KARUI.output(scenario).lines().find_map(|l| l.strip_prefix(BOUNDS)).expect("the child's bounds");
    let karui: Bounds = serde_json::from_str(line).unwrap();
    let chromium = &electron().bounds[screen_name];
    let screen = screens().into_iter().find(|s| s.name == screen_name).expect("the screen");
    let mut table = format!(
        "{screen_name}: edges are left top right bottom\n{:24} {:>31}   {:>31}   difference\n",
        "element", "Chromium", "KarUI"
    );
    let mut failed = Vec::new();
    let line = KARUI.output(scenario).lines().find_map(|l| l.strip_prefix(TEXT)).expect("the child's text metrics");
    let karui_text: Texts = serde_json::from_str(line).unwrap();
    let chromium_text = &electron().text[screen_name];
    let gutter = SCROLLBAR_GUTTER.iter().find(|(s, _)| *s == screen_name).map_or(&[][..], |(_, e)| e);
    for (name, _) in gutter {
        assert!(screen.elements.iter().any(|e| e.name == *name), "screens.json has no {screen_name}.{name}");
    }
    for element in &screen.elements {
        let (c, k) = (chromium[&element.name], karui[&element.name]);
        let tol = element.tol.unwrap_or(TOLERANCE);
        let moved = gutter.iter().find(|(name, _)| *name == element.name).map(|(_, at_right)| *at_right);
        // Which of (left, top, right, bottom) are over, for this test.
        let (difference, over) = match (c, k) {
            (Some(c), Some(k)) => {
                let d: Vec<f32> = c.edges().iter().zip(k.edges()).map(|(c, k)| k - c).collect();
                let text = d.iter().map(|d| format!("{d:+6.1}")).collect::<Vec<_>>().join(" ");
                let over = (0..4).any(|edge| match (assert, moved) {
                    (Assert::Matching, None) => d[edge].abs() > tol,
                    // The right edge is the gutter test's; a right-anchored left edge moved with it.
                    (Assert::Matching, Some(at_right)) => {
                        let expected = if at_right && edge == 0 { GUTTER } else { 0.0 };
                        edge != 2 && (d[edge] - expected).abs() > tol
                    }
                    (Assert::Gutter, None) => false,
                    (Assert::Gutter, Some(at_right)) => (edge == 2 || (at_right && edge == 0)) && d[edge].abs() > tol,
                });
                (text, over)
            }
            // Not shown is a failure of the running test, whichever elements it is.
            _ => ("-".into(), assert == Assert::Matching || moved.is_some()),
        };
        let (ct, kt) = (chromium_text[&element.name], karui_text[&element.name]);
        let text_over = assert == Assert::Matching
            && match (ct, kt) {
                (Some(c), Some(k)) => {
                    let near = |a: f32, b: f32| (a - b).abs() <= TEXT_TOLERANCE;
                    !near(c.font_size, k.font_size)
                        || c.line_height.is_some_and(|c| !k.line_height.is_some_and(|k| near(c, k)))
                }
                _ => true,
            };
        if over {
            failed.push(element.name.clone());
        }
        if text_over {
            failed.push(format!("{} (font/line)", element.name));
        }
        let show = |t: Option<TextMetrics>| t.map_or("-".into(), |t| t.to_string());
        let mark = if over || text_over { "  <-- over" } else { "" };
        table.push_str(&format!(
            "{:24} {}   {}   {difference}   font/line {} {}{mark}\n",
            element.name,
            edges(c),
            edges(k),
            show(ct),
            show(kt)
        ));
    }
    println!("{table}");
    assert!(failed.is_empty(), "{failed:?} differ from Chromium:\n{table}");
}

#[test]
fn parity_library() {
    parity("library", "parity_library", Assert::Matching);
}

#[test]
fn parity_game_mods() {
    parity("game_mods", "parity_game_mods", Assert::Matching);
}

#[test]
fn parity_browse_thunderstore() {
    parity("browse_thunderstore", "parity_browse_thunderstore", Assert::Matching);
}

#[test]
fn parity_settings_modal() {
    parity("settings_modal", "parity_settings_modal", Assert::Matching);
}

#[test]
fn parity_config_editor() {
    parity("config_editor", "parity_config_editor", Assert::Matching);
}

#[test]
fn parity_log_viewer() {
    parity("log_viewer", "parity_log_viewer", Assert::Matching);
}

#[test]
#[ignore = "KarUI reserves no 10 px scrollbar gutter, see docs/notes/known-gaps.md"]
fn parity_settings_modal_scrollbar_gutter() {
    parity("settings_modal", "parity_settings_modal", Assert::Gutter);
}

#[test]
#[ignore = "KarUI reserves no 10 px scrollbar gutter, see docs/notes/known-gaps.md"]
fn parity_log_viewer_scrollbar_gutter() {
    parity("log_viewer", "parity_log_viewer", Assert::Gutter);
}

#[test]
fn electron_runs_karui_branch_adaptations() {
    if std::env::var_os(CHILD_ENV).is_some() || !stages() {
        return;
    }
    let results = &electron().adaptations;
    for name in ["modal_opens", "ctrl_f_focuses_search", "github_radios_arrow_keys", "no_page_errors"] {
        assert_eq!(results.get(name), Some(&None), "{name}: {results:#?}");
    }
}

/// Both finders, on one tree, pick the same node: the Rust one on the host's tree, the script's
/// (run by node) on a stand-in for the same DOM.
#[test]
fn find_query_matches_same_node_in_rust_and_js() {
    // Document order: 2 (header), 3 and its text, 4 (input), 5 (div) holding 6 and 7; then 8,
    // a second match of most queries.
    let batch = r#"[
        ["c",2,"header",{"className":"relative z-[60] flex","title":"Bar"}],
        ["c",3,"span",{"className":"sr-only"}],["t",30,"Search "],["t",31,"games"],["a",3,30],["a",3,31],["a",2,3],
        ["c",4,"input",{"placeholder":"Search games","data-bench":"game-search","className":"h-10"}],["a",2,4],
        ["c",5,"div",{"className":"flex gap-6"}],["a",2,5],
        ["c",6,"button",{"className":"h-9 rounded-md","title":"Close"}],["t",60,"  Config "],["a",6,60],["a",5,6],
        ["c",7,"button",{"className":"h-9 rounded-full","title":"Close"}],["t",70,"Config files"],["a",7,70],["a",5,7],
        ["c",8,"input",{"placeholder":"Search games","className":"h-9 rounded-md"}],["a",2,8],
        ["a",0,2]
    ]"#;
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();

    let queries = [
        r#"{"text":"files"}"#,
        r#"{"text":"Config"}"#,
        r#"{"exact":"Config"}"#,
        r#"{"exact":"Search games"}"#,
        r#"{"placeholder":"Search games"}"#,
        r#"{"title":"Close"}"#,
        r#"{"bench":"game-search"}"#,
        r#"{"tag":"button","classHas":"rounded-full"}"#,
        r#"{"tag":"header","classHas":"z-[60]"}"#,
        r#"{"tag":"div","classHas":"gap-6"}"#,
        r#"{"exact":"nothing"}"#,
    ];
    let rust: Vec<Option<u64>> = queries.iter().map(|q| find(&tree, &serde_json::from_str(q).unwrap())).collect();
    assert_eq!(
        rust,
        [Some(7), Some(6), Some(6), Some(3), Some(4), Some(6), Some(4), Some(7), Some(2), Some(5), None]
    );

    fn dom(tree: &Tree, id: u64) -> serde_json::Value {
        match &tree.node(id).unwrap().kind {
            karui_tree::NodeKind::Text(text) => serde_json::json!({ "nodeType": 3, "textContent": text.as_str() }),
            karui_tree::NodeKind::Element { tag, props } => serde_json::json!({
                "nodeType": 1,
                "id": id,
                "tagName": tag_name(tag).to_uppercase(),
                "attrs": {
                    "class": props.class_name.as_deref(),
                    "title": props.title,
                    "placeholder": props.placeholder,
                    "data-bench": props.bench,
                },
                "childNodes": tree.children(id).iter().map(|&c| dom(tree, c)).collect::<Vec<_>>(),
            }),
        }
    }
    let body = serde_json::json!({ "nodeType": 1, "childNodes": [dom(&tree, 2)] });
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/parity/electron-bounds.mjs");
    let program = format!(
        "import {{ findInDocument }} from {};
         const wrap = (n) => {{
           if (n.nodeType === 1) {{
             n.childNodes = n.childNodes.map(wrap);
             n.getAttribute = (name) => n.attrs?.[name] ?? null;
           }}
           return n;
         }};
         const body = wrap({body});
         console.log(JSON.stringify([{}].map((q) => findInDocument(body, q)?.id ?? null)));",
        serde_json::to_string(&script).unwrap(),
        queries.join(",")
    );
    let output = Command::new("node").args(["--input-type=module", "-e", &program]).output().expect("running node");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let js: Vec<Option<u64>> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(js, rust);
}
