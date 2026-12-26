use gpui::{Display, Length, px};
use karui_host::style_map::{StyleCtx, autofill_columns, base_refinement};
use karui_tree::{Decl, Len, Rgba, Shadow};

fn ctx() -> StyleCtx {
    StyleCtx { rem_px: 16.0, font_fallback: Vec::new(), ..Default::default() }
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
fn ring_becomes_an_overlay_outside_the_box() {
    let ring = Rgba([1.0, 0.0, 0.0, 1.0]);
    let decl = Decl {
        shadow: Some(vec![Shadow { x: 0.0, y: 2.0, blur: 4.0, spread: 0.0, color: Rgba([0.0, 0.0, 0.0, 0.5]).into() }]),
        ring_width: Some(2.0),
        ring_color: Some(ring.into()),
        radius: Some(6.0),
        ..Default::default()
    };
    let s = base_refinement(&decl, &ctx());
    let shadows = s.box_shadow.expect("shadows");
    assert_eq!(shadows.len(), 1, "only the real shadow");
    assert_eq!(shadows[0].offset.y, px(2.));
    let rings = s.karui_outlines.expect("a ring");
    assert_eq!(rings.len(), 1);
    assert_eq!((rings[0].outset, rings[0].width), (px(2.), px(2.)));
    assert_eq!(rings[0].radius, Some(px(8.)), "the corners grow with the outset");
    assert_eq!(rings[0].color, karui_host::style_map::color(ring));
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
fn outline_becomes_an_overlay_past_its_offset_and_none_removes_it() {
    use karui_tree::OutlineStyle;
    let ember = Rgba([1.0, 0.6, 0.24, 1.0]);
    let decl = Decl {
        outline_style: Some(OutlineStyle::Solid),
        outline_width: Some(2.0),
        outline_offset: Some(2.0),
        outline_color: Some(ember.into()),
        ..Default::default()
    };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.box_shadow, None, "no shadow that would fill a transparent box");
    let rings = s.karui_outlines.expect("an outline");
    assert_eq!(rings.len(), 1);
    // Outer edge at offset + width; only the width is drawn, so the offset stays a gap.
    assert_eq!((rings[0].outset, rings[0].width), (px(4.), px(2.)));
    assert_eq!(rings[0].color, karui_host::style_map::color(ember));
    let none = Decl { outline_style: Some(OutlineStyle::None), ..decl };
    assert_eq!(base_refinement(&none, &ctx()).karui_outlines, Some(vec![]));
}

#[test]
fn state_refinement_keeps_the_base_ring_under_an_outline() {
    use karui_host::style_map::state_refinement;
    use karui_tree::OutlineStyle;
    let base = Decl {
        shadow: Some(vec![Shadow { x: 0.0, y: 2.0, blur: 4.0, spread: 0.0, color: Rgba([0.0, 0.0, 0.0, 0.5]).into() }]),
        ring_width: Some(1.0),
        ring_color: Some(Rgba([1.0; 4]).into()),
        ..Default::default()
    };
    let focus = Decl { outline_style: Some(OutlineStyle::Solid), outline_width: Some(2.0), color: Some(Rgba([1.0; 4]).into()), ..Default::default() };
    let s = state_refinement(&base, &focus, &ctx());
    assert_eq!(s.karui_outlines.expect("outlines").len(), 2, "the base ring and the outline");
    assert_eq!(s.box_shadow, None, "the base shadow stays as it is");
    let plain = Decl { opacity: Some(0.5), ..Default::default() };
    assert_eq!(state_refinement(&base, &plain, &ctx()).karui_outlines, None);
}

#[test]
fn sr_only_is_an_invisible_one_px_box_out_of_the_flow() {
    let decl = Decl { sr_only: Some(true), width: Some(Len::Px(16.0)), ..Default::default() };
    let s = base_refinement(&decl, &ctx());
    assert_eq!(s.position, Some(gpui::Position::Absolute));
    assert_eq!((s.size.width, s.size.height), (Some(Length::from(px(1.))), Some(Length::from(px(1.)))));
    assert_eq!((s.overflow.x, s.overflow.y), (Some(gpui::Overflow::Hidden), Some(gpui::Overflow::Hidden)));
    assert_eq!(s.opacity, Some(0.0));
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

// Task 7: var colours and gradient bands.

#[test]
fn var_colours_resolve_against_the_context_variables() {
    use karui_host::style_map::color;
    use karui_tree::{Background, Color};
    let ember: Color = serde_json::from_str(r##"{"var":"--color-ember","fallback":"#ff9a3cff"}"##).unwrap();
    let decl = Decl { background: Some(Background::Color(ember.clone())), border_color: Some(ember), ..Default::default() };
    let mut c = ctx();
    let fallback = base_refinement(&decl, &c);
    assert_eq!(fallback.border_color, Some(color(Rgba([1.0, 154.0 / 255.0, 60.0 / 255.0, 1.0]))));
    std::sync::Arc::make_mut(&mut c.vars).insert("--color-ember".into(), Rgba([0.0, 1.0, 0.0, 1.0]));
    let s = base_refinement(&decl, &c);
    assert_eq!(s.border_color, Some(color(Rgba([0.0, 1.0, 0.0, 1.0]))));
    assert_eq!(s.background, Some(gpui::Fill::from(color(Rgba([0.0, 1.0, 0.0, 1.0])))));
}

#[test]
fn three_stop_bands_split_at_the_stops() {
    use karui_host::gradient::{bands, sample};
    use karui_tree::MixSpace;
    let ink = Rgba([0.06, 0.1, 0.11, 1.0]);
    let mid = Rgba([0.06, 0.1, 0.11, 0.65]);
    let clear = Rgba([0.0; 4]);
    let b = bands(90.0, MixSpace::Srgb, &[(ink, 0.0), (mid, 0.45), (clear, 0.9)]);
    assert_eq!(b.len(), 2);
    assert_eq!(b[0].rect, [0.0, 0.0, 0.45, 1.0]);
    assert_eq!(b[1].rect, [0.45, 0.0, 1.0, 1.0]);
    let near = |got: Rgba, want: Rgba| assert!(got.0.iter().zip(want.0).all(|(a, b)| (a - b).abs() < 1e-3), "{got:?} != {want:?}");
    near(sample(&b, 0.45, 0.5), mid);
    near(sample(&b, 0.0, 0.5), ink);
    near(sample(&b, 0.95, 0.5), clear);
    // Halfway between the second and third stops (67.5%), the alpha is halfway too.
    assert!((sample(&b, 0.675, 0.5).0[3] - 0.325).abs() < 1e-3);
    // Along the vertical axis, `0deg` runs bottom to top.
    let up = bands(0.0, MixSpace::Srgb, &[(ink, 0.0), (mid, 0.25), (clear, 1.0)]);
    assert_eq!(up[0].rect, [0.0, 0.75, 1.0, 1.0]);
    near(sample(&up, 0.5, 0.75), mid);
    // Two stops, or an angle off the axes: one band over the box.
    assert_eq!(bands(160.0, MixSpace::Srgb, &[(ink, 0.0), (clear, 1.0)]).len(), 1);
}

#[test]
fn translate_px_is_a_relative_offset() {
    // `translate-x-4` on a static box: relative, moved by its left inset.
    let s = base_refinement(&Decl { offset_x: Some(16.0), ..Default::default() }, &ctx());
    assert_eq!(s.position, Some(gpui::Position::Relative));
    assert_eq!(s.inset.left, Some(Length::from(px(16.))));
    assert_eq!(s.inset.top, None);
    // HML's switch knob: `absolute top-0.5 left-0.5 translate-x-4`.
    let knob = Decl {
        position: Some(karui_tree::Position::Absolute),
        top: Some(Len::Px(2.0)),
        left: Some(Len::Px(2.0)),
        offset_x: Some(16.0),
        ..Default::default()
    };
    let s = base_refinement(&knob, &ctx());
    assert_eq!(s.position, Some(gpui::Position::Absolute));
    assert_eq!((s.inset.left, s.inset.top), (Some(Length::from(px(18.))), Some(Length::from(px(2.)))));
    // Anchored on the right: the offset comes off the right inset.
    let right = Decl { position: Some(karui_tree::Position::Absolute), right: Some(Len::Px(8.0)), offset_x: Some(4.0), ..Default::default() };
    assert_eq!(base_refinement(&right, &ctx()).inset.right, Some(Length::from(px(4.))));
}
