//! M2's hand checks (shell, launching, tools, toasts, browsing, blur, share, context menus and
//! keyboard-only dialogs), as scenarios on HML's real main
//! process and renderer. Each asserts one visible or recorded outcome. The rig is in `hml_rig`
//! (no window on any desktop, its own profile and home folder, a fake clipboard, and no process
//! that could start Steam or a game).

mod hml_rig;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, point, px};
use karui_electron::WindowOp;
use karui_host::dialog::{DialogRequest, FakeAnswer};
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
    "thunderstore_browse_lists_and_opens_detail",
    "nexus_browse_and_detail",
    "github_browse_and_detail_readme",
    "github_readme_relative_image_and_link",
    "modal_backdrop_blurs",
    "grid_badges_have_backdrop_blur",
    "sidebar_cover_has_layer_blur",
    "share_and_import_round_trip",
    "context_menu_cut_copy_paste_in_search_box",
    "keyboard_only_dialog_tab_between_fields",
    "context_menu_paste_in_rename_field_keeps_it_open",
    "install_from_file_uses_open_dialog",
    "context_menu_over_mod_list_takes_click",
    "title_bar_menu_item_hover_over_grid",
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
fn context_menu_paste_in_rename_field_keeps_it_open() {
    scenario("context_menu_paste_in_rename_field_keeps_it_open");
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
fn thunderstore_browse_lists_and_opens_detail() {
    scenario("thunderstore_browse_lists_and_opens_detail");
}

#[test]
fn nexus_browse_and_detail() {
    scenario("nexus_browse_and_detail");
}

#[test]
fn github_browse_and_detail_readme() {
    scenario("github_browse_and_detail_readme");
}

#[test]
fn github_readme_relative_image_and_link() {
    scenario("github_readme_relative_image_and_link");
}

#[test]
fn modal_backdrop_blurs() {
    scenario("modal_backdrop_blurs");
}

#[test]
fn grid_badges_have_backdrop_blur() {
    scenario("grid_badges_have_backdrop_blur");
}

#[test]
fn sidebar_cover_has_layer_blur() {
    scenario("sidebar_cover_has_layer_blur");
}

#[test]
fn share_and_import_round_trip() {
    scenario("share_and_import_round_trip");
}

#[test]
fn context_menu_cut_copy_paste_in_search_box() {
    scenario("context_menu_cut_copy_paste_in_search_box");
}

#[test]
fn keyboard_only_dialog_tab_between_fields() {
    scenario("keyboard_only_dialog_tab_between_fields");
}

#[test]
fn install_from_file_uses_open_dialog() {
    scenario("install_from_file_uses_open_dialog");
}

#[test]
fn context_menu_over_mod_list_takes_click() {
    scenario("context_menu_over_mod_list_takes_click");
}

#[test]
fn title_bar_menu_item_hover_over_grid() {
    scenario("title_bar_menu_item_hover_over_grid");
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
        "context_menu_paste_in_rename_field_keeps_it_open" => rename_paste_body(rig),
        "launch_bar_launch_reaches_main" => launch_body(rig),
        "mod_row_menu_opens_over_list_and_escape_closes" => mod_menu_body(rig),
        "config_editor_raw_mode_round_trips" => raw_config_body(rig),
        "select_and_copy_in_readme" => select_copy_body(rig),
        "toast_appears_and_dismisses" => toast_body(rig),
        "thunderstore_browse_lists_and_opens_detail" => thunderstore_browse_body(rig),
        "nexus_browse_and_detail" => nexus_browse_body(rig),
        "github_browse_and_detail_readme" => github_browse_body(rig),
        "github_readme_relative_image_and_link" => github_links_body(rig),
        "modal_backdrop_blurs" => modal_blur_body(rig),
        "grid_badges_have_backdrop_blur" => badge_blur_body(rig),
        "sidebar_cover_has_layer_blur" => cover_blur_body(rig),
        "share_and_import_round_trip" => share_body(rig),
        "context_menu_cut_copy_paste_in_search_box" => context_menu_body(rig),
        "keyboard_only_dialog_tab_between_fields" => keyboard_dialog_body(rig),
        "install_from_file_uses_open_dialog" => install_from_file_body(rig),
        "context_menu_over_mod_list_takes_click" => menu_over_mods_body(rig),
        "title_bar_menu_item_hover_over_grid" => title_menu_hover_body(rig),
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
        "mod_row_menu_opens_over_list_and_escape_closes" | "context_menu_over_mod_list_takes_click" => edit(profile_dir(data).join("hml-profile.json"), &|manifest| {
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
        // A second package, not installed, so the Online list has more than the installed one.
        "thunderstore_browse_lists_and_opens_detail" => edit(data.join("hml/cache/thunderstore").join(format!("{GAME}.json")), &|index| {
            let packages = index["packages"].as_array_mut().unwrap();
            let mut extra = packages[0].clone();
            extra["name"] = "BrowseMod".into();
            extra["fullName"] = "KaruiTest-BrowseMod".into();
            extra["description"] = "Only found by browsing.".into();
            packages.push(extra);
        }),
        // The fixtures list the game on Nexus Mods for this scenario alone.
        "nexus_browse_and_detail" => std::fs::write(data.join("nexus-listed"), "").unwrap(),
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

/// HML's rename field commits on blur, and its edit menu prevents the `mousedown` on its rows:
/// Paste from it goes into the field, which stays open.
fn rename_paste_body(rig: &mut Rig) {
    rig.open_game();
    let data = rig.data.clone();
    let add = rig.find("New profile button", |t| find_title(t, "New profile"));
    rig.click(add);
    rig.wait_for("the name field", |t| find_placeholder(t, "Profile name").is_some());
    let field = rig.find("the name field", |t| find_placeholder(t, "Profile name"));
    rig.wait_until("the name field focused", |rig| rig.focused() == Some(field));
    rig.type_text("Friday");
    rig.key("enter");
    rig.wait_for("the new profile's row", |t| find_title(t, "Actions for Friday").is_some());
    rig.settle(300);
    choose(rig, "Actions for Friday", "Rename");
    let named = |t: &Tree| find_where(t, |tag, p| *tag == Tag::Input && p.class_name.as_deref().is_some_and(|c| c.contains("border-ember/60")));
    rig.wait_for("the rename field", |t| named(t).is_some());
    let field = rig.find("the rename field", named);
    rig.wait_until("the rename field focused", |rig| rig.focused() == Some(field));
    rig.settle(300);
    // The field selected its name as it took focus: the paste replaces it.
    rig.cx.update(|app| app.write_to_clipboard(gpui::ClipboardItem::new_string("Weekend".into())));
    let at = wait_on_top(rig, "the rename field", field);
    edit_menu(rig, at, "Paste");
    rig.wait_until("the pasted name in the open field", |rig| input_text(rig, field).as_deref() == Some("Weekend"));
    assert!(rig.tree(|t| named(t) == Some(field)), "the rename field closed");
    assert_eq!(rig.focused(), Some(field), "the field lost focus");
    assert_eq!(profiles_named(&data, "Friday").len(), 1, "the rename was committed by the menu");
    rig.shot("1-pasted");
    rig.key("enter");
    rig.wait_until("main to rename the profile", |_| profiles_named(&data, "Weekend").len() == 1);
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

// --- browsing ---

/// The game's Online tab, on the catalogue whose switch button reads `source`.
fn open_online(rig: &mut Rig, source: &str) {
    rig.open_game();
    let tab = rig.find("Online tab", |t| find_exact(t, "Online"));
    rig.click(tab);
    rig.wait_for(&format!("the {source} switch"), |t| find_tag_text(t, Tag::Button, source).is_some());
    let button = rig.find(source, |t| find_tag_text(t, Tag::Button, source));
    let at = wait_on_top(rig, source, button);
    rig.press(at, MouseButton::Left);
}

/// Clicks the button named `name` (a result's name) once it is drawn.
fn open_result(rig: &mut Rig, name: &str) {
    rig.wait_for(&format!("{name} in the results"), |t| find_tag_text(t, Tag::Button, name).is_some());
    let row = rig.find(name, |t| find_tag_text(t, Tag::Button, name));
    let at = wait_on_top(rig, name, row);
    rig.press(at, MouseButton::Left);
    rig.wait_for("the detail dialog", |t| dialog(t).is_some());
}

fn dialog(t: &Tree) -> Option<u64> {
    find_where(t, |tag, _| *tag == Tag::Dialog)
}

/// Whether the open dialog's text has `needle`.
fn dialog_says(t: &Tree, needle: &str) -> bool {
    dialog(t).is_some_and(|d| deep_text(t, d).contains(needle))
}

fn close_dialog(rig: &mut Rig) {
    rig.key("escape");
    rig.wait_for("the dialog to close", |t| dialog(t).is_none());
}

/// The Markdown node whose source has `needle`.
fn markdown_with(t: &Tree, needle: &str) -> Option<u64> {
    find_where(t, |tag, p| *tag == Tag::Markdown && p.source.as_deref().is_some_and(|s| s.contains(needle)))
}

fn thunderstore_browse_body(rig: &mut Rig) {
    open_online(rig, "Thunderstore");
    rig.wait_for("both packages listed", |t| {
        find_tag_text(t, Tag::Button, "TableMod").is_some() && find_exact(t, "Only found by browsing.").is_some()
    });
    rig.shot("1-list");
    open_result(rig, "BrowseMod");
    rig.wait_for("the package's README", |t| dialog(t).is_some() && markdown_with(t, "| Setting").is_some());
    assert!(rig.tree(|t| dialog_says(t, "Only found by browsing.")), "the detail is another package's");
    let md = rig.find("README", |t| markdown_with(t, "| Setting"));
    rig.wait_until("the README drawn", |rig| !rig.view(|v, _, _| v.markdown_texts(md)).is_empty());
    rig.shot("2-detail");
    close_dialog(rig);
}

fn nexus_browse_body(rig: &mut Rig) {
    open_online(rig, "Nexus Mods");
    rig.wait_for("Nexus results", |t| {
        find_exact(t, "2 mods").is_some()
            && find_tag_text(t, Tag::Button, "Nexus Lantern").is_some()
            && find_tag_text(t, Tag::Button, "Nexus Compass").is_some()
    });
    rig.shot("1-list");
    open_result(rig, "Nexus Lantern");
    rig.wait_for("the mod's files", |t| dialog_says(t, "Lantern main file"));
    assert!(rig.tree(|t| dialog_says(t, "A lantern from the Nexus fixtures.")));
    rig.shot("2-detail");
    close_dialog(rig);
}

/// The GitHub catalogue's GhMod, its detail open and its README drawn; the README's node.
fn open_gh_readme(rig: &mut Rig) -> u64 {
    open_online(rig, "GitHub");
    open_result(rig, "GhMod");
    rig.wait_for("the catalog README", |t| markdown_with(t, "docs/a.png").is_some());
    let md = rig.find("README", |t| markdown_with(t, "docs/a.png"));
    rig.wait_until("the README drawn", |rig| !rig.view(|v, _, _| v.markdown_texts(md)).is_empty());
    // The dialog's entry animation moves it.
    rig.settle(600);
    md
}

fn github_browse_body(rig: &mut Rig) {
    let md = open_gh_readme(rig);
    assert!(rig.tree(|t| dialog_says(t, "A mod from the GitHub catalog fixtures.")));
    assert!(rig.tree(|t| dialog_says(t, "KaruiTest/GhMod")));
    let texts: Vec<String> = rig.view(|v, _, _| v.markdown_texts(md)).into_iter().map(|(t, _)| t).collect();
    assert!(texts.iter().any(|t| t == "GhMod"), "the README's heading: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("before you start")), "the README's text: {texts:?}");
    rig.shot("1-detail");
    close_dialog(rig);
}

fn github_links_body(rig: &mut Rig) {
    const IMAGE: &str = "https://raw.githubusercontent.com/KaruiTest/GhMod/main/docs/a.png";
    const LINK: &str = "https://github.com/KaruiTest/GhMod/blob/main/docs/guide.md";
    let md = open_gh_readme(rig);
    // What the image loader was asked for (offline: it fails without a connection).
    rig.wait_until("the README's image to be requested", |rig| {
        rig.view(|v, _, _| v.markdown_images(md).first().and_then(|(id, _)| v.image_wanted_key(*id))).is_some()
    });
    let requested = rig.view(|v, _, _| v.markdown_images(md).first().and_then(|(id, _)| v.image_wanted_key(*id))).unwrap();
    assert_eq!(requested.url, IMAGE);

    let link = |rig: &mut Rig| rig.view(|v, _, _| v.markdown_link_points(md)).into_iter().next();
    rig.wait_until("the link drawn", |rig| link(rig).is_some());
    let (_, at) = link(rig).unwrap();
    assert!(on_top(rig, md, at), "the link is not on screen at {at:?}");
    let opened = || karui_electron::blocked_openers();
    assert!(opened().is_empty(), "something was opened before the click: {:?}", opened());
    rig.press(at, MouseButton::Left);
    rig.wait_until("the link to reach the opener", |_| !opened().is_empty());
    assert_eq!(opened().len(), 1, "{:?}", opened());
    assert!(opened()[0].ends_with(&format!(" {LINK}")), "{:?}", opened());
    assert!(rig.ipc_channels().iter().any(|c| c.contains("openExternal")), "{:?}", rig.ipc_channels());
}

// --- blur ---

fn class_has(p: &karui_tree::Props, class: &str) -> bool {
    p.class_name.as_deref().is_some_and(|c| c.split_whitespace().any(|c| c == class))
}

fn modal_blur_body(rig: &mut Rig) {
    let gear = rig.find("Settings button", |t| find_title(t, "Settings"));
    rig.click(gear);
    let backdrop = |t: &Tree| find_where(t, |_, p| class_has(p, "backdrop-blur-[2px]"));
    rig.wait_for("the dialog's backdrop", |t| backdrop(t).is_some());
    let node = rig.find("the backdrop", backdrop);
    rig.wait_until("the backdrop drawn", |rig| rig.bounds(node).is_some());
    rig.settle(300);
    rig.shot("1-backdrop");
    assert_eq!(rig.view(|v, _, _| v.blur_of(node)).0, Some(2.0));
}

fn badge_blur_body(rig: &mut Rig) {
    let badge = rig.find("a favourite's star badge", |t| find_where(t, |_, p| p.title.as_deref() == Some("Favorite")));
    rig.wait_until("the badge drawn", |rig| rig.bounds(badge).is_some_and(|b| b.size.width > px(0.)));
    rig.shot("1-badges");
    // Tailwind 4's `backdrop-blur-sm` is 8px (HML's compiled styles, and what Chromium draws).
    assert_eq!(rig.view(|v, _, _| v.blur_of(badge)).0, Some(8.0));
}

fn cover_blur_body(rig: &mut Rig) {
    rig.open_game();
    let cover = rig.find("the sidebar's blurred cover", |t| find_where(t, |_, p| class_has(p, "blur-2xl")));
    rig.wait_until("the cover drawn", |rig| rig.bounds(cover).is_some_and(|b| b.size.width > px(0.)));
    rig.shot("1-cover");
    assert_eq!(rig.view(|v, _, _| v.blur_of(cover)).1, Some(40.0));
}

// --- share and import ---

fn input_text(rig: &mut Rig, id: u64) -> Option<String> {
    rig.view(|v, _, app| v.input_text(id, app))
}

/// Waits for the button reading `text` and clicks it.
fn press_button(rig: &mut Rig, text: &str) {
    rig.wait_for(&format!("the {text} button"), |t| find_tag_text(t, Tag::Button, text).is_some());
    let button = rig.find(text, |t| find_tag_text(t, Tag::Button, text));
    let at = wait_on_top(rig, text, button);
    rig.press(at, MouseButton::Left);
}

fn share_body(rig: &mut Rig) {
    rig.open_game();
    choose(rig, "Actions for Default", "Share…");
    press_button(rig, "Create code");
    rig.wait_for("the share code", |t| find_text(t, "KARV1").is_some());
    let shown = rig.tree(|t| {
        let head = find_text(t, "KARV1").unwrap();
        deep_text(t, t.parent(head).filter(|_| own_text(t, head) == "-").unwrap_or(head))
    });
    assert!(!shown.trim().is_empty(), "the share code text is empty");
    rig.settle(300);
    rig.shot("1-code");
    assert_eq!(rig.clipboard_text(), None);
    press_button(rig, "Copy");
    rig.wait_until("the code copied", |rig| rig.clipboard_text().is_some());
    assert_eq!(rig.clipboard_text().as_deref(), Some("KARV1-TEST0"));
    press_button(rig, "Done");
    rig.wait_for("the share dialog to close", |t| dialog(t).is_none());

    let import = rig.find("Import", |t| find_title(t, "Import a profile from a share code or file, including r2modman"));
    rig.click(import);
    let field = |t: &Tree| find_placeholder(t, "HML or r2modman code");
    rig.wait_for("the code field", |t| field(t).is_some());
    let code = rig.find("the code field", field);
    rig.wait_until("the code field focused", |rig| rig.focused() == Some(code));
    rig.ctrl("v");
    rig.wait_until("the code pasted", |rig| input_text(rig, code).as_deref() == Some("KARV1-TEST0"));
    press_button(rig, "Open");
    rig.wait_for("the preview", |t| dialog_says(t, "Profile name") && dialog_says(t, "TableMod"));
    let name = rig.find("the profile name field", |t| find_placeholder(t, "Default"));
    rig.wait_until("the profile's name in Import", |rig| input_text(rig, name).as_deref() == Some("Default"));
    rig.settle(300);
    rig.shot("2-preview");
}

// --- context menu ---

/// Right-clicks `at` and picks the edit menu's row `row`; the menu closes.
fn edit_menu(rig: &mut Rig, at: Point<Pixels>, row: &str) {
    rig.press(at, MouseButton::Right);
    rig.wait_for(&format!("the edit menu's {row}"), |t| find_exact(t, row).is_some());
    let item = rig.find(row, |t| find_exact(t, row));
    let on = wait_on_top(rig, row, item);
    rig.press(on, MouseButton::Left);
    rig.wait_for("the edit menu to close", |t| find_exact(t, row).is_none());
    rig.settle(200);
}

fn context_menu_body(rig: &mut Rig) {
    let search = rig.find("game search", |t| find_placeholder(t, "Search games"));
    rig.click(search);
    rig.wait_until("the search box focused", |rig| rig.focused() == Some(search));
    rig.type_text("lethal");
    rig.wait_until("the typed text", |rig| input_text(rig, search).as_deref() == Some("lethal"));
    rig.settle(300);
    let at = rig.centre(search);
    assert_eq!(rig.clipboard_text(), None, "the test clipboard starts empty");

    edit_menu(rig, at, "Select all");
    edit_menu(rig, at, "Cut");
    rig.wait_until("Cut to empty the field", |rig| input_text(rig, search).as_deref() == Some(""));
    assert_eq!(rig.clipboard_text().as_deref(), Some("lethal"), "Cut");

    edit_menu(rig, at, "Paste");
    rig.wait_until("Paste to bring the text back", |rig| input_text(rig, search).as_deref() == Some("lethal"));

    // Copy in a field: something else on the clipboard first, so the copy shows.
    rig.cx.update(|app| app.write_to_clipboard(gpui::ClipboardItem::new_string("other".into())));
    edit_menu(rig, at, "Select all");
    edit_menu(rig, at, "Copy");
    rig.wait_until("Copy from the field", |rig| rig.clipboard_text().as_deref() == Some("lethal"));
    assert_eq!(input_text(rig, search).as_deref(), Some("lethal"), "Copy changed the field");

    // Copy of selected page text: a README paragraph.
    const PARAGRAPH: &str = "A test package for KarUI's interaction scenarios. Its README has a table:";
    rig.open_game();
    let details = rig.find("TableMod's details button", |t| find_title(t, "Details for TableMod"));
    rig.click(details);
    rig.wait_for("the README", |t| markdown_with(t, "| Setting").is_some());
    let md = rig.find("README", |t| markdown_with(t, "| Setting"));
    let paragraph = |rig: &mut Rig| rig.view(|v, _, _| v.markdown_texts(md)).into_iter().find(|(t, _)| t == PARAGRAPH).and_then(|(_, b)| b);
    rig.wait_until("the paragraph drawn", |rig| paragraph(rig).is_some());
    rig.settle(600);
    let b = paragraph(rig).unwrap();
    drag_to(rig, point(b.left(), b.top() + px(4.)), point(b.right() + px(8.), b.bottom() - px(4.)));
    assert_eq!(rig.clipboard_text().as_deref(), Some("lethal"), "selecting copied");
    edit_menu(rig, b.center(), "Copy");
    rig.wait_until("Copy of the selection", |rig| rig.clipboard_text().as_deref() == Some(PARAGRAPH));
}

// --- paint order ---

/// The edit menu of the mod list's filter hangs over the mod rows: its Paste row takes the
/// pointer and the click, and the row under it hears nothing.
fn menu_over_mods_body(rig: &mut Rig) {
    rig.open_game_showing("4 of 4 enabled");
    let manifest = profile_dir(&rig.data).join("hml-profile.json");
    let before = std::fs::read_to_string(&manifest).unwrap();
    let filter = rig.find("the mod filter", |t| find_placeholder(t, "Filter mods"));
    rig.cx.update(|app| app.write_to_clipboard(gpui::ClipboardItem::new_string("Z".into())));
    let at = rig.centre(filter);
    rig.press(at, MouseButton::Right);
    rig.wait_for("the edit menu's Paste", |t| find_exact(t, "Paste").is_some());
    let item = rig.find("Paste", |t| find_exact(t, "Paste"));
    let on = wait_on_top(rig, "Paste", item);
    let rows: Vec<u64> = rig.tree(|t| elements(t).into_iter().filter(|&id| element_of(t, id).is_some_and(|(tag, _)| *tag == Tag::Li)).collect());
    let under = rows.into_iter().find(|&li| rig.bounds(li).is_some_and(|b| b.contains(&on)));
    let under = under.unwrap_or_else(|| panic!("no mod row under Paste at {on:?}"));
    rig.move_to(on);
    let hovered = rig.view(|v, _, _| v.hovered_nodes());
    assert!(!hovered.is_empty(), "Paste's row has a hover style");
    let in_row = rig.tree(|t| hovered.iter().copied().filter(|&id| within(t, id, under)).collect::<Vec<_>>());
    assert!(in_row.is_empty(), "the mod row under the menu is hovered: {in_row:?}");
    rig.shot("1-menu");
    rig.press(on, MouseButton::Left);
    rig.wait_until("Paste to reach the filter", |rig| input_text(rig, filter).as_deref() == Some("Z"));
    rig.settle(300);
    assert!(rig.tree(|t| dialog(t).is_none()), "the click opened the row's details");
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), before, "the click switched a mod");
}

/// The title bar's menus hang over the page: the row under the pointer is hovered, and what the
/// page has there (it has a hover style of its own) is not.
fn title_menu_hover_body(rig: &mut Rig) {
    rig.open_game();
    let menus: [(&str, &[&str]); 2] =
        [("Switch game (Lethal Company)", &["All games…", "Lethal Company"]), ("Switch profile", &["New profile…", "Default"])];
    let mut checked = 0;
    for (trigger, rows) in menus {
        for row_text in rows {
            let summary = rig.find(trigger, |t| find_title(t, trigger));
            rig.click(summary);
            let row = rig.find(row_text, |t| menu_row_holding(t, trigger, row_text));
            let at = wait_on_top(rig, row_text, row);
            rig.key("escape");
            rig.wait_until("the menu to close", |rig| !on_top(rig, row, at));
            // What the page shows there with the menu closed.
            rig.move_to(point(px(0.), px(0.)));
            rig.move_to(at);
            let below = rig.view(|v, _, _| v.hovered_nodes());
            rig.move_to(point(px(0.), px(0.)));
            if below.is_empty() {
                continue;
            }
            let summary = rig.find(trigger, |t| find_title(t, trigger));
            rig.click(summary);
            let at = wait_on_top(rig, row_text, row);
            rig.move_to(at);
            rig.settle(200);
            let hovered = rig.view(|v, _, _| v.hovered_nodes());
            assert!(!hovered.is_empty(), "{row_text}: the menu's row is hovered");
            let header = rig.find("the title bar", |t| ancestor(t, row, |tag, _| *tag == Tag::Header));
            let outside = rig.tree(|t| hovered.iter().copied().filter(|&id| !within(t, id, header)).collect::<Vec<_>>());
            assert!(outside.is_empty(), "{row_text}: hovered under the menu: {outside:?} (closed: {below:?})");
            rig.shot("1-hover");
            checked += 1;
            rig.key("escape");
            rig.wait_until("the menu to close", |rig| !on_top(rig, row, at));
        }
    }
    assert!(checked > 0, "no menu row hangs over anything with a hover style");
}

/// Whether node `id` is `of` or inside it.
fn within(t: &Tree, id: u64, of: u64) -> bool {
    std::iter::successors(Some(id), |&n| t.parent(n)).any(|n| n == of)
}

/// The row of the menu titled `trigger` that holds the text `text` (a row with an icon).
fn menu_row_holding(t: &Tree, trigger: &str, text: &str) -> Option<u64> {
    let details = ancestor(t, find_title(t, trigger)?, |tag, _| *tag == Tag::Details)?;
    let label = elements(t).into_iter().find(|&id| own_text(t, id).trim() == text && within(t, id, details) && ancestor(t, id, |tag, _| *tag == Tag::Summary).is_none())?;
    ancestor(t, label, |tag, _| *tag == Tag::Button)
}

// --- keyboard only ---

fn shift_tab(rig: &mut Rig) {
    rig.keystroke(gpui::Keystroke { modifiers: Modifiers::shift(), key: "tab".into(), key_char: None });
}

fn wait_focus(rig: &mut Rig, what: &str, id: u64) {
    rig.wait_until(&format!("focus on {what}"), |rig| rig.focused() == Some(id));
}

/// Tab (or Shift+Tab) lands on `id`.
fn tab_to(rig: &mut Rig, what: &str, id: u64) {
    rig.key("tab");
    wait_focus(rig, what, id);
}

fn keyboard_dialog_body(rig: &mut Rig) {
    rig.open_game();
    let add = rig.find("Add from GitHub", |t| find_tag_text(t, Tag::Button, "Add from GitHub"));
    rig.click(add);
    rig.wait_for("the GitHub dialog", |t| find_placeholder(t, "https://github.com/owner/repo").is_some());
    rig.settle(600);
    let field = rig.find("the link field", |t| find_placeholder(t, "https://github.com/owner/repo"));
    wait_focus(rig, "the link field (autofocus)", field);
    let checkbox = rig.find("Include prereleases", |t| {
        let d = dialog(t)?;
        descendant(t, d, &|_, p| p.input_type.as_deref() == Some("checkbox"))
    });
    let cancel = rig.find("Cancel", |t| find_tag_text(t, Tag::Button, "Cancel"));
    let close = rig.find("the dialog's Close button", |t| descendant(t, dialog(t)?, &|_, p| p.title.as_deref() == Some("Close")));
    // A modal covers everything but the title bar (HML's `Modal`), so the page behind is never
    // reached: before the dialog's first field come the title bar's controls.
    let in_title_bar = |rig: &mut Rig| {
        rig.focused().is_some_and(|id| rig.tree(|t| ancestor(t, id, |tag, _| *tag == Tag::Header)).is_some())
    };
    shift_tab(rig);
    rig.wait_until("focus back in the title bar", in_title_bar);
    tab_to(rig, "the first field", field);
    tab_to(rig, "the next field", checkbox);
    shift_tab(rig);
    wait_focus(rig, "the first field, going back", field);
    // And forward to the end: the empty link leaves Install disabled.
    tab_to(rig, "the checkbox", checkbox);
    tab_to(rig, "Cancel", cancel);
    tab_to(rig, "Close", close);
    rig.key("tab");
    rig.wait_until("focus to wrap to the title bar", in_title_bar);
    rig.click(field);
    wait_focus(rig, "the link field again", field);

    rig.type_text("https://github.com/KaruiTest/Choices");
    rig.key("enter");
    let radios = |t: &Tree| -> Vec<u64> {
        elements(t).into_iter().filter(|&id| element_of(t, id).is_some_and(|(_, p)| p.input_type.as_deref() == Some("radio"))).collect()
    };
    rig.wait_for("the two files to pick from", |t| radios(t).len() == 2);
    let choice = rig.tree(radios);
    let checked = |rig: &Rig| -> Vec<bool> {
        rig.tree(|t| choice.iter().map(|&id| element_of(t, id).is_some_and(|(_, p)| p.checked)).collect())
    };
    wait_focus(rig, "the first radio", choice[0]);
    assert_eq!(checked(rig), [false, false]);
    rig.shot("1-choices");
    rig.key("down");
    wait_focus(rig, "the second radio", choice[1]);
    rig.wait_until("the second radio checked", |rig| checked(rig) == [false, true]);
    rig.key("up");
    wait_focus(rig, "the first radio again", choice[0]);
    rig.wait_until("the first radio checked", |rig| checked(rig) == [true, false]);
    // The group is one Tab stop.
    let cancel = rig.find("Cancel", |t| find_tag_text(t, Tag::Button, "Cancel"));
    tab_to(rig, "Cancel, past the radios", cancel);
    shift_tab(rig);
    wait_focus(rig, "the checked radio", choice[0]);
    rig.shot("2-radios");
    rig.key("escape");
    rig.wait_for("Escape to close the dialog", |t| dialog(t).is_none());
}

fn install_from_file_body(rig: &mut Rig) {
    rig.open_game();
    let zip = rig.data.join("drop").join("DropMod.zip");
    rig.picker.answer(FakeAnswer::Paths(vec![zip]));
    let button = rig.find("Install from file button", |t| find_exact(t, "Install from file"));
    rig.click(button);
    rig.wait_for("DropMod in the list", |t| find_exact(t, "DropMod").is_some() && find_text(t, "2 of 2 enabled").is_some());
    let data = rig.data.clone();
    rig.wait_until("main to record DropMod", |_| profile_manifest(&data)["mods"].as_array().is_some_and(|m| m.len() == 2));
    assert!(rig.tree(|t| find_exact(t, "Local file").is_some()), "no Local file badge");
    let seen = rig.picker.seen();
    assert!(
        matches!(seen.as_slice(), [DialogRequest::Open { options, .. }] if options.files && !options.directories),
        "one open dialog for files: {seen:?}"
    );
    rig.shot("1-installed");
}
