//! M2's hand checks of the shell, launching, tools and toasts, as scenarios on HML's real main
//! process and renderer. Each asserts one visible or recorded outcome. The rig is in `hml_rig`
//! (no window on any desktop, its own profile and home folder, a fake clipboard, and no process
//! that could start Steam or a game).

mod hml_rig;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, point, px};
use karui_electron::WindowOp;
use karui_host::view::WindowGesture;
use karui_tree::{AppRegion, Tag, Tree};

use hml_rig::*;

const SCENARIOS: &[&str] = &[
    "title_bar_buttons_and_drag",
    "profiles_create_rename_delete",
    "launch_bar_launch_reaches_main",
    "mod_row_menu_opens_over_list_and_escape_closes",
    "config_editor_raw_mode_round_trips",
    "select_and_copy_in_readme",
    "toast_appears_and_dismisses",
];

static SUITE: LazyLock<Outcomes> = LazyLock::new(|| Outcomes::new(SCENARIOS));

fn scenario(name: &'static str) {
    SUITE.scenario(name);
}

#[test]
fn title_bar_buttons_and_drag() {
    scenario("title_bar_buttons_and_drag");
}

#[test]
fn profiles_create_rename_delete() {
    scenario("profiles_create_rename_delete");
}

#[test]
fn launch_bar_launch_reaches_main() {
    scenario("launch_bar_launch_reaches_main");
}

#[test]
fn mod_row_menu_opens_over_list_and_escape_closes() {
    scenario("mod_row_menu_opens_over_list_and_escape_closes");
}

#[test]
fn config_editor_raw_mode_round_trips() {
    scenario("config_editor_raw_mode_round_trips");
}

#[test]
fn select_and_copy_in_readme() {
    scenario("select_and_copy_in_readme");
}

#[test]
fn toast_appears_and_dismisses() {
    scenario("toast_appears_and_dismisses");
}

#[test]
fn zero_js_errors_across_all_scenarios() {
    SUITE.zero_js_errors();
}

/// Runs the scenario named by `KARUI_INTERACT_CHILD`; does nothing in a normal test run.
#[test]
fn scenario_child() {
    hml_rig::child(seed, |rig, name| match name {
        "title_bar_buttons_and_drag" => title_bar_body(rig),
        "profiles_create_rename_delete" => profiles_body(rig),
        "launch_bar_launch_reaches_main" => launch_body(rig),
        "mod_row_menu_opens_over_list_and_escape_closes" => mod_menu_body(rig),
        "config_editor_raw_mode_round_trips" => raw_config_body(rig),
        "select_and_copy_in_readme" => select_copy_body(rig),
        "toast_appears_and_dismisses" => toast_body(rig),
        other => panic!("no scenario {other}"),
    });
}

