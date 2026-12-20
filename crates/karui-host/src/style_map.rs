//! `Decl` (the compiled Tailwind subset) -> `gpui::StyleRefinement`.
//!
//! Dropped on purpose in the spike: `backdrop-blur`, `letter-spacing`, transitions and
//! animations (the style compiler lists them in `karui-styles.report.txt`).

use gpui::{
    AbsoluteLength, AlignContent, AlignItems, BoxShadow, CursorStyle, DefiniteLength,
    FlexDirection, FlexWrap, Fill, GridTemplate, GridTemplateMinSize, Hsla, Length, Overflow,
    Position, Rgba, StyleRefinement, TextAlign, TextOverflow, UnderlineStyle, Visibility,
    WhiteSpace, FontWeight, point, px, relative,
};
use karui_tree as kt;
use karui_tree::{Decl, Len};

/// What the mapping needs besides the decl.
#[derive(Clone, Debug)]
pub struct StyleCtx {
    /// The window's rem size.
    pub rem_px: f32,
    /// The font families the text system has; `font_family` picks the first one of these.
    pub font_fallback: Vec<String>,
    /// The column count an `auto-fill` grid gets this frame.
    pub autofill_cols: u16,
}

impl Default for StyleCtx {
    fn default() -> Self {
        StyleCtx { rem_px: 16.0, font_fallback: Vec::new(), autofill_cols: 1 }
    }
}

/// The CSS rule for `repeat(auto-fill, minmax(min, 1fr))`: as many columns as fit.
pub fn autofill_columns(width_px: f32, min_px: f32, gap_px: f32) -> u16 {
    let fit = ((width_px + gap_px) / (min_px + gap_px)).floor();
    if fit.is_finite() && fit >= 1.0 { fit.min(u16::MAX as f32) as u16 } else { 1 }
}

/// Used when no family in the decl is installed.
pub const SYSTEM_FONT: &str = ".SystemUIFont";

pub fn color(c: kt::Rgba) -> Hsla {
    let [r, g, b, a] = c.0;
    Rgba { r, g, b, a }.into()
}

fn length(l: Len) -> Length {
    match l {
        Len::Px(v) => px(v).into(),
        Len::Pct(p) => relative(p / 100.0).into(),
        Len::Auto => Length::Auto,
    }
}

/// `auto` has no definite form; it counts as 0 (padding, gaps).
fn definite(l: Len) -> DefiniteLength {
    match l {
        Len::Px(v) => px(v).into(),
        Len::Pct(p) => relative(p / 100.0),
        Len::Auto => px(0.).into(),
    }
}

fn width(v: f32) -> AbsoluteLength {
    px(v).into()
}

fn align_items(a: kt::Align) -> AlignItems {
    match a {
        kt::Align::Start => AlignItems::FlexStart,
        kt::Align::Center => AlignItems::Center,
        kt::Align::End => AlignItems::FlexEnd,
        kt::Align::Stretch | kt::Align::Between => AlignItems::Stretch,
    }
}

fn justify(a: kt::Align) -> AlignContent {
    match a {
        kt::Align::Start => AlignContent::FlexStart,
        kt::Align::Center => AlignContent::Center,
        kt::Align::End => AlignContent::FlexEnd,
        kt::Align::Stretch => AlignContent::Stretch,
        kt::Align::Between => AlignContent::SpaceBetween,
    }
}

fn overflow(o: kt::Overflow) -> Overflow {
    match o {
        kt::Overflow::Visible => Overflow::Visible,
        kt::Overflow::Hidden => Overflow::Hidden,
        kt::Overflow::Scroll => Overflow::Scroll,
    }
}

/// The px value of a definite length (what `translateY(%)` and the grid math need).
pub fn px_of(l: Option<Len>) -> Option<f32> {
    match l {
        Some(Len::Px(v)) => Some(v),
        _ => None,
    }
}

