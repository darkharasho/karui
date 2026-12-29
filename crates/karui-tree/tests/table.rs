use std::sync::Arc;

use karui_tree::{Background, Decl, Len, Overflow, Rgba, ScrollbarStyle, StyleTable};

const RAISED: [f32; 4] = [0.1, 0.1, 0.12, 1.0];
const LINE: [f32; 4] = [0.2, 0.2, 0.25, 1.0];

fn table() -> StyleTable {
    let json = r#"{
      "classes": {
        "px-3": {"variant":"base","order":10,"decl":{"paddingLeft":{"px":12},"paddingRight":{"px":12}}},
        "pl-0": {"variant":"base","order":20,"decl":{"paddingLeft":{"px":0}}},
        "flex": {"variant":"base","order":1,"decl":{"display":"flex"}},
        "group": {"variant":"base","order":0,"decl":{},"group":true},
        "bg-raised": {"variant":"base","order":30,"decl":{"background":{"color":[0.1,0.1,0.12,1.0]}}},
        "hover:bg-line": {"variant":"hover","order":31,"decl":{"background":{"color":[0.2,0.2,0.25,1.0]}}},
        "group-hover:opacity-100": {"variant":"group-hover","order":32,"decl":{"opacity":1.0}}
      },
      "root": {"fontSize": 14.0}
    }"#;
    StyleTable::from_json(json).unwrap()
}

#[test]
fn order_beats_class_order() {
    let mut t = table();
    let r = t.resolve("pl-0 px-3");
    assert_eq!(r.base.padding_left, Some(Len::Px(0.0)));
    assert_eq!(r.base.padding_right, Some(Len::Px(12.0)));
}

#[test]
fn variants_split() {
    let mut t = table();
    let r = t.resolve("bg-raised hover:bg-line group-hover:opacity-100");
    assert_eq!(r.base.background, Some(Background::Color(Rgba(RAISED).into())));
    assert_eq!(r.hover.as_ref().unwrap().background, Some(Background::Color(Rgba(LINE).into())));
    assert_eq!(r.group_hover.as_ref().unwrap().opacity, Some(1.0));
    assert!(r.focus.is_none() && r.active.is_none());
}

#[test]
fn group_flag() {
    let mut t = table();
    assert!(t.resolve("group flex").is_group);
    assert!(!t.resolve("flex").is_group);
}

#[test]
fn unknown_class_is_ignored_once() {
    let mut t = table();
    let r = t.resolve("flex nope");
    assert_eq!(r.base.display, Some(karui_tree::Display::Flex));
    assert_eq!(t.take_unknown(), vec!["nope".to_string()]);
    assert!(t.take_unknown().is_empty());
    t.resolve("nope flex"); // a different string, same unknown class
    assert!(t.take_unknown().is_empty());
}

#[test]
fn resolve_is_cached() {
    let mut t = table();
    let a = t.resolve("flex px-3");
    let b = t.resolve("flex px-3");
    assert!(Arc::ptr_eq(&a, &b));
}

