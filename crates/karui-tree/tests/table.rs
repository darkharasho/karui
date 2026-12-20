use std::sync::Arc;

use karui_tree::{Background, Decl, Len, Rgba, StyleTable};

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
    assert_eq!(r.base.background, Some(Background::Color(Rgba(RAISED))));
    assert_eq!(r.hover.as_ref().unwrap().background, Some(Background::Color(Rgba(LINE))));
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
    let j = r#"{"display":"grid","gridCols":{"autoFill":{"minPx":150}},"background":{"linear":{"angle":90,"from":[0,0,0,1],"to":[1,1,1,1]}},
      "cursor":"notAllowed","appRegion":"noDrag","alignItems":"between","width":"auto","height":{"pct":50},"shadow":[{"x":0,"y":1,"blur":2,"spread":0,"color":[0,0,0,0.5]}],
      "translateYPct":-50,"fontFamily":["Inter"],"textAlign":"center","flexDirection":"column","overflowX":"scroll","borderTopWidth":1}"#;
    let d: Decl = serde_json::from_str(j).unwrap();
    assert_eq!(d.grid_cols, Some(karui_tree::GridCols::AutoFill { min_px: 150.0 }));
    assert_eq!(d.width, Some(Len::Auto));
    assert_eq!(d.cursor, Some(karui_tree::Cursor::NotAllowed));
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