/// What a scenario needs beyond prepare.mjs's world.
fn seed(name: &str, data: &Path) {
    let edit = |file: PathBuf, change: &dyn Fn(&mut serde_json::Value)| {
        let mut json = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        change(&mut json);
        std::fs::write(&file, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    };
    match name {
        // Without the bench's (empty) Steam folder override, HML looks for Steam under the home
        // folder, which the rig leaves empty: HML finds none.
        "launch_bar_launch_reaches_main" => edit(data.join("hml/settings.json"), &|settings| {
            settings.as_object_mut().unwrap().remove("steamRootOverride");
        }),
        // More mods, so there are rows under the first row's menu.
        "mod_row_menu_opens_over_list_and_escape_closes" => edit(profile_dir(data).join("hml-profile.json"), &|manifest| {
            let mods = manifest["mods"].as_array_mut().unwrap();
            for name in ["ZebraMod", "ZuluMod", "ZyzzyvaMod"] {
                let mut extra = mods[0].clone();
                extra["id"] = format!("KaruiTest-{name}").into();
                extra["name"] = name.into();
                extra["source"]["fullName"] = format!("KaruiTest-{name}").into();
                extra["files"] = serde_json::json!([]);
                extra["disableable"] = serde_json::json!([]);
                mods.push(extra);
            }
        }),
        _ => {}
    }
}

// --- helpers ---

/// The first element with tag `tag` whose own text is `text`.
fn find_tag_text(t: &Tree, tag: Tag, text: &str) -> Option<u64> {
    elements(t).into_iter().find(|&id| element_of(t, id).is_some_and(|(found, _)| *found == tag) && own_text(t, id).trim() == text)
}

/// The row `text` of the menu whose trigger is titled `trigger` (every menu's rows are in the
/// tree, open or not).
fn menu_row(t: &Tree, trigger: &str, text: &str) -> Option<u64> {
    let details = ancestor(t, find_title(t, trigger)?, |tag, _| *tag == Tag::Details)?;
    elements(t).into_iter().find(|&id| own_text(t, id).trim() == text && ancestor(t, id, |tag, _| *tag == Tag::Details) == Some(details))
}

/// Whether the node drawn on top at `at` is `id` or inside it.
fn on_top(rig: &mut Rig, id: u64, at: Point<Pixels>) -> bool {
    let Some(top) = rig.view(|v, _, _| v.topmost_at(at)) else { return false };
    rig.tree(|t| {
        let mut node = Some(top);
        while let Some(n) = node {
            if n == id {
                return true;
            }
            node = t.parent(n);
        }
        false
    })
}

/// Waits for node `id` to be drawn on top at its centre, and returns that point.
fn wait_on_top(rig: &mut Rig, what: &str, id: u64) -> Point<Pixels> {
    rig.wait_until(&format!("{what} drawn on top"), |rig| {
        rig.bounds(id).is_some_and(|b| b.size.height > px(0.) && on_top(rig, id, b.center()))
    });
    rig.settle(200);
    rig.centre(id)
}

/// Opens the menu titled `trigger` and clicks its row `text`.
fn choose(rig: &mut Rig, trigger: &str, text: &str) {
    let summary = rig.find(trigger, |t| find_title(t, trigger));
    rig.click(summary);
    let row = rig.find(text, |t| menu_row(t, trigger, text));
    let at = wait_on_top(rig, text, row);
    rig.press(at, MouseButton::Left);
}

fn mouse_down(rig: &mut Rig, at: Point<Pixels>, click_count: usize) {
    rig.event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count, first_mouse: false }));
}

fn mouse_up(rig: &mut Rig, at: Point<Pixels>, click_count: usize) {
    rig.event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count }));
}

fn drag_to(rig: &mut Rig, from: Point<Pixels>, to: Point<Pixels>) {
    rig.move_to(from);
    mouse_down(rig, from, 1);
    for step in 1..=4 {
        let f = step as f32 / 4.0;
        let at = point(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        rig.event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::none() }));
    }
    mouse_up(rig, to, 1);
}

/// The profile folders of the game whose manifest has the name `name`.
fn profiles_named(data: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(dirs) = std::fs::read_dir(profile_dir(data).parent().unwrap()) else { return Vec::new() };
    dirs.filter_map(|d| {
        let dir = d.ok()?.path();
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("hml-profile.json")).ok()?).ok()?;
        (manifest["name"] == name).then_some(dir)
    })
    .collect()
}

fn config_file(data: &Path) -> PathBuf {
    profile_dir(data).join("BepInEx/config/KaruiTest.TableMod.cfg")
}

/// The game's Config tab with TableMod's config file open as a form.
fn open_config(rig: &mut Rig) {
    rig.open_game();
    let tab = rig.find("Config tab", |t| find_exact(t, "Config"));
    rig.click(tab);
    rig.wait_for("the config file list", |t| find_text(t, "KaruiTest.TableMod").is_some());
    let file = rig.find("the config file", |t| find_text(t, "KaruiTest.TableMod"));
    rig.click(file);
    rig.wait_for("the config form", |t| find_exact(t, "Glow").is_some());
}

// --- scenarios ---

