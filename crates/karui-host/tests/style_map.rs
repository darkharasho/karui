use gpui::{Display, Length, px};
use karui_host::style_map::{StyleCtx, autofill_columns, base_refinement};
use karui_tree::{Decl, Len, Rgba, Shadow};

fn ctx() -> StyleCtx {
    StyleCtx { rem_px: 16.0, font_fallback: Vec::new(), autofill_cols: 1, ..Default::default() }
}

#[test]
fn padding_and_flex() {
    let decl = Decl {
        display: Some(karui_tree::Display::Flex),
        padding_left: Some(Len::Px(24.0)),
        ..Default::default()
    };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.display, Some(Display::Flex));
    assert_eq!(s.padding.left, Some(px(24.).into()));
    assert_eq!(s.padding.right, None);
}

#[test]
fn ring_becomes_spread_shadow() {
    let ring = Rgba([1.0, 0.0, 0.0, 1.0]);
    let decl = Decl {
        shadow: Some(vec![Shadow { x: 0.0, y: 2.0, blur: 4.0, spread: 0.0, color: Rgba([0.0, 0.0, 0.0, 0.5]) }]),
        ring_width: Some(2.0),
        ring_color: Some(ring),
        ..Default::default()
    };
    let shadows = base_refinement(&decl, &ctx()).box_shadow.expect("shadows");
    assert_eq!(shadows.len(), 2, "the ring is appended after the real shadow");
    assert_eq!(shadows[0].offset.y, px(2.));
    let last = &shadows[1];
    assert_eq!(last.spread_radius, px(2.));
    assert_eq!(last.blur_radius, px(0.));
    assert_eq!(last.offset, gpui::point(px(0.), px(0.)));
    assert_eq!(last.color, karui_host::style_map::color(ring));
}

#[test]
fn translate_half_height() {
    let decl = Decl {
        height: Some(Len::Px(16.0)),
        translate_y_pct: Some(-50.0),
        ..Default::default()
    };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.margin.top, Some(Length::from(px(-8.))));
}

#[test]
fn autofill_columns_follow_width() {
    assert_eq!(autofill_columns(1152.0, 148.0, 16.0), 7);
    assert_eq!(autofill_columns(100.0, 148.0, 16.0), 1);
    // 5 x 148 + 4 x 16 = 804 <= 812, as the browser's auto-fill.
    assert_eq!(autofill_columns(812.0, 148.0, 16.0), 5);
}

#[test]
fn leading_overrides_line_height_and_family_falls_back() {
    let decl = Decl {
        line_height: Some(Len::Px(20.0)),
        leading: Some(Len::Pct(150.0)),
        font_family: Some(vec!["Nope".into(), "Noto Sans".into()]),
        ..Default::default()
    };
    let mut c = ctx();
    c.font_fallback = vec!["Noto Sans".into()];
    let s = base_refinement(&decl, &c);
    assert_eq!(s.text.line_height, Some(gpui::relative(1.5)));
    assert_eq!(s.text.font_family.as_ref().map(|f| f.as_ref()), Some("Noto Sans"));
    assert_eq!(
        base_refinement(&decl, &ctx()).text.font_family.as_ref().map(|f| f.as_ref()),
        Some(".SystemUIFont")
    );
}

// Task 6: new properties and length forms.

#[test]
fn flex_1_has_zero_basis() {
    let decl = Decl { flex_grow: Some(1.0), flex_shrink: Some(1.0), flex_basis: Some(Len::Pct(0.0)), ..Default::default() };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.flex_basis, Some(gpui::relative(0.).into()));
    assert_eq!(base_refinement(&Decl::default(), &ctx()).flex_basis, None);
}

#[test]
fn calc_and_viewport_lengths_resolve() {
    use karui_tree::CalcLen;
    let mut c = ctx();
    c.viewport = (1000.0, 600.0);
    let decl = Decl {
        max_width: Some(Len::Calc(CalcLen { px: -32.0, vw: 100.0, ..Default::default() })),
        height: Some(Len::Vh(50.0)),
        width: Some(Len::Calc(CalcLen { px: -32.0, pct: 100.0, ..Default::default() })),
        ..Default::default()
    };
    let s = base_refinement(&decl, &c);
    assert_eq!(s.max_size.width, Some(Length::from(px(968.))));
    assert_eq!(s.size.height, Some(Length::from(px(300.))));
    // A percentage plus px needs the parent: 100% of 500 px less 32 px.
    c.parent_size = Some((500.0, 200.0));
    assert_eq!(base_refinement(&decl, &c).size.width, Some(Length::from(px(468.))));
}