#[test]
fn root_decl_and_default() {
    assert_eq!(table().root().font_size, Some(14.0));
    let t = StyleTable::from_json(r#"{"classes":{}}"#).unwrap();
    assert_eq!(t.root(), &Decl::default());
}

#[test]
fn bad_table_is_an_error() {
    assert!(StyleTable::from_json(r#"{"classes":{"x":{"variant":"nope","order":1,"decl":{}}}}"#).is_err());
    assert!(StyleTable::from_json(r#"{"classes":{"x":{"variant":"base","order":1,"decl":{"wat":1}}}}"#).is_err());
}

#[test]
fn decl_json_contract() {
    let j = r##"{"display":"grid","gridCols":{"autoFill":{"minPx":150}},"background":{"color":[0,0,0,1]},
      "backgroundImage":[{"angle":90,"space":"srgb","stops":[{"color":[0,0,0,1],"at":0},{"color":{"var":"--color-ink","fallback":"#0f191dff","alpha":0.65},"at":45},{"color":[0,0,0,0],"at":90}]},
        {"angle":180,"space":"oklab","stops":"tw"}],
      "gradientFrom":{"mix":[{"var":"--color-ember","fallback":"#ff9a3cff"},[1,1,1,1],82],"space":"oklab"},
      "cursor":"notAllowed","appRegion":"noDrag","alignItems":"between","width":"auto","height":{"pct":50},"shadow":[{"x":0,"y":1,"blur":2,"spread":0,"color":[0,0,0,0.5]}],
      "translateYPct":-50,"fontFamily":["Inter"],"textAlign":"center","flexDirection":"column","overflowX":"scroll","borderTopWidth":1,
      "backdropBlur":8,"blur":40}"##;
    let d: Decl = serde_json::from_str(j).unwrap();
    assert_eq!(d.grid_cols, Some(karui_tree::GridCols::AutoFill { min_px: 150.0 }));
    assert_eq!(d.width, Some(Len::Auto));
    assert_eq!(d.cursor, Some(karui_tree::Cursor::NotAllowed));
    assert_eq!((d.backdrop_blur, d.blur), (Some(8.0), Some(40.0)));
    let back: Decl = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(d, back);
    assert!(serde_json::from_str::<Decl>(r#"{"nope":1}"#).is_err());
}

#[test]
fn hml_grid_table_parses() {
    // Compiled by packages/vite-plugin (scripts/dump.mjs) from HML's grid-screen classes.
    let json = include_str!("fixtures/hml-grid.json");
    let mut t = StyleTable::from_json(json).expect("the JS compiler's output loads as a StyleTable");
    let r = t.resolve("grid size-full place-items-center");
    assert_eq!(r.base.display, Some(karui_tree::Display::Grid));
    assert_eq!(r.base.width, Some(Len::Pct(100.0)));
    assert_eq!(r.base.height, Some(Len::Pct(100.0)));
    assert_eq!(r.base.align_items, Some(karui_tree::Align::Center));
    assert!(t.take_unknown().is_empty());
    assert!(t.root().font_size.is_some());
    assert_eq!(t.root().font_size, Some(14.0));
}

fn state_table() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
        "w-1":{"variant":"base","order":1,"decl":{"width":{"px":1}}},
        "peer":{"variant":"base","order":0,"decl":{},"peer":true},
        "last:w-2":{"variant":"last","order":5,"decl":{"width":{"px":2}}},
        "last:h-2":{"variant":"last","order":6,"decl":{"height":{"px":2}}},
        "disabled:w-3":{"variant":"disabled","order":7,"decl":{"width":{"px":3}}},
        "max-[1000px]:w-4":{"variant":"max-w:1000","order":8,"decl":{"width":{"px":4}}},
        "md:w-5":{"variant":"min-w:768","order":9,"decl":{"width":{"px":5}}},
        "not-last:w-6":{"variant":"not-last","order":10,"decl":{"width":{"px":6}}},
        "root:w-7":{"variant":"root-attr:data-game-colors","order":11,"decl":{"width":{"px":7}}}
      },"root":{}}"#,
    )
    .unwrap()
}

#[test]
fn state_variants_keep_table_order() {
    use karui_tree::{NodeState, PageState, VariantKey};
    let mut t = state_table();
    let r = t.resolve("disabled:w-3 last:h-2 w-1 last:w-2");
    // One `last` entry (two classes in a row merged), then `disabled`.
    let keys: Vec<&VariantKey> = r.variants.iter().map(|(k, _)| k).collect();
    assert_eq!(keys, [&VariantKey::Last, &VariantKey::Disabled]);
    let attrs = std::collections::BTreeMap::new();
    let page = PageState { width: 1200.0, root_attrs: &attrs };
    let mut s = NodeState::default();
    assert_eq!(r.decl_for(s, &page).width, Some(Len::Px(1.0)));
    s.set(NodeState::LAST, true);
    assert_eq!(r.decl_for(s, &page).width, Some(Len::Px(2.0)));
    assert_eq!(r.decl_for(s, &page).height, Some(Len::Px(2.0)));
    s.set(NodeState::DISABLED, true);
    assert_eq!(r.decl_for(s, &page).width, Some(Len::Px(3.0)), "the later class wins");
    assert_eq!(r.node_states(), NodeState::LAST.union(NodeState::DISABLED));
}

#[test]
fn page_variants_follow_width_and_root_attributes() {
    use karui_tree::{NodeState, PageState};
    let mut t = state_table();
    let mut attrs = std::collections::BTreeMap::new();
    let w = |t: &mut StyleTable, class: &str, width: f32, attrs: &std::collections::BTreeMap<String, String>| {
        t.resolve(class).decl_for(NodeState::default(), &PageState { width, root_attrs: attrs }).width
    };
    assert_eq!(w(&mut t, "w-1 max-[1000px]:w-4", 999.0, &attrs), Some(Len::Px(4.0)));
    assert_eq!(w(&mut t, "w-1 max-[1000px]:w-4", 1000.0, &attrs), Some(Len::Px(1.0)));
    assert_eq!(w(&mut t, "w-1 md:w-5", 768.0, &attrs), Some(Len::Px(5.0)));
    assert_eq!(w(&mut t, "w-1 md:w-5", 767.0, &attrs), Some(Len::Px(1.0)));
    assert_eq!(w(&mut t, "w-1 not-last:w-6", 767.0, &attrs), Some(Len::Px(6.0)));
    assert_eq!(w(&mut t, "w-1 root:w-7", 767.0, &attrs), Some(Len::Px(1.0)));
    attrs.insert("data-game-colors".into(), String::new());
    assert_eq!(w(&mut t, "w-1 root:w-7", 767.0, &attrs), Some(Len::Px(7.0)));
    assert!(t.resolve("peer").is_peer);
}

#[test]
fn unknown_variant_is_a_table_error() {
    let bad = r#"{"classes":{"x":{"variant":"print","order":1,"decl":{}}},"root":{}}"#;
    assert!(StyleTable::from_json(bad).is_err());
    let bad = r#"{"classes":{"x":{"variant":"root-attr:class","order":1,"decl":{}}},"root":{}}"#;
    assert!(StyleTable::from_json(bad).is_err());
}

// Task 6: the per-node resolve cache, CSS order across GPUI-state slots, the page-wide
// `:focus-visible` rule and the new `Decl` fields.

fn cascade_table() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
        "w-1":{"variant":"base","order":1,"decl":{"width":{"px":1}}},
        "outline-none":{"variant":"base","order":2,"decl":{"outlineStyle":"none"}},
        "focus:outline-none":{"variant":"focus","order":20,"decl":{"outlineStyle":"none"}},
        "hover:bg-raised":{"variant":"hover","order":30,"decl":{"background":{"color":[0.1,0.1,0.12,1.0]},"opacity":0.5}},
        "has-[:checked]:bg-ember/[0.07]":{"variant":"has-checked","order":40,"decl":{"background":{"color":[1.0,0.6,0.24,0.07]}}},
        "md:w-5":{"variant":"min-w:768","order":50,"decl":{"width":{"px":5}}},
        "root:w-7":{"variant":"root-attr:data-game-colors","order":51,"decl":{"width":{"px":7}}}
      },"root":{},
      "focusVisible":{"outlineWidth":2,"outlineStyle":"solid","outlineColor":[1,0.6,0.24,1],"outlineOffset":2}}"#,
    )
    .unwrap()
}