/// Maps one decl to a refinement. Hover/focus variants are not handled here.
pub fn base_refinement(decl: &Decl, ctx: &StyleCtx) -> StyleRefinement {
    let mut s = StyleRefinement::default();

    // Layout and box.
    s.display = decl.display.map(|d| match d {
        kt::Display::Flex => gpui::Display::Flex,
        kt::Display::Grid => gpui::Display::Grid,
        kt::Display::Block => gpui::Display::Block,
        kt::Display::None => gpui::Display::None,
    });
    // `fixed` becomes `absolute`: the view lifts a fixed node into the window-sized overlay.
    s.position = decl.position.map(|p| match p {
        kt::Position::Relative => Position::Relative,
        kt::Position::Absolute | kt::Position::Fixed => Position::Absolute,
    });
    s.inset.top = decl.top.map(length);
    s.inset.right = decl.right.map(length);
    s.inset.bottom = decl.bottom.map(length);
    s.inset.left = decl.left.map(length);
    s.flex_direction = decl.flex_direction.map(|d| match d {
        kt::FlexDirection::Row => FlexDirection::Row,
        kt::FlexDirection::Column => FlexDirection::Column,
    });
    s.flex_wrap = decl.flex_wrap.map(|w| if w { FlexWrap::Wrap } else { FlexWrap::NoWrap });
    s.flex_grow = decl.flex_grow;
    s.flex_shrink = decl.flex_shrink;
    s.align_items = decl.align_items.map(align_items);
    s.align_self = decl.align_self.map(align_items);
    s.justify_content = decl.justify_content.map(justify);
    s.gap.width = decl.column_gap.map(definite);
    s.gap.height = decl.row_gap.map(definite);
    s.grid_cols = decl.grid_cols.map(|g| match g {
        kt::GridCols::Repeat(n) => GridTemplate { repeat: n, min_size: GridTemplateMinSize::Zero },
        kt::GridCols::AutoFill { .. } => {
            GridTemplate { repeat: ctx.autofill_cols.max(1), min_size: GridTemplateMinSize::Zero }
        }
    });
    s.size.width = decl.width.map(length);
    s.size.height = decl.height.map(length);
    s.min_size.width = decl.min_width.map(length);
    s.min_size.height = decl.min_height.map(length);
    s.max_size.width = decl.max_width.map(length);
    s.max_size.height = decl.max_height.map(length);
    s.aspect_ratio = decl.aspect_ratio;
    s.margin.top = decl.margin_top.map(length);
    s.margin.right = decl.margin_right.map(length);
    s.margin.bottom = decl.margin_bottom.map(length);
    s.margin.left = decl.margin_left.map(length);
    s.padding.top = decl.padding_top.map(definite);
    s.padding.right = decl.padding_right.map(definite);
    s.padding.bottom = decl.padding_bottom.map(definite);
    s.padding.left = decl.padding_left.map(definite);
    s.border_widths.top = decl.border_top_width.map(width);
    s.border_widths.right = decl.border_right_width.map(width);
    s.border_widths.bottom = decl.border_bottom_width.map(width);
    s.border_widths.left = decl.border_left_width.map(width);
    s.border_color = decl.border_color.map(color);
    if let Some(r) = decl.radius {
        let r = width(r);
        s.corner_radii.top_left = Some(r);
        s.corner_radii.top_right = Some(r);
        s.corner_radii.bottom_left = Some(r);
        s.corner_radii.bottom_right = Some(r);
    }

    // `translateY(p%)` of a box with a definite height is a margin shift (CSS moves the box
    // without affecting layout; this is the closest GPUI has).
    if let (Some(pct), Some(h)) = (decl.translate_y_pct, px_of(decl.height)) {
        let base = px_of(decl.margin_top).unwrap_or(0.0);
        s.margin.top = Some(px(base + h * pct / 100.0).into());
    }

    // Paint and effects.
    s.background = decl.background.map(|b| match b {
        kt::Background::Color(c) => Fill::from(color(c)),
        kt::Background::Linear { angle, from, to } => Fill::Color(gpui::linear_gradient(
            angle,
            gpui::linear_color_stop(color(from), 0.0),
            gpui::linear_color_stop(color(to), 1.0),
        )),
    });
    let mut shadows: Vec<BoxShadow> = decl
        .shadow
        .iter()
        .flatten()
        .map(|sh| BoxShadow {
            color: color(sh.color),
            offset: point(px(sh.x), px(sh.y)),
            blur_radius: px(sh.blur),
            spread_radius: px(sh.spread),
            inset: false,
        })
        .collect();
    if let Some(ring) = decl.ring_width {
        // Tailwind's ring colour defaults to currentColor.
        if let Some(c) = decl.ring_color.or(decl.color) {
            shadows.push(BoxShadow {
                color: color(c),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(ring),
                inset: false,
            });
        }
    }
    if decl.shadow.is_some() || !shadows.is_empty() {
        s.box_shadow = Some(shadows);
    }
    s.opacity = decl.opacity;
    s.visibility = decl.visibility_hidden.map(|hidden| if hidden { Visibility::Hidden } else { Visibility::Visible });
    s.mouse_cursor = decl.cursor.map(|c| match c {
        kt::Cursor::Default => CursorStyle::Arrow,
        kt::Cursor::Pointer => CursorStyle::PointingHand,
        kt::Cursor::NotAllowed => CursorStyle::OperationNotAllowed,
        kt::Cursor::Text => CursorStyle::IBeam,
    });

    // Text.
    let t = &mut s.text;
    t.color = decl.color.map(color);
    if let Some(families) = &decl.font_family {
        t.font_family = Some(pick_family(families, &ctx.font_fallback).into());
    }
    t.font_size = decl.font_size.map(|v| px(v).into());
    t.font_weight = decl.font_weight.map(|w| FontWeight(w as f32));
    // `leading-*` overrides `line-height`.
    t.line_height = match (decl.leading, decl.line_height) {
        (Some(l), _) | (None, Some(l)) => match l {
            Len::Auto => None,
            l => Some(definite(l)),
        },
        _ => None,
    };
    t.text_align = decl.text_align.map(|a| match a {
        kt::TextAlign::Left => TextAlign::Left,
        kt::TextAlign::Center => TextAlign::Center,
        kt::TextAlign::Right => TextAlign::Right,
    });
    if decl.nowrap == Some(true) || decl.truncate == Some(true) {
        t.white_space = Some(WhiteSpace::Nowrap);
    }
    if decl.truncate == Some(true) {
        t.text_overflow = Some(TextOverflow::Truncate("…".into()));
    }
    if let Some(n) = decl.line_clamp {
        t.line_clamp = Some(n as usize);
    }
    if decl.underline == Some(true) {
        t.underline = Some(UnderlineStyle { thickness: px(1.), ..Default::default() });
    }

    // Overflow goes last: `truncate` and `line-clamp` imply `overflow: hidden` unless the decl
    // says otherwise, and the view applies `overflow_*_scroll` after this (it writes base_style).
    let implied = (decl.truncate == Some(true) || decl.line_clamp.is_some()).then_some(Overflow::Hidden);
    s.overflow.x = decl.overflow_x.map(overflow).or(implied);
    s.overflow.y = decl.overflow_y.map(overflow).or(implied);
    s
}

/// The first family the text system has; generic names and no match use the system font.
fn pick_family(wanted: &[String], installed: &[String]) -> String {
    wanted
        .iter()
        .find(|name| installed.iter().any(|have| have == *name))
        .cloned()
        .unwrap_or_else(|| SYSTEM_FONT.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_falls_back_to_system() {
        let wanted = vec!["Inter".to_owned(), "Noto Sans".to_owned(), "sans-serif".to_owned()];
        assert_eq!(pick_family(&wanted, &["Noto Sans".to_owned()]), "Noto Sans");
        assert_eq!(pick_family(&wanted, &[]), SYSTEM_FONT);
    }
}
