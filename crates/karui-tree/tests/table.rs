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