#[test]
fn resolve_cache_hits_for_same_class_string() {
    use karui_tree::{NodeState, PageState};
    let mut t = cascade_table();
    let attrs = std::collections::BTreeMap::new();
    let page = PageState { width: 1200.0, root_attrs: &attrs };
    let a = t.computed("w-1 md:w-5", NodeState::default(), &page);
    let b = t.computed("w-1 md:w-5", NodeState::default(), &page);
    assert!(Arc::ptr_eq(&a, &b), "the same class string and states reuse one computed style");
    // A state no variant of the string tests does not make a new entry.
    let c = t.computed("w-1 md:w-5", NodeState::LAST, &page);
    assert!(Arc::ptr_eq(&a, &c));
    assert_eq!(a.decl.width, Some(Len::Px(5.0)));
}

#[test]
fn resolve_cache_rekeys_on_resize() {
    use karui_tree::{NodeState, PageState};
    let mut t = cascade_table();
    let mut attrs = std::collections::BTreeMap::new();
    let wide = t.computed("w-1 md:w-5 root:w-7", NodeState::default(), &PageState { width: 1200.0, root_attrs: &attrs });
    assert_eq!(wide.decl.width, Some(Len::Px(5.0)));
    let narrow = t.computed("w-1 md:w-5 root:w-7", NodeState::default(), &PageState { width: 700.0, root_attrs: &attrs });
    assert_eq!(narrow.decl.width, Some(Len::Px(1.0)), "the window shrank past md:");
    let again = t.computed("w-1 md:w-5 root:w-7", NodeState::default(), &PageState { width: 1200.0, root_attrs: &attrs });
    assert!(Arc::ptr_eq(&wide, &again));
    attrs.insert("data-game-colors".into(), String::new());
    let attr = t.computed("w-1 md:w-5 root:w-7", NodeState::default(), &PageState { width: 1200.0, root_attrs: &attrs });
    assert_eq!(attr.decl.width, Some(Len::Px(7.0)), "a root attribute change re-resolves");
}