/// Every IPC channel of a window button, the window operation the main process then asked for,
/// and the title bar's drag region.
fn title_bar_body(rig: &mut Rig) {
    let button = |rig: &Rig, title: &str| rig.find(title, |t| find_title(t, title));
    let minimise = button(rig, "Minimize");
    let header = rig.find("the title bar", |t| ancestor(t, minimise, |tag, _| *tag == Tag::Header));
    // What the window itself was asked to do: (minimise, zoom, start a move).
    fn calls(rig: &mut Rig) -> (usize, usize, usize) {
        let window = rig.window;
        let calls = rig.cx.update_window(window, |_, window, _| window.karui_window_calls()).unwrap().expect("a test window");
        (calls.minimize, calls.zoom, calls.start_window_move)
    }
    assert_eq!(calls(rig), (0, 0, 0));
    let spacer = rig.find("the title bar's spacer", |t| {
        descendant(t, header, &|_, p| p.class_name.as_deref().is_some_and(|c| c.contains("min-w-4 flex-1")))
    });
    let at = rig.centre(spacer);
    rig.press(at, MouseButton::Left);
    assert_eq!(rig.view(|v, _, _| v.last_press_region()), Some(AppRegion::Drag), "a press on the title bar");
    // Windows and macOS move and zoom from the drag region themselves.
    if cfg!(target_os = "linux") {
        assert_eq!(rig.view(|v, _, _| v.window_gestures()), [WindowGesture::Move], "a press moves the window");
        assert_eq!(calls(rig), (0, 0, 1), "a press starts one window move");
        for click_count in [1, 2] {
            mouse_down(rig, at, click_count);
            mouse_up(rig, at, click_count);
        }
        assert_eq!(rig.view(|v, _, _| v.window_gestures().last().copied()), Some(WindowGesture::Zoom), "a double press");
        // Its first press starts a move, its second zooms.
        assert_eq!(calls(rig), (0, 1, 2), "a double press zooms");
    }
    let gestures = rig.view(|v, _, _| v.window_gestures()).len();
    let (_, zooms, moves) = calls(rig);

    let asked = |rig: &Rig, op: WindowOp| rig.window_ops().iter().any(|(_, o)| *o == op);
    rig.click(minimise);
    assert_ne!(rig.view(|v, _, _| v.last_press_region()), Some(AppRegion::Drag), "the button is not a drag region");
    rig.wait_until("the minimise request", |rig| asked(rig, WindowOp::Minimize));
    assert!(rig.ipc_channels().iter().any(|c| c == "hml:window:minimize"), "{:?}", rig.ipc_channels());
    assert_eq!(calls(rig), (1, zooms, moves), "the window was not minimised");

    let maximise = button(rig, "Maximize");
    rig.click(maximise);
    rig.wait_until("the maximise request", |rig| asked(rig, WindowOp::Maximize));
    assert_eq!(calls(rig), (1, zooms + 1, moves), "the window was not zoomed");
    assert_eq!(rig.view(|v, _, _| v.window_gestures()).len(), gestures, "a button press moved the window");

    let close = button(rig, "Close");
    let at = rig.centre(close);
    rig.move_to(at);
    mouse_down(rig, at, 1);
    // The release closes the window: nothing is left to draw after it.
    mouse_up(rig, at, 1);
    rig.wait_until("the app to exit", |rig| rig.host().exited().is_some());
    assert_eq!(rig.host().exited(), Some(0));
}

fn profiles_body(rig: &mut Rig) {
    rig.open_game();
    let data = rig.data.clone();
    let add = rig.find("New profile button", |t| find_title(t, "New profile"));
    rig.click(add);
    rig.wait_for("the name field", |t| find_placeholder(t, "Profile name").is_some());
    let field = rig.find("the name field", |t| find_placeholder(t, "Profile name"));
    rig.wait_until("the name field focused", |rig| rig.focused() == Some(field));
    rig.type_text("Friday");
    rig.key("enter");
    rig.wait_until("main to create the profile", |_| profiles_named(&data, "Friday").len() == 1);
    let dir = profiles_named(&data, "Friday").remove(0);
    assert!(dir.is_dir());
    rig.wait_for("the new profile's row", |t| find_title(t, "Actions for Friday").is_some());
    rig.settle(300);
    rig.shot("1-created");

    choose(rig, "Actions for Friday", "Rename");
    let named = |t: &Tree| find_where(t, |tag, p| *tag == Tag::Input && p.class_name.as_deref().is_some_and(|c| c.contains("border-ember/60")));
    rig.wait_for("the rename field", |t| named(t).is_some());
    let field = rig.find("the rename field", named);
    rig.wait_until("the rename field focused", |rig| rig.focused() == Some(field));
    // The field selects its text as it takes focus, so typing replaces it.
    rig.type_text("Sunday");
    rig.key("enter");
    rig.wait_until("main to rename the profile", |_| profiles_named(&data, "Friday").is_empty());
    assert_eq!(profiles_named(&data, "Sunday"), [dir.clone()], "the profile's new name");
    rig.wait_for("the renamed row", |t| find_title(t, "Actions for Sunday").is_some());
    rig.settle(300);

    choose(rig, "Actions for Sunday", "Delete…");
    rig.wait_for("the delete dialog", |t| find_exact(t, "Delete profile").is_some());
    rig.settle(600);
    rig.shot("2-delete");
    let confirm = rig.find("Delete profile button", |t| find_tag_text(t, Tag::Button, "Delete profile"));
    rig.click(confirm);
    rig.wait_until("main to delete the profile", |_| !dir.exists());
    rig.wait_for("the row to go", |t| find_title(t, "Actions for Sunday").is_none());
}

