//! Whole-app interaction scenarios: HML's real main process and renderer on the real `Host`, on
//! GPUI's `HeadlessAppContext` (no window on any desktop), driven with `PlatformInput` and checked
//! on the page's tree, focus, drawn colours and (where a headless renderer exists) screenshots.
//!
//! The rig is in `hml_rig`. They need the staged HML (`node scripts/stage-hml.mjs`); without it they print `SKIPPED` (and
//! fail under `KARUI_REQUIRE_STAGE=1`). Each scenario runs in a child process of this test binary
//! with its own profile, `XDG_CONFIG_HOME`/`APPDATA`, and an app folder whose `fetch` is answered
//! from fixtures (tests/fixtures/hml-interact), so nothing touches the network or the user's data.
//! At most `KARUI_INTERACT_JOBS` (default 2) children run at once. Screenshots go to
//! `KARUI_INTERACT_DIR` (default target/hml-interact/<scenario>).

mod hml_rig;

use std::path::Path;
use std::sync::LazyLock;

use gpui::{ExternalPaths, FileDropEvent, MouseButton, PlatformInput, point, px};
use karui_host::images::{KEEP_MARGIN, LAZY_MARGIN};
use karui_tree::{Tag, Tree};

use hml_rig::*;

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
    "settings_say_karui_beta_and_offer_no_nexus_window",
];

static SUITE: LazyLock<Outcomes> = LazyLock::new(|| Outcomes::new(SCENARIOS));

fn scenario(name: &'static str) {
    SUITE.scenario(name);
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

#[test]
fn settings_say_karui_beta_and_offer_no_nexus_window() {
    scenario("settings_say_karui_beta_and_offer_no_nexus_window");
}

#[test]
fn zero_js_errors_across_all_scenarios() {
    SUITE.zero_js_errors();
}

/// Runs the scenario named by `KARUI_INTERACT_CHILD`; does nothing in a normal test run.
#[test]
fn scenario_child() {
    hml_rig::child(
        |_, _| {},
        |rig, name| match name {
            "open_settings_modal_and_escape_closes" => open_settings_modal_and_escape_closes_body(rig),
            "escape_closes_context_menu_then_dialog" => escape_closes_context_menu_then_dialog_body(rig),
            "ctrl_f_focuses_game_search_and_filters_grid" => ctrl_f_body(rig),
            "toggle_mod_checkbox_round_trips_ipc" => toggle_body(rig),
            "open_package_readme_renders_markdown_table" => readme_body(rig),
            "log_viewer_follows_tail_until_scrolled_up" => log_body(rig),
            "config_editor_ctrl_s_saves" => config_body(rig),
            "drop_zip_on_mod_list_starts_install" => drop_body(rig),
            "accent_colour_change_restyles_live" => accent_body(rig),
            "title_bar_menus_open_over_the_page" => title_menus_body(rig),
            "thunderstore_toolbar_fits_one_row" => toolbar_body(rig),
            "settings_say_karui_beta_and_offer_no_nexus_window" => beta_settings_body(rig),
            other => panic!("no scenario {other}"),
        },
    );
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

/// What HML's Settings show differently on KarUI (HML's `engineView.ts`): the version line names the
/// beta, and the Nexus section has no switch for where download pages open.
fn beta_settings_body(rig: &mut Rig) {
    let gear = rig.find("Settings button", |t| find_title(t, "Settings"));
    rig.click(gear);
    let version_of = |t: &Tree| elements(t).into_iter().map(|id| (id, own_text(t, id))).find(|(_, text)| text.starts_with("HML v"));
    // The status of the download links comes last in the Nexus section.
    rig.wait_for("the Settings dialog, filled in", |t| {
        version_of(t).is_some() && find_exact(t, "Nexus download links").is_some() && find_text(t, "Checking…").is_none()
    });
    rig.settle(600);

    let (version, text) = rig.tree(version_of).unwrap();
    assert!(text.ends_with("KarUI beta"), "the version line: {text:?}");
    for part in ["Nexus Mods", "Nexus download links", "Use HML for Nexus downloads"] {
        assert!(rig.tree(|t| find_exact(t, part).is_some()), "no {part:?} in the Nexus section");
    }
    let key = rig.find("the Nexus API key field", |t| find_placeholder(t, "Nexus Mods API key"));
    assert!(rig.tree(|t| find_text(t, "Download pages in my browser").is_none()), "the switch for HML's Nexus window is there");

    let links = rig.find("the download links", |t| find_exact(t, "Use HML for Nexus downloads"));
    rig.scroll_into_view(key);
    rig.scroll_into_view(links);
    rig.shot("1-nexus");
    rig.scroll_into_view(version);
    rig.shot("2-version");
}