#[test]
fn later_state_variant_beats_earlier_hover() {
    use karui_tree::{NodeState, PageState};
    let mut t = cascade_table();
    let attrs = std::collections::BTreeMap::new();
    let page = PageState { width: 1200.0, root_attrs: &attrs };
    let class = "hover:bg-raised has-[:checked]:bg-ember/[0.07]";
    let plain = t.computed(class, NodeState::default(), &page);
    assert_eq!(plain.hover.as_ref().unwrap().background, Some(Background::Color(Rgba([0.1, 0.1, 0.12, 1.0]).into())));
    let checked = t.computed(class, NodeState::HAS_CHECKED, &page);
    let hover = checked.hover.as_ref().expect("the opacity still hovers");
    assert_eq!(hover.background, None, "has-[:checked]: sorts after hover:, so its tint stays on hover");
    assert_eq!(hover.opacity, Some(0.5));
    assert_eq!(checked.decl.background, Some(Background::Color(Rgba([1.0, 0.6, 0.24, 0.07]).into())));
}

#[test]
fn page_focus_visible_rule_sits_under_utilities() {
    use karui_tree::{NodeState, OutlineStyle, PageState};
    let mut t = cascade_table();
    let attrs = std::collections::BTreeMap::new();
    let page = PageState { width: 1200.0, root_attrs: &attrs };
    let bare = t.computed("", NodeState::default(), &page);
    let fv = bare.focus_visible.as_ref().expect("every focusable node gets the page rule");
    assert_eq!((fv.outline_width, fv.outline_style, fv.outline_offset), (Some(2.0), Some(OutlineStyle::Solid), Some(2.0)));
    // A utility, in any variant that applies while focused, beats the base-layer rule.
    let none = t.computed("outline-none", NodeState::default(), &page);
    assert_eq!(none.focus_visible.as_ref().and_then(|d| d.outline_style), None);
    assert_eq!(none.decl.outline_style, Some(OutlineStyle::None));
    let focus_none = t.computed("focus:outline-none", NodeState::default(), &page);
    assert_eq!(focus_none.focus_visible.as_ref().unwrap().outline_style, Some(OutlineStyle::None));
}

#[test]
fn task6_decl_fields_round_trip() {
    let j = r#"{"flexBasis":{"pct":0},"fontVariantNumeric":"tabular-nums","textTransform":"uppercase","whiteSpace":"pre-wrap",
      "width":"fit","height":{"vh":50},"maxWidth":{"calc":[{"px":-32},{"vw":100}]},"objectPosition":[50,35],"aspectRatio":0.75,
      "outlineWidth":2,"outlineColor":[1,0,0,1],"outlineOffset":2,"outlineStyle":"solid","divideY":1,"divideColor":[0,0,0,1],
      "borderStyle":"dashed","alignItems":"baseline","gridRow":1,"gridColumn":1,"overflowWrap":"anywhere","listStyle":"disc",
      "accentColor":[1,0.6,0.24,1],"selectAll":true}"#;
    let d: Decl = serde_json::from_str(j).unwrap();
    assert_eq!(d.width, Some(Len::Fit));
    assert_eq!(d.height, Some(Len::Vh(50.0)));
    assert_eq!(d.max_width, Some(Len::Calc(karui_tree::CalcLen { px: -32.0, vw: 100.0, ..Default::default() })));
    assert_eq!(d.accent_color, Some(Rgba([1.0, 0.6, 0.24, 1.0]).into()));
    assert_eq!(d.select_all, Some(true));
    let back: Decl = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(d, back);
}

