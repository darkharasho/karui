use karui_tree::{BODY, Len, NodeKind, ROOT, Tag, Tree, decode_batch};

fn apply(t: &mut Tree, json: &str) -> karui_tree::Applied {
    t.apply(decode_batch(json).expect("decode")).expect("apply")
}

fn apply_err(t: &mut Tree, json: &str) -> karui_tree::TreeError {
    t.apply(decode_batch(json).expect("decode")).expect_err("batch should fail")
}

fn props(t: &Tree, id: u64) -> &karui_tree::Props {
    match &t.node(id).expect("node").kind {
        NodeKind::Element { props, .. } => props,
        NodeKind::Text(_) => panic!("text node"),
    }
}

fn text(t: &Tree, id: u64) -> &str {
    match &t.node(id).expect("node").kind {
        NodeKind::Text(s) => s,
        NodeKind::Element { .. } => panic!("element"),
    }
}

/// The exact batch from react-dom's `first_render_is_one_batch`.
const FIRST_RENDER: &str = r#"[["c",4,"div",{"className":"flex"}],["c",3,"span",{}],["t",2,"hi"],["a",3,2],["a",4,3],["a",0,4]]"#;

#[test]
fn applies_create_append() {
    let mut t = Tree::new();
    apply(&mut t, FIRST_RENDER);
    assert_eq!(t.children(ROOT), &[4]);
    assert_eq!(t.children(4), &[3]);
    assert_eq!(t.children(3), &[2]);
    assert_eq!(t.parent(2), Some(3));
    assert_eq!(t.parent(4), Some(ROOT));
    assert!(matches!(&t.node(4).unwrap().kind, NodeKind::Element { tag: Tag::Div, .. }));
    assert!(matches!(&t.node(3).unwrap().kind, NodeKind::Element { tag: Tag::Span, .. }));
    assert_eq!(text(&t, 2), "hi");
    assert_eq!(props(&t, 4).class_name.as_deref(), Some("flex"));
}

#[test]
fn remove_frees_subtree() {
    let mut t = Tree::new();
    apply(&mut t, FIRST_RENDER);
    let a = apply(&mut t, r#"[["r",0,4]]"#);
    assert!(t.node(2).is_none());
    assert!(t.node(3).is_none());
    assert!(t.node(4).is_none());
    assert_eq!(a.removed, vec![4, 3, 2]);
    assert!(t.children(ROOT).is_empty());
}

#[test]
fn insert_before_orders_children() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["c",3,"div",{}],["c",4,"div",{}],["a",1,2],["a",1,4],["i",1,3,4]]"#);
    assert_eq!(t.children(BODY), &[2, 3, 4]);
}

#[test]
fn set_props_merges_and_unsets() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{"className":"a","value":"x","placeholder":"p","onClick":true}]]"#);
    apply(&mut t, r#"[["p",2,{"className":"b","disabled":true,"onChange":true},["placeholder"]]]"#);
    let p = props(&t, 2);
    assert_eq!(p.class_name.as_deref(), Some("b"));
    assert_eq!(p.value.as_deref(), Some("x"));
    assert_eq!(p.placeholder, None);
    assert!(p.disabled);
    assert!(p.events.contains(karui_tree::EventMask::CLICK));
    assert!(p.events.contains(karui_tree::EventMask::CHANGE));
    apply(&mut t, r#"[["p",2,{},["onClick","disabled"]]]"#);
    let p = props(&t, 2);
    assert!(!p.disabled);
    assert!(!p.events.contains(karui_tree::EventMask::CLICK));
}

#[test]
fn focus_pseudo_prop_is_reported_not_stored() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{}]]"#);
    let before = props(&t, 2).clone();
    let a = apply(&mut t, r#"[["p",2,{"__focus":true},[]]]"#);
    assert_eq!(a.focus, Some(2));
    assert_eq!(a.blur, None);
    assert_eq!(props(&t, 2), &before);
    let a = apply(&mut t, r#"[["p",2,{"__blur":true},[]],["p",2,{"__select":true},[]]]"#);
    assert_eq!((a.blur, a.select, a.focus), (Some(2), Some(2), None));
}

#[test]
fn count_reachable_ignores_detached() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["c",3,"span",{}],["c",4,"span",{}],["a",1,2],["a",2,3]]"#);
    assert_eq!(t.count_reachable(Tag::Span), 1); // 4 was created but never attached
    assert_eq!(t.count_reachable(Tag::Div), 1);
    apply(&mut t, r#"[["r",1,2]]"#);
    assert_eq!(t.count_reachable(Tag::Span), 0);
}