#[test]
fn text_features_and_white_space() {
    use karui_tree::{FontVariantNumeric, WhiteSpace};
    let decl = Decl { font_variant_numeric: Some(FontVariantNumeric::TabularNums), white_space: Some(WhiteSpace::Pre), ..Default::default() };
    let s = base_refinement(&decl, &ctx());
    let features = s.text.font_features.expect("font features");
    assert_eq!(features.tag_value_list(), &[("tnum".to_owned(), 1)]);
    assert_eq!(s.text.white_space, Some(gpui::WhiteSpace::Nowrap));
    let wrap = Decl { white_space: Some(WhiteSpace::PreWrap), ..Default::default() };
    assert_eq!(base_refinement(&wrap, &ctx()).text.white_space, Some(gpui::WhiteSpace::Normal));
}

#[test]
fn outline_becomes_spread_shadow_and_none_removes_it() {
    use karui_tree::OutlineStyle;
    let ember = Rgba([1.0, 0.6, 0.24, 1.0]);
    let decl = Decl {
        outline_style: Some(OutlineStyle::Solid),
        outline_width: Some(2.0),
        outline_offset: Some(2.0),
        outline_color: Some(ember),
        ..Default::default()
    };
    let shadows = base_refinement(&decl, &ctx()).box_shadow.expect("an outline shadow");
    assert_eq!(shadows.len(), 1);
    // Its outer edge lands where the outline's does: offset + width outside the border box.
    assert_eq!(shadows[0].spread_radius, px(4.));
    assert_eq!(shadows[0].blur_radius, px(0.));
    assert_eq!(shadows[0].color, karui_host::style_map::color(ember));
    let none = Decl { outline_style: Some(OutlineStyle::None), ..decl };
    assert_eq!(base_refinement(&none, &ctx()).box_shadow, Some(vec![]));
}

#[test]
fn state_refinement_keeps_base_shadows_under_an_outline() {
    use karui_host::style_map::state_refinement;
    use karui_tree::OutlineStyle;
    let base = Decl {
        shadow: Some(vec![Shadow { x: 0.0, y: 2.0, blur: 4.0, spread: 0.0, color: Rgba([0.0, 0.0, 0.0, 0.5]) }]),
        ..Default::default()
    };
    let focus = Decl { outline_style: Some(OutlineStyle::Solid), outline_width: Some(2.0), color: Some(Rgba([1.0; 4])), ..Default::default() };
    let s = state_refinement(&base, &focus, &ctx());
    assert_eq!(s.box_shadow.expect("shadows").len(), 2, "the base shadow and the outline");
    let plain = Decl { opacity: Some(0.5), ..Default::default() };
    assert_eq!(state_refinement(&base, &plain, &ctx()).box_shadow, None);
}

#[test]
fn dashed_border_baseline_grid_area_and_fit() {
    use karui_tree::{Align, BorderStyle};
    let decl = Decl {
        border_style: Some(BorderStyle::Dashed),
        align_items: Some(Align::Baseline),
        grid_row: Some(1),
        grid_column: Some(1),
        width: Some(Len::Fit),
        ..Default::default()
    };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.border_style, Some(gpui::BorderStyle::Dashed));
    assert_eq!(s.align_items, Some(gpui::AlignItems::Baseline));
    let at = s.grid_location.expect("a grid cell");
    assert_eq!((at.row.start, at.column.start), (gpui::GridPlacement::Line(1), gpui::GridPlacement::Line(1)));
    assert_eq!(s.size.width, Some(Length::Auto), "fit-content is an auto size the view keeps from stretching");
}

#[test]
fn text_flow_shapes_text() {
    use karui_host::text_flow::shape_text;
    use karui_tree::{TextTransform, WhiteSpace};
    let t = |s: &str, ws: Option<WhiteSpace>, tt: Option<TextTransform>| shape_text(s, ws, tt).into_owned();
    assert_eq!(t("a  b\n\tc", None, None), "a b c", "normal collapses white space");
    assert_eq!(t("a  b\n c", Some(WhiteSpace::PreLine), None), "a b\nc", "pre-line keeps line breaks");
    assert_eq!(t("a  b\n c", Some(WhiteSpace::PreWrap), None), "a  b\n c");
    assert_eq!(t("a  b", Some(WhiteSpace::Nowrap), None), "a b");
    assert_eq!(t("Info", None, Some(TextTransform::Uppercase)), "INFO");
    assert_eq!(t("Info", None, Some(TextTransform::Lowercase)), "info");
    assert_eq!(t("Info", None, Some(TextTransform::None)), "Info");
}