#[test]
fn colour_forms_resolve_against_page_variables() {
    use karui_tree::{Color, Vars};
    let ember: Color = serde_json::from_str(r##"{"var":"--color-ember","fallback":"#ff9a3cff"}"##).unwrap();
    let faded: Color = serde_json::from_str(r##"{"var":"--color-ember","fallback":"#ff9a3cff","alpha":0.3}"##).unwrap();
    let hover: Color = serde_json::from_str(r##"{"mix":[{"var":"--color-ember","fallback":"#ff9a3cff"},[1,1,1,1],50],"space":"srgb"}"##).unwrap();
    let plain: Color = serde_json::from_str("[0.1,0.2,0.3,1]").unwrap();
    let mut vars = Vars::new();
    let near = |c: Rgba, want: [f32; 4]| {
        assert!(c.0.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.002), "{c:?} != {want:?}");
    };
    near(ember.resolve(&vars), [1.0, 0.6039, 0.2353, 1.0]);
    near(faded.resolve(&vars), [1.0, 0.6039, 0.2353, 0.3]);
    near(plain.resolve(&vars), [0.1, 0.2, 0.3, 1.0]);
    vars.insert("--color-ember".into(), Rgba([0.0, 1.0, 0.0, 1.0]));
    near(ember.resolve(&vars), [0.0, 1.0, 0.0, 1.0]);
    near(faded.resolve(&vars), [0.0, 1.0, 0.0, 0.3]);
    near(hover.resolve(&vars), [0.5, 1.0, 0.5, 1.0]);
    assert!(serde_json::from_str::<Color>(r#"{"var":"--x"}"#).is_err(), "a var form needs its fallback");
    assert!(serde_json::from_str::<Color>(r#"{"var":"--x","fallback":"red"}"#).is_err(), "the fallback is #rrggbbaa");
}

#[test]
fn css_colour_values_parse() {
    use karui_tree::parse_css_color;
    let near = |s: &str, want: [f32; 4]| {
        let c = parse_css_color(s).unwrap_or_else(|| panic!("{s} did not parse"));
        assert!(c.0.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.003), "{s}: {c:?} != {want:?}");
    };
    near("#ff9a3c", [1.0, 0.6039, 0.2353, 1.0]);
    near("#f00", [1.0, 0.0, 0.0, 1.0]);
    near("#ff000080", [1.0, 0.0, 0.0, 0.502]);
    near("rgb(255 0 0 / 50%)", [1.0, 0.0, 0.0, 0.5]);
    near("rgba(0, 255, 0, 0.25)", [0.0, 1.0, 0.0, 0.25]);
    near("transparent", [0.0, 0.0, 0.0, 0.0]);
    near("color-mix(in srgb, #ff0000 25%, #0000ff)", [0.25, 0.0, 0.75, 1.0]);
    near("color-mix(in srgb, #ff0000 40%, transparent)", [1.0, 0.0, 0.0, 0.4]);
    // oklab mixes (HML's accentVars): the same numbers as the vite plugin's mixColors.
    near("color-mix(in oklab, #ff9a3c 80%, black)", [0.7432, 0.4435, 0.1646, 1.0]);
    near("color-mix(in oklab, #ff9a3c 82%, white)", [1.0, 0.6798, 0.4072, 1.0]);
    near("oklch(63.7% 0.237 25.331)", [0.9827, 0.1718, 0.2131, 1.0]);
    assert!(parse_css_color("nonsense").is_none());
    assert!(parse_css_color("color-mix(in hsl, red, blue)").is_none());
}

#[test]
fn transition_merges_part_by_part() {
    let mut t = StyleTable::from_json(
        r#"{"classes":{
            "transition-[width]":{"variant":"base","order":1,"decl":{"transition":{"props":["width"],"ms":150,"ease":"ease-in-out"}}},
            "duration-300":{"variant":"base","order":2,"decl":{"transition":{"ms":300}}},
            "animate-spin":{"variant":"base","order":3,"decl":{"animation":{"name":"spin","ms":1000,"iterations":"infinite","ease":"linear"}}}
        },"keyframes":{"spin":[{"at":1,"rotate":360}]}}"#,
    )
    .unwrap();
    let r = t.resolve("duration-300 transition-[width] animate-spin");
    let tr = r.base.transition.clone().expect("a transition");
    assert_eq!(tr.props, Some(vec![karui_tree::TransitionProp::Width]));
    assert_eq!((tr.ms, tr.ease), (Some(300), Some(karui_tree::Ease::EaseInOut)));
    assert!(tr.covers(karui_tree::TransitionProp::Width) && !tr.covers(karui_tree::TransitionProp::Opacity));
    let anim = r.base.animation.clone().expect("an animation");
    assert_eq!(anim.iterations, karui_tree::Iterations::INFINITE);
    assert_eq!(t.keyframes("spin").unwrap()[0].rotate, Some(360.0));
    assert!(t.keyframes("pulse").is_none());
}

#[test]
fn width_band_changes_only_where_a_width_variant_flips() {
    // Breakpoints 768 (`min-w`) and 1000 (`max-w`): a band per side of each.
    let t = state_table();
    assert_eq!(t.width_band(700.0), t.width_band(767.9));
    assert_ne!(t.width_band(767.9), t.width_band(768.0), "min-w:768 matches from 768");
    assert_eq!(t.width_band(768.0), t.width_band(999.9));
    assert_ne!(t.width_band(999.9), t.width_band(1000.0), "max-w:1000 stops matching at 1000");
    assert_eq!(t.width_band(1000.0), t.width_band(1920.0));
}

#[test]
fn auto_and_scroll_both_scroll() {
    let decl: Decl = serde_json::from_str(r#"{"overflowX":"auto","overflowY":"scroll"}"#).unwrap();
    assert_eq!((decl.overflow_x, decl.overflow_y), (Some(Overflow::Auto), Some(Overflow::Scroll)));
    assert!(Overflow::Auto.scrolls() && Overflow::Scroll.scrolls());
    assert!(!Overflow::Hidden.scrolls() && !Overflow::Visible.scrolls());
}

fn default_scrollbar() -> ScrollbarStyle {
    let grey = Rgba([128.0 / 255.0; 4]);
    let thumb = Decl { background: Some(Background::Color(grey.into())), radius: Some(999.0), ..Decl::default() };
    ScrollbarStyle { width: 10.0, height: 10.0, thumb, thumb_inset: 3.0 }
}

fn scrollbar_of(json: &str) -> ScrollbarStyle {
    StyleTable::from_json(&format!(r#"{{"classes":{{}},"scrollbar":{json}}}"#)).unwrap().scrollbar().clone()
}

#[test]
fn scrollbar_default_without_rules() {
    assert_eq!(table().scrollbar(), &default_scrollbar());
}

#[test]
fn scrollbar_from_the_table() {
    let got = scrollbar_of(r#"{"width":12,"height":8,"thumbInset":2,"thumb":{"background":{"color":[0.2,0.2,0.25,1.0]},"borderRadius":4}}"#);
    let thumb = Decl { background: Some(Background::Color(Rgba(LINE).into())), radius: Some(4.0), ..Decl::default() };
    assert_eq!(got, ScrollbarStyle { width: 12.0, height: 8.0, thumb, thumb_inset: 2.0 });
}

#[test]
fn scrollbar_fields_left_out_are_the_defaults() {
    assert_eq!(scrollbar_of(r#"{"width":10}"#), default_scrollbar());
}

/// The default inset leaves at least 4 px of thumb, where the bar has them.
#[test]
fn scrollbar_default_inset_fits_a_narrow_bar() {
    assert_eq!(scrollbar_of(r#"{"width":6}"#), ScrollbarStyle { width: 6.0, thumb_inset: 1.0, ..default_scrollbar() });
    assert_eq!(scrollbar_of(r#"{"height":6}"#), ScrollbarStyle { height: 6.0, thumb_inset: 1.0, ..default_scrollbar() });
    assert_eq!(scrollbar_of(r#"{"width":3}"#), ScrollbarStyle { width: 3.0, thumb_inset: 0.0, ..default_scrollbar() });
    assert_eq!(scrollbar_of(r#"{"width":6,"thumbInset":3}"#).thumb_inset, 3.0);
}

#[test]
fn scrollbar_thumb_keeps_the_default_of_what_it_lacks() {
    let default = default_scrollbar().thumb;
    let got = scrollbar_of(r#"{"thumb":{"borderRadius":4}}"#).thumb;
    assert_eq!(got, Decl { radius: Some(4.0), ..default.clone() });
    let got = scrollbar_of(r#"{"thumb":{"background":{"color":[0.2,0.2,0.25,1.0]}}}"#).thumb;
    assert_eq!(got, Decl { background: Some(Background::Color(Rgba(LINE).into())), ..default });
}