fn launch_body(rig: &mut Rig) {
    rig.open_game();
    // The launch bar's warning (LaunchBar.tsx, `steam-not-found`).
    rig.wait_for("the missing-Steam warning", |t| find_exact(t, "Steam not found").is_some());
    let warning = rig.find("the warning", |t| find_exact(t, "Steam not found"));
    let chip = rig.find("the warning's chip", |t| {
        ancestor(t, warning, |_, p| p.title.as_deref() == Some("HML could not find Steam. Set the Steam folder in settings."))
    });
    wait_on_top(rig, "the missing-Steam warning", chip);
    rig.shot("1-warning");
    assert!(!rig.ipc_channels().iter().any(|c| c == "hml:launch"));
    let start = rig.find("Start modded", |t| find_tag_text(t, Tag::Button, "Start modded"));
    rig.click(start);
    rig.wait_until("the launch to reach main", |rig| rig.ipc_channels().iter().any(|c| c == "hml:launch"));
    // Main refused it (services.ts), so nothing was started.
    rig.wait_for("main's answer", |t| find_text(t, "Steam was not found. Set the Steam folder in settings.").is_some());
}

fn mod_menu_body(rig: &mut Rig) {
    rig.open_game_showing("4 of 4 enabled");
    let trigger = "Actions for TableMod";
    let summary = rig.find(trigger, |t| find_title(t, trigger));
    rig.click(summary);
    let first = rig.find("Details…", |t| menu_row(t, trigger, "Details…"));
    let at = wait_on_top(rig, "the menu's first item", first);
    let panel = rig.find("the menu panel", |t| ancestor(t, first, |_, p| p.class_name.as_deref().is_some_and(|c| c.contains("z-20"))));
    // It hangs over the rows below it, and is drawn over them.
    let below = rig.find("ZebraMod's row", |t| find_exact(t, "ZebraMod"));
    let (panel_b, below_b): (Bounds<Pixels>, Bounds<Pixels>) = (rig.bounds(panel).unwrap(), rig.bounds(below).unwrap());
    assert!(panel_b.bottom() > below_b.center().y, "the menu does not reach the next row: {panel_b:?} {below_b:?}");
    let overlap = point(panel_b.center().x, below_b.center().y);
    assert!(on_top(rig, panel, overlap), "the list shows through the menu at {overlap:?}");
    rig.shot("1-menu");
    rig.key("escape");
    rig.wait_until("Escape to remove the menu", |rig| !on_top(rig, panel, at) && !on_top(rig, panel, overlap));
}

