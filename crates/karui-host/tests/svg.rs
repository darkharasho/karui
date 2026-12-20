//! Inline SVG markup rebuilt from the tree.

use karui_host::svg::{svg_fingerprint, svg_markup};
use karui_tree::{Tree, decode_batch};

fn tree(batch: &str) -> Tree {
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    tree
}

#[test]
fn rebuilds_icon_markup() {
    let tree = tree(
        r#"[["c",3,"svg",{"viewBox":"0 0 16 16","fill":"none"}],
            ["c",4,"path",{"d":"M1 1L15 15","stroke":"currentColor","strokeWidth":"1.5","strokeLinecap":"round"}],
            ["a",3,4],["a",0,3]]"#,
    );
    let (markup, monochrome) = svg_markup(&tree, 3);
    assert!(markup.contains(r#"viewBox="0 0 16 16""#), "{markup}");
    assert!(markup.contains(r#"d="M1 1L15 15""#), "{markup}");
    assert!(
        markup.contains(r#"stroke-width="1.5""#) && markup.contains(r#"stroke-linecap="round""#),
        "{markup}"
    );
    assert!(
        markup.contains("xmlns=") && markup.ends_with("</svg>"),
        "{markup}"
    );
    assert!(monochrome);
}

#[test]
fn logo_is_not_monochrome() {
    let tree = tree(
        r##"[["c",3,"svg",{"viewBox":"0 0 1024 1024"}],
            ["c",4,"circle",{"cx":"512","cy":"512","r":"500","fill":"#ff9a3c"}],
            ["a",3,4],["a",0,3]]"##,
    );
    let (markup, monochrome) = svg_markup(&tree, 3);
    assert!(markup.contains(r##"fill="#ff9a3c""##), "{markup}");
    assert!(!monochrome);
}

#[test]
fn fingerprint_follows_the_subtree_props() {
    let mut t = tree(
        r#"[["c",3,"svg",{"viewBox":"0 0 10 10"}],["c",4,"path",{"d":"M0 0"}],["a",3,4],["a",0,3]]"#,
    );
    let before = svg_fingerprint(&t, 3);
    assert_eq!(before, svg_fingerprint(&t, 3));
    t.apply(decode_batch(r#"[["p",4,{"d":"M1 1"},[]]]"#).unwrap())
        .unwrap();
    assert_ne!(before, svg_fingerprint(&t, 3));
}