#[test]
fn unknown_tag_parses_as_unknown() {
    assert_eq!(Tag::parse("marquee"), Tag::Unknown("marquee".into()));
    assert_eq!(Tag::parse("dialog"), Tag::Dialog);
}

#[test]
fn the_remaining_tags_parse() {
    for (name, tag) in [
        ("h4", Tag::H4), ("h5", Tag::H5), ("h6", Tag::H6), ("ol", Tag::Ol), ("a", Tag::A), ("form", Tag::Form),
        ("aside", Tag::Aside), ("fieldset", Tag::Fieldset), ("legend", Tag::Legend), ("output", Tag::Output),
        ("pre", Tag::Pre), ("code", Tag::Code), ("textarea", Tag::Textarea), ("select", Tag::Select),
        ("option", Tag::Option), ("details", Tag::Details), ("summary", Tag::Summary),
        ("karui-markdown", Tag::Markdown),
    ] {
        assert_eq!(Tag::parse(name), tag, "{name}");
    }
}

#[test]
fn link_form_and_inert_props() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"a",{"href":"https://x.test/","inert":true,"name":"n"}],["a",0,2]]"#);
    let p = props(&t, 2);
    assert_eq!((p.href.as_deref(), p.inert, p.name.as_deref()), (Some("https://x.test/"), true, Some("n")));
    apply(&mut t, r#"[["p",2,{},["href","inert","name"]]]"#);
    let p = props(&t, 2);
    assert_eq!((p.href.as_deref(), p.inert, p.name.as_deref()), (None, false, None));
}

#[test]
fn markdown_source_and_link_click_props() {
    let mut t = Tree::new();
    apply(&mut t, r##"[["c",2,"karui-markdown",{"source":"# Hi","onLinkClick":true}],["a",0,2]]"##);
    let p = props(&t, 2);
    assert_eq!(p.source.as_deref(), Some("# Hi"));
    assert!(p.events.contains(karui_tree::EventMask::LINK_CLICK));
    apply(&mut t, r#"[["p",2,{},["source","onLinkClick"]]]"#);
    let p = props(&t, 2);
    assert_eq!(p.source, None);
    assert!(!p.events.contains(karui_tree::EventMask::LINK_CLICK));
}

#[test]
fn bad_parent_is_error_not_panic() {
    let mut t = Tree::new();
    let e = apply_err(&mut t, r#"[["c",2,"div",{}],["a",999,2]]"#);
    assert!(matches!(e, karui_tree::TreeError::UnknownNode { id: 999, .. }), "{e}");
    assert!(t.node(2).is_none());
}

#[test]
fn append_of_attached_child_moves_it() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["c",3,"div",{}],["c",4,"span",{}],["t",5,"x"],["a",4,5],["a",2,4],["a",1,2],["a",1,3]]"#);
    apply(&mut t, r#"[["a",3,4]]"#);
    assert_eq!(t.children(2), &[] as &[u64]);
    assert_eq!(t.children(3), &[4]);
    assert_eq!(t.parent(4), Some(3));
    assert_eq!(t.children(4), &[5], "subtree is kept, not freed");
    assert_eq!(text(&t, 5), "x");
}

#[test]
fn insert_of_attached_child_moves_it() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["c",3,"div",{}],["c",4,"div",{}],["c",5,"div",{}],["a",1,2],["a",1,3],["a",1,4],["a",5,2],["a",1,5]]"#);
    // 2 now lives under 5; move it back in front of 3.
    let a = apply(&mut t, r#"[["i",1,2,3]]"#);
    assert_eq!(t.children(BODY), &[2, 3, 4, 5]);
    assert!(t.children(5).is_empty());
    assert!(a.removed.is_empty());
    // Reordering within one parent.
    apply(&mut t, r#"[["i",1,5,2]]"#);
    assert_eq!(t.children(BODY), &[5, 2, 3, 4]);
}

#[test]
fn hidden_pseudo_prop_is_stored_and_silent() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["a",1,2]]"#);
    apply(&mut t, r#"[["p",2,{"__hidden":true},[]]]"#);
    assert!(props(&t, 2).hidden);
    apply(&mut t, r#"[["p",2,{},["__hidden"]]]"#);
    assert!(!props(&t, 2).hidden);
}

#[test]
fn text_hide_unhide_is_a_plain_text_update() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["t",2,"orig"],["a",1,2]]"#);
    apply(&mut t, r#"[["x",2,""]]"#);
    assert_eq!(text(&t, 2), "");
    apply(&mut t, r#"[["x",2,"orig"]]"#);
    assert_eq!(text(&t, 2), "orig");
}

#[test]
fn unknown_prop_keys_never_fail_the_batch() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{"data-x":1,"__weird":true,"aria-label":"a"}],["p",2,{"zzz":[1],"__other":1},["nope"]]]"#);
    assert!(t.node(2).is_some());
}

