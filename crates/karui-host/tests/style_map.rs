use gpui::{Display, Length, px};
use karui_host::style_map::{StyleCtx, autofill_columns, base_refinement};
use karui_tree::{Decl, Len, Rgba, Shadow};

fn ctx() -> StyleCtx {
    StyleCtx { rem_px: 16.0, font_fallback: Vec::new(), autofill_cols: 1 }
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