fn raw_config_body(rig: &mut Rig) {
    open_config(rig);
    let cfg = config_file(&rig.data);
    let original = std::fs::read_to_string(&cfg).unwrap();
    let text = rig.find("the Text button", |t| find_tag_text(t, Tag::Button, "Text"));
    rig.click(text);
    let area = |t: &Tree| find_where(t, |tag, _| *tag == Tag::Textarea);
    rig.wait_for("the raw text", |t| area(t).is_some());
    let field = rig.find("the raw text", area);
    rig.wait_until("the raw text drawn", |rig| rig.bounds(field).is_some_and(|b| b.size.height > px(0.)));
    // A press below the text puts the caret at its end, after the last line's newline.
    let b = rig.bounds(field).unwrap();
    rig.press(point(b.right() - px(20.), b.bottom() - px(20.)), MouseButton::Left);
    rig.wait_until("the raw text focused", |rig| rig.focused() == Some(field));
    assert!(original.ends_with("Glow = true\n"));
    rig.key("left");
    for _ in 0.."true".len() {
        rig.key("backspace");
    }
    rig.type_text("false");
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), original, "saved before Ctrl+S");
    rig.shot("1-raw-edited");
    rig.ctrl("s");
    let want = original.replace("Glow = true", "Glow = false");
    rig.wait_until("Ctrl+S to save the edited text", |_| std::fs::read_to_string(&cfg).unwrap() == want);
    // And back: the form reads what was typed.
    let form = rig.find("the Form button", |t| find_tag_text(t, Tag::Button, "Form"));
    rig.click(form);
    // The switch, not the row's "Reset" link: `bg-line` off, `bg-ember` on (ui.tsx, `Toggle`).
    let switch_off = |t: &Tree| {
        let row = ancestor(t, find_exact(t, "Glow")?, |tag, _| *tag == Tag::Li)?;
        let switch = descendant(t, row, &|tag, p| *tag == Tag::Button && p.class_name.as_deref().is_some_and(|c| c.contains("rounded-full")))?;
        element_of(t, switch).map(|(_, p)| p.class_name.as_deref().is_some_and(|c| c.contains("bg-line")))
    };
    rig.wait_for("the form with Glow off", |t| switch_off(t) == Some(true));
}

fn select_copy_body(rig: &mut Rig) {
    const PARAGRAPH: &str = "A test package for KarUI's interaction scenarios. Its README has a table:";
    rig.open_game();
    let details = rig.find("TableMod's details button", |t| find_title(t, "Details for TableMod"));
    rig.click(details);
    let md_of = |t: &Tree| find_where(t, |tag, p| *tag == Tag::Markdown && p.source.as_deref().is_some_and(|s| s.contains("| Setting")));
    rig.wait_for("the README", |t| md_of(t).is_some());
    let md = rig.find("README markdown", md_of);
    let paragraph = |rig: &mut Rig| rig.view(|v, _, _| v.markdown_texts(md)).into_iter().find(|(t, _)| t == PARAGRAPH).and_then(|(_, b)| b);
    rig.wait_until("the paragraph drawn", |rig| paragraph(rig).is_some());
    // The dialog's entry animation moves it: take its place once it has settled.
    rig.settle(600);
    let b = paragraph(rig).unwrap();
    assert_eq!(rig.clipboard_text(), None, "the test clipboard starts empty");
    drag_to(rig, point(b.left(), b.top() + px(4.)), point(b.right() + px(8.), b.bottom() - px(4.)));
    rig.shot("1-selected");
    rig.ctrl("c");
    assert_eq!(rig.clipboard_text().as_deref(), Some(PARAGRAPH));
}

fn toast_body(rig: &mut Rig) {
    const SAVED: &str = "Saved KaruiTest.TableMod.cfg";
    open_config(rig);
    let toggle = rig.find("Glow's switch", |t| toggle_near(t, "Glow"));
    rig.click(toggle);
    rig.wait_for("the edit (a Reset link)", |t| find_exact(t, "Reset").is_some());
    assert!(rig.tree(|t| find_exact(t, SAVED).is_none()), "the toast is up before the save");
    let pressed = Instant::now();
    rig.ctrl("s");
    rig.wait_for("the saved toast", |t| find_exact(t, SAVED).is_some());
    let shown = Instant::now();
    let message = rig.find("the toast's message", |t| find_exact(t, SAVED));
    wait_on_top(rig, "the toast", message);
    rig.shot("1-toast");
    // HML dismisses a success toast after 4 s (store.ts, `toast`): it must be gone 1 s after
    // that. A poll fails only if it began past the limit and still finds the toast, so a slow
    // machine that polls late does not.
    let limit = shown + Duration::from_secs(5);
    loop {
        let poll = Instant::now();
        rig.settle(50);
        if rig.tree(|t| find_exact(t, SAVED).is_none()) {
            break;
        }
        assert!(poll <= limit, "the toast is still up {:?} after it appeared", poll - shown);
    }
    // The timer cannot have started before the key, so a slow machine only lengthens this.
    let after = pressed.elapsed();
    assert!(after >= Duration::from_secs(4), "the toast went {after:?} after the save");
}