#[test]
fn sparse_ids_are_fine() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",10,"div",{}],["c",500,"span",{}],["a",10,500],["a",0,10]]"#);
    assert_eq!(t.children(10), &[500]);
    assert!(t.node(11).is_none());
}

#[test]
fn style_replaces_whole_inline_style() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{"style":{"width":{"px":10},"opacity":0.5}}]]"#);
    assert_eq!(props(&t, 2).style.as_ref().unwrap().opacity, Some(0.5));
    apply(&mut t, r#"[["p",2,{"style":{"width":{"px":20}}},[]]]"#);
    let s = props(&t, 2).style.as_ref().unwrap();
    assert_eq!(s.width, Some(karui_tree::Len::Px(20.0)));
    assert_eq!(s.opacity, None, "style is replaced, not merged");
    apply(&mut t, r#"[["p",2,{},["style"]]]"#);
    assert!(props(&t, 2).style.is_none());
}

#[test]
fn clear_empties_a_container_and_frees_children() {
    let mut t = Tree::new();
    apply(&mut t, FIRST_RENDER);
    let a = apply(&mut t, r#"[["clear",0]]"#);
    assert!(t.children(ROOT).is_empty());
    assert!(t.node(2).is_none() && t.node(3).is_none() && t.node(4).is_none());
    assert_eq!(a.removed, vec![4, 3, 2]);
    assert!(t.node(ROOT).is_some(), "the container survives");
}

#[test]
fn failed_batch_leaves_tree_unchanged() {
    let mut t = Tree::new();
    apply(&mut t, FIRST_RENDER);
    // Mutates existing nodes (move, remove, prop and text change), then fails on the last op.
    let batch = r#"[["c",9,"div",{}],["a",9,4],["p",4,{"className":"changed"},[]],["c",8,"span",{}],["a",1,3],["r",1,3],["clear",0],["a",404,9]]"#;
    let e = apply_err(&mut t, batch);
    assert!(matches!(e, karui_tree::TreeError::UnknownNode { id: 404, .. }));
    let mut fresh = Tree::new();
    apply(&mut fresh, FIRST_RENDER);
    for id in [0, 1, 2, 3, 4, 8, 9] {
        assert_eq!(t.node(id), fresh.node(id), "node {id}");
    }
    assert_eq!(props(&t, 4).class_name.as_deref(), Some("flex"));
}

#[test]
fn duplicate_cycle_and_wrong_parent_are_errors() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"div",{}],["c",3,"div",{}],["a",2,3],["a",0,2]]"#);
    assert!(matches!(apply_err(&mut t, r#"[["c",2,"div",{}]]"#), karui_tree::TreeError::DuplicateId { id: 2, .. }));
    assert!(matches!(apply_err(&mut t, r#"[["a",3,2]]"#), karui_tree::TreeError::Invalid { .. }));
    assert!(matches!(apply_err(&mut t, r#"[["r",1,3]]"#), karui_tree::TreeError::Invalid { .. }));
    assert!(matches!(apply_err(&mut t, r#"[["t",7,"x"],["a",7,2]]"#), karui_tree::TreeError::Invalid { .. }));
    assert!(t.node(7).is_none());
    assert_eq!(t.children(2), &[3]);
}

#[test]
fn bad_batches_fail_to_decode() {
    for j in ["{}", "[[]]", r#"[["q",1]]"#, r#"[["a",1]]"#, r#"[["c","x","div",{}]]"#, "not json"] {
        assert!(decode_batch(j).is_err(), "{j}");
    }
}

#[test]
fn bad_style_fails_the_batch_atomically() {
    let mut t = Tree::new();
    let e = apply_err(&mut t, r#"[["c",2,"div",{}],["c",3,"div",{"style":{"bogus":1}}]]"#);
    assert!(matches!(e, karui_tree::TreeError::Invalid { index: 1, .. }));
    assert!(t.node(2).is_none());
}

#[test]
fn react_style_values_become_a_decl() {
    let mut t = Tree::new();
    apply(
        &mut t,
        r#"[["c",2,"div",{"style":{"left":99.5,"top":"12px","width":"40%","visibility":"hidden"}}]]"#,
    );
    let style = props(&t, 2).style.as_ref().expect("a style");
    assert_eq!(style.left, Some(Len::Px(99.5)));
    assert_eq!(style.top, Some(Len::Px(12.0)));
    assert_eq!(style.width, Some(Len::Pct(40.0)));
    assert_eq!(style.visibility_hidden, Some(true));
}

#[test]
fn listener_op_sets_page_mask() {
    use karui_tree::EventMask;
    let mut t = Tree::new();
    assert_eq!(t.listeners(), EventMask::default());
    apply(&mut t, r#"[["l","mousedown",true],["l","keyup",true],["l","nonsense",true]]"#);
    assert!(t.listeners().contains(EventMask::MOUSE_DOWN));
    assert!(t.listeners().contains(EventMask::KEY_UP));
    assert!(!t.listeners().contains(EventMask::CLICK));
    apply(&mut t, r#"[["l","mousedown",false]]"#);
    assert!(!t.listeners().contains(EventMask::MOUSE_DOWN));
    assert!(t.listeners().contains(EventMask::KEY_UP));
    // A failed batch leaves the mask as it was.
    apply_err(&mut t, r#"[["l","click",true],["a",0,99]]"#);
    assert!(!t.listeners().contains(EventMask::CLICK));
    // Handler props set the new node bits.
    apply(&mut t, r#"[["c",2,"div",{"onMouseMove":true,"onKeyUp":true,"onDrop":true,"onInput":true}]]"#);
    let NodeKind::Element { props, .. } = &t.node(2).unwrap().kind else { panic!() };
    for bit in [EventMask::MOUSE_MOVE, EventMask::KEY_UP, EventMask::DROP, EventMask::INPUT] {
        assert!(props.events.contains(bit));
    }
    // The four drag handlers have a bit each, and each one clears.
    apply(&mut t, r#"[["p",2,{"onDragEnter":true,"onDragOver":true},[]]]"#);
    apply(&mut t, r#"[["p",2,{"onDrop":false},[]]]"#);
    let NodeKind::Element { props, .. } = &t.node(2).unwrap().kind else { panic!() };
    assert!(props.events.contains(EventMask::DRAG_ENTER) && props.events.contains(EventMask::DRAG_OVER));
    assert!(!props.events.contains(EventMask::DROP) && !props.events.contains(EventMask::DRAG_LEAVE));
}

#[test]
fn press_pseudo_prop_is_reported_not_stored() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"button",{}]]"#);
    let before = props(&t, 2).clone();
    assert_eq!(apply(&mut t, r#"[["p",2,{"__press":5,"__prevented":true},[]]]"#).press, Some((5, true)));
    assert_eq!(apply(&mut t, r#"[["p",2,{"__press":6,"__prevented":false},[]]]"#).press, Some((6, false)));
    assert_eq!(props(&t, 2), &before);
}

#[test]
fn restore_checked_pseudo_prop_is_reported_not_stored() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{"type":"checkbox","checked":true}]]"#);
    let before = props(&t, 2).clone();
    assert_eq!(apply(&mut t, r#"[["p",2,{"__restoreChecked":false},[]]]"#).restore_checked, [(2, false)]);
    assert_eq!(props(&t, 2), &before);
}

#[test]
fn control_props_id_for_and_bounds() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{"id":"vol","type":"range","min":0,"max":"1","step":"any"}],["c",3,"label",{"htmlFor":"vol"}]]"#);
    let p = props(&t, 2);
    assert_eq!((p.id.as_deref(), p.min.as_deref(), p.max.as_deref(), p.step.as_deref()), (Some("vol"), Some("0"), Some("1"), Some("any")));
    assert_eq!(props(&t, 3).html_for.as_deref(), Some("vol"));
    apply(&mut t, r#"[["p",2,{},["min","step","id"]]]"#);
    let p = props(&t, 2);
    assert_eq!((p.id.as_deref(), p.min.as_deref(), p.step.as_deref()), (None, None, None));
}

#[test]
fn press_answer_on_a_container_survives_a_freed_target() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"button",{}],["a",0,2]]"#);
    // The button is removed in the same batch; the answer names container 0.
    let a = apply(&mut t, r#"[["r",0,2],["p",0,{"__press":7,"__prevented":true},[]]]"#);
    assert_eq!(a.press, Some((7, true)));
}

#[test]
fn root_attribute_op_keeps_a_per_page_set() {
    let mut t = Tree::new();
    assert!(t.root_attrs().is_empty());
    apply(&mut t, r#"[["rattr","data-game-colors",""],["rattr","data-x","1"]]"#);
    assert_eq!(t.root_attrs().get("data-game-colors").map(String::as_str), Some(""));
    assert_eq!(t.root_attrs().get("data-x").map(String::as_str), Some("1"));
    apply(&mut t, r#"[["rattr","data-x",null]]"#);
    assert!(!t.root_attrs().contains_key("data-x"));
    // A failed batch leaves the set as it was.
    apply_err(&mut t, r#"[["rattr","data-game-colors",null],["a",0,99]]"#);
    assert!(t.root_attrs().contains_key("data-game-colors"));
    assert!(decode_batch(r#"[["rattr","data-x",1]]"#).is_err());
    assert!(decode_batch(r#"[["rattr","data-x"]]"#).is_err());
}

#[test]
fn var_op_keeps_a_per_page_variable_map() {
    use karui_tree::Rgba;
    let mut t = Tree::new();
    assert!(t.vars().is_empty());
    apply(&mut t, r##"[["v","--color-ember","#00ff00"],["v","--color-ember-hover","color-mix(in oklab, #00ff00 82%, white)"]]"##);
    assert_eq!(t.vars().get("--color-ember"), Some(&Rgba([0.0, 1.0, 0.0, 1.0])));
    let hover = t.vars().get("--color-ember-hover").expect("a color-mix value is a colour");
    assert!(hover.0[1] > 0.9 && hover.0[0] > 0.4 && hover.0[3] == 1.0, "{hover:?}");
    apply(&mut t, r#"[["v","--color-ember-hover",null]]"#);
    assert!(!t.vars().contains_key("--color-ember-hover"));
    // A value that is not a colour is no colour for the styles (their fallback shows).
    let a = apply(&mut t, r#"[["v","--color-ember","nonsense"]]"#);
    assert!(!t.vars().contains_key("--color-ember"));
    assert_eq!(a.bad_vars, [("--color-ember".to_owned(), "nonsense".to_owned())], "reported for the host to warn");
    apply(&mut t, r##"[["v","--color-ember","#ff0000"]]"##);
    // A failed batch leaves the map as it was.
    apply_err(&mut t, r#"[["v","--color-ember",null],["a",0,99]]"#);
    assert_eq!(t.vars().get("--color-ember"), Some(&Rgba([1.0, 0.0, 0.0, 1.0])));
    assert!(decode_batch(r#"[["v","--x",1]]"#).is_err());
    assert!(decode_batch(r#"[["v","--x"]]"#).is_err());
}

#[test]
fn checked_and_open_props() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{"checked":true}],["c",3,"details",{"open":true}]]"#);
    assert!(props(&t, 2).checked && props(&t, 3).open);
    apply(&mut t, r#"[["p",2,{"checked":false},[]],["p",3,{},["open"]]]"#);
    assert!(!props(&t, 2).checked && !props(&t, 3).open);
}

#[test]
fn inline_numeric_line_height_is_unitless() {
    // React DOM: a numeric `lineHeight` is a multiple of the font size (1.5 at 14 px is 21 px);
    // other lengths stay px, and a string percentage keeps working.
    let mut t = Tree::new();
    apply(
        &mut t,
        r#"[["c",2,"div",{"style":{"lineHeight":1.5,"fontSize":14,"width":"37%","flexBasis":0}}],["c",3,"div",{"style":{"lineHeight":"20px"}}]]"#,
    );
    let style = props(&t, 2).style.as_ref().expect("a style");
    assert_eq!(style.line_height, Some(Len::Pct(150.0)));
    assert_eq!(style.width, Some(Len::Pct(37.0)));
    assert_eq!(style.flex_basis, Some(Len::Px(0.0)));
    assert_eq!(props(&t, 3).style.as_ref().unwrap().line_height, Some(Len::Px(20.0)));
}

/// `data-bench` (a no-op attribute the bench scripts find nodes by) is kept, unlike other `data-*`.
#[test]
fn data_bench_is_kept_and_findable() {
    let mut t = Tree::new();
    apply(
        &mut t,
        r#"[["c",3,"main",{"data-bench":"grid-scroll","data-other":"x"}],["c",4,"input",{"data-bench":"game-search"}],["a",3,4],["a",0,3]]"#,
    );
    assert_eq!(props(&t, 3).bench.as_deref(), Some("grid-scroll"));
    assert_eq!(t.find_bench("grid-scroll"), Some(3));
    assert_eq!(t.find_bench("game-search"), Some(4));
    assert_eq!(t.find_bench("nothing"), None);
    apply(&mut t, r#"[["p",3,{},["data-bench"]]]"#);
    assert_eq!(props(&t, 3).bench, None);
    assert_eq!(t.find_bench("grid-scroll"), None);
    // A node off the tree is not found.
    apply(&mut t, r#"[["r",0,3]]"#);
    assert_eq!(t.find_bench("game-search"), None);
}

#[test]
fn two_restores_in_one_batch_are_both_reported() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",2,"input",{}],["c",3,"input",{"type":"checkbox"}],["c",4,"input",{}],["c",5,"input",{"type":"checkbox"}]]"#);
    let applied = apply(
        &mut t,
        r#"[["p",2,{"__restoreValue":"a"},[]],["p",4,{"__restoreValue":"b"},[]],["p",3,{"__restoreChecked":true},[]],["p",5,{"__restoreChecked":false},[]]]"#,
    );
    assert_eq!(applied.restore, [(2, "a".to_owned()), (4, "b".to_owned())]);
    assert_eq!(applied.restore_checked, [(3, true), (5, false)]);
}

#[test]
fn tree_generation_bumps_only_on_change() {
    let mut t = Tree::new();
    let g0 = t.generation();
    apply(&mut t, "[]");
    assert_eq!(t.generation(), g0, "an empty batch changes nothing");
    apply(&mut t, FIRST_RENDER);
    let g1 = t.generation();
    assert!(g1 > g0);
    apply(&mut t, r#"[["p",4,{"className":"other"},[]]]"#);
    let g2 = t.generation();
    assert!(g2 > g1, "a prop change bumps it");
    // A failed batch leaves the tree, and so the generation, as it was.
    apply_err(&mut t, r#"[["p",4,{"className":"x"},[]],["a",99,4]]"#);
    assert_eq!(t.generation(), g2);
    // Listening for what is already listened for changes nothing; a new listener does.
    apply(&mut t, r#"[["l","keyup",true]]"#);
    let g3 = t.generation();
    assert!(g3 > g2);
    apply(&mut t, r#"[["l","keyup",true]]"#);
    assert_eq!(t.generation(), g3);
    apply(&mut t, r#"[["rattr","data-x","1"]]"#);
    assert!(t.generation() > g3, "a root attribute bumps it");
    // Two trees never share a generation, so a view that switches pages cannot mistake one for
    // the other.
    assert_ne!(Tree::new().generation(), Tree::new().generation());
}

/// The mask and element count the incremental counters must match: a walk of every reachable
/// element, the page listeners included in the mask.
fn walked(t: &Tree) -> (karui_tree::EventMask, usize) {
    let mut mask = t.listeners();
    let mut count = 0;
    let mut stack: Vec<u64> = t.children(ROOT).iter().chain(t.children(BODY)).copied().collect();
    while let Some(id) = stack.pop() {
        if let Some(karui_tree::Node { kind: NodeKind::Element { props, .. }, children, .. }) = t.node(id) {
            mask.insert(props.events);
            count += 1;
            stack.extend(children.iter().copied());
        }
    }
    (mask, count)
}

#[test]
fn mask_union_and_element_count_follow_every_edit() {
    use karui_tree::EventMask;
    let mut t = Tree::new();
    let check = |t: &Tree, step: &str| assert_eq!((t.mask_union(), t.element_count()), walked(t), "after {step}");
    check(&t, "new");
    // A detached subtree does not count until it is attached.
    apply(&mut t, r#"[["c",2,"div",{"onScroll":true}],["c",3,"button",{"onClick":true}],["t",4,"x"],["a",3,4],["a",2,3]]"#);
    check(&t, "detached create");
    assert_eq!(t.element_count(), 0);
    apply(&mut t, r#"[["a",0,2]]"#);
    check(&t, "attach");
    assert!(t.mask_union().contains(EventMask::SCROLL) && t.mask_union().contains(EventMask::CLICK));
    // Two nodes share a bit: removing one handler keeps it.
    apply(&mut t, r#"[["c",5,"div",{"onClick":true}],["a",1,5]]"#);
    check(&t, "second click");
    apply(&mut t, r#"[["p",3,{},["onClick"]]]"#);
    check(&t, "unset one click");
    assert!(t.mask_union().contains(EventMask::CLICK));
    apply(&mut t, r#"[["p",5,{"onClick":false,"onKeyUp":true},[]]]"#);
    check(&t, "set props");
    assert!(!t.mask_union().contains(EventMask::CLICK));
    // A prop change on a detached node does not count.
    apply(&mut t, r#"[["c",6,"div",{}],["p",6,{"onWheel":true},[]]]"#);
    check(&t, "detached set props");
    assert!(!t.mask_union().contains(EventMask::WHEEL));
    // Moving a subtree from one container to the other, and inside the tree.
    apply(&mut t, r#"[["a",1,2],["c",7,"span",{"onMouseMove":true}],["i",1,7,2]]"#);
    check(&t, "move and insert");
    // Page listeners are in the mask too.
    apply(&mut t, r#"[["l","wheel",true]]"#);
    check(&t, "listener");
    // A failed batch puts the counters back with the tree.
    apply_err(&mut t, r#"[["r",1,2],["c",8,"div",{"onDrop":true}],["a",0,8],["a",99,8]]"#);
    check(&t, "failed batch");
    assert!(t.mask_union().contains(EventMask::SCROLL));
    apply(&mut t, r#"[["r",1,2]]"#);
    check(&t, "remove");
    assert!(!t.mask_union().contains(EventMask::SCROLL));
    apply(&mut t, r#"[["clear",1]]"#);
    check(&t, "clear");
    assert_eq!(t.element_count(), 0);
}

#[test]
fn applied_touched_lists_changed_nodes_and_parents_of_inserted() {
    let mut t = Tree::new();
    apply(&mut t, r#"[["c",10,"div",{}],["c",11,"div",{}],["c",12,"span",{}],["t",13,"a"],["c",14,"div",{}],["a",12,13],["a",10,12],["a",0,10],["a",0,11],["a",11,14]]"#);
    let sorted = |a: &karui_tree::Applied| {
        let mut v = a.touched.clone();
        v.sort_unstable();
        v
    };
    // A text change touches the text node; a prop change, the element.
    let a = apply(&mut t, r#"[["x",13,"b"]]"#);
    assert_eq!(sorted(&a), vec![13]);
    assert!(a.cascade.is_empty());
    let a = apply(&mut t, r#"[["p",12,{"className":"x"},[]]]"#);
    assert_eq!(sorted(&a), vec![12]);
    // An inserted node touches its parent (and itself: it is new); a removed one touches its parent,
    // and its freed subtree is not listed.
    let a = apply(&mut t, r#"[["c",15,"div",{}],["i",10,15,12]]"#);
    assert!(a.touched.contains(&10), "{:?}", a.touched);
    assert!(!a.touched.contains(&11) && !a.touched.contains(&0), "{:?}", a.touched);
    let a = apply(&mut t, r#"[["r",11,14]]"#);
    assert_eq!(sorted(&a), vec![11]);
    // A move touches the old parent and the new one, and each id is listed once.
    let a = apply(&mut t, r#"[["a",11,12],["p",11,{"className":"y"},[]]]"#);
    assert_eq!(sorted(&a), vec![10, 11, 12]);
    // Page-wide inputs cascade instead.
    let a = apply(&mut t, r##"[["v","--accent","#ff0000"],["rattr","data-x","1"],["l","click",true]]"##);
    assert!(a.touched.is_empty(), "{:?}", a.touched);
    assert!(a.cascade.contains(karui_tree::Cascade::VARS));
    assert!(a.cascade.contains(karui_tree::Cascade::ROOT_ATTRS));
    assert!(a.cascade.contains(karui_tree::Cascade::LISTENERS));
    // The same values again change nothing.
    let a = apply(&mut t, r##"[["v","--accent","#ff0000"],["rattr","data-x","1"],["l","click",true]]"##);
    assert!(a.cascade.is_empty());
}

#[test]
fn focus_next_pseudo_prop_is_reported() {
    let mut t = Tree::new();
    assert_eq!(apply(&mut t, r#"[["p",0,{"__focusNext":1},[]]]"#).focus_next, Some(1));
    assert_eq!(apply(&mut t, r#"[["p",0,{"__focusNext":-1},[]]]"#).focus_next, Some(-1));
    assert_eq!(apply(&mut t, r#"[["c",10,"div",{"tabIndex":0}],["a",0,10]]"#).focus_next, None);
}
