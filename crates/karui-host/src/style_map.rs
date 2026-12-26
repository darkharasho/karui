//! `Decl` (the compiled Tailwind subset) -> `gpui::StyleRefinement`.
//!
//! Dropped on purpose: `backdrop-blur`, `letter-spacing` (the style compiler lists them in
//! `karui-styles.report.txt`). Transitions and animations are worked out per frame by
//! [`crate::animate`], which hands this mapping a decl with the animated values in.
//!
//! Colours are resolved here, at styling time, against the page's CSS variables
//! ([`StyleCtx::vars`]), so a var or mix colour follows `documentElement.style.setProperty` on the
//! next frame (the style table's cache holds the unresolved forms).

use std::cell::Cell;
use std::sync::{Arc, LazyLock};

use gpui::{
    AbsoluteLength, AlignContent, AlignItems, BorderStyle, BoxShadow, CursorStyle, DefiniteLength,
    FlexDirection, FlexWrap, Fill, FontFeatures, GridLocation, GridPlacement, GridTemplate,
    GridTemplateMinSize, Hsla, Length, Overflow, Position, Rgba, StyleRefinement, TextAlign,
    TextOverflow, TextStyleRefinement, UnderlineStyle, Visibility, WhiteSpace, FontWeight, point, px, relative,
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
    /// The window's inner size (CSS px), for `vw` / `vh` lengths.
    pub viewport: (f32, f32),
    /// Set when a length read `viewport` (a piece built with it follows window resizes).
    pub viewport_read: Cell<bool>,
    /// The parent's last laid-out size, for a `calc()` that adds a percentage to px.
    pub parent_size: Option<(f32, f32)>,
    /// The page's colour variables (`["v", ...]` ops), for var and mix colours.
    pub vars: Arc<kt::Vars>,
}

impl Default for StyleCtx {
    fn default() -> Self {
        StyleCtx {
            rem_px: 16.0,
            font_fallback: Vec::new(),
            viewport: (0.0, 0.0),
            viewport_read: Cell::new(false),
            parent_size: None,
            vars: Arc::default(),
        }
    }
}

/// Which parent size a percentage refers to: the width (also for margins and padding, as in
/// CSS) or the height.
#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

/// The CSS rule for `repeat(auto-fill, minmax(min, 1fr))`: as many columns as fit. (Taffy lays
/// the grid out itself; tests check its layout against this.)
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

/// A table colour now: var and mix forms resolved against the page's variables.
pub fn paint(c: &kt::Color, ctx: &StyleCtx) -> Hsla {
    color(c.resolve(&ctx.vars))
}

pub(crate) fn color_space(space: kt::MixSpace) -> gpui::ColorSpace {
    match space {
        kt::MixSpace::Srgb => gpui::ColorSpace::Srgb,
        kt::MixSpace::Oklab => gpui::ColorSpace::Oklab,
    }
}

/// The node's `background-image` as its GPUI background, when GPUI can draw it there: one layer of
/// two stops and no `background-color` under it. Anything else is painted by the view's gradient
/// overlay (crate::gradient).
fn single_gradient(decl: &Decl, ctx: &StyleCtx) -> Option<Fill> {
    let [layer] = decl.background_image.as_deref()? else { return None };
    if decl.background.is_some() {
        return None;
    }
    let [(from, a), (to, b)] = layer.stops_for(decl, &ctx.vars)[..] else { return None };
    Some(Fill::Color(
        gpui::linear_gradient(layer.angle, gpui::linear_color_stop(color(from), a), gpui::linear_color_stop(color(to), b))
            .color_space(color_space(layer.space)),
    ))
}

/// `fit-content` is an auto size here; the view keeps the box from stretching.
fn length(l: Len, ctx: &StyleCtx, axis: Axis) -> Length {
    match l {
        Len::Auto | Len::Fit => Length::Auto,
        l => definite(l, ctx, axis).into(),
    }
}

/// `auto` has no definite form; it counts as 0 (padding, gaps). Viewport units resolve against
/// the window; a `calc()` mixing a percentage with px against the parent's last size (the
/// percentage alone before the parent was first laid out).
fn definite(l: Len, ctx: &StyleCtx, axis: Axis) -> DefiniteLength {
    let (vw, vh) = ctx.viewport;
    match l {
        Len::Px(v) => px(v).into(),
        Len::Pct(p) => relative(p / 100.0),
        Len::Vw(v) => {
            ctx.viewport_read.set(true);
            px(vw * v / 100.0).into()
        }
        Len::Vh(v) => {
            ctx.viewport_read.set(true);
            px(vh * v / 100.0).into()
        }
        Len::Calc(c) => {
            if c.vw != 0.0 || c.vh != 0.0 {
                ctx.viewport_read.set(true);
            }
            let abs = c.px + vw * c.vw / 100.0 + vh * c.vh / 100.0;
            match ctx.parent_size {
                _ if c.pct == 0.0 => px(abs).into(),
                _ if abs == 0.0 => relative(c.pct / 100.0),
                Some((w, h)) => px(abs + c.pct / 100.0 * if matches!(axis, Axis::X) { w } else { h }).into(),
                None => relative(c.pct / 100.0),
            }
        }
        Len::Auto | Len::Fit => px(0.).into(),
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
        kt::Align::Baseline => AlignItems::Baseline,
    }
}

fn justify(a: kt::Align) -> AlignContent {
    match a {
        kt::Align::Start | kt::Align::Baseline => AlignContent::FlexStart,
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

/// Whether `decl` sets anything the box shadows are made of.
fn sets_shadows(decl: &Decl) -> bool {
    decl.shadow.is_some()
        || decl.ring_width.is_some()
        || decl.ring_color.is_some()
        || decl.outline_style.is_some()
        || decl.outline_width.is_some()
        || decl.outline_color.is_some()
        || decl.outline_offset.is_some()
}

/// The box shadows of `decl`: its own, then the ring and the outline as spread shadows (the
/// outline reaching `offset + width` out, where the outline's outer edge is).
fn shadows_of(decl: &Decl, ctx: &StyleCtx) -> Vec<BoxShadow> {
    let spread = |width: f32, c: &kt::Color| BoxShadow {
        color: paint(c, ctx),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: false,
    };
    let mut shadows: Vec<BoxShadow> = decl
        .shadow
        .iter()
        .flatten()
        .map(|sh| BoxShadow {
            color: paint(&sh.color, ctx),
            offset: point(px(sh.x), px(sh.y)),
            blur_radius: px(sh.blur),
            spread_radius: px(sh.spread),
            inset: false,
        })
        .collect();
    // Tailwind's ring colour and the outline colour default to currentColor.
    if let (Some(ring), Some(c)) = (decl.ring_width, decl.ring_color.as_ref().or(decl.color.as_ref())) {
        shadows.push(spread(ring, c));
    }
    if decl.outline_style == Some(kt::OutlineStyle::Solid)
        && let Some(c) = decl.outline_color.as_ref().or(decl.color.as_ref())
    {
        // `outline-style` alone gets the CSS initial width, `medium`.
        let reach = decl.outline_width.unwrap_or(3.0) + decl.outline_offset.unwrap_or(0.0);
        if reach > 0.0 {
            shadows.push(spread(reach, c));
        }
    }
    shadows
}

/// The refinement of a GPUI-state variant (`hover:`, `focus:` ...) laid over a node whose decl is
/// `base`. GPUI replaces the whole shadow list, so a state that touches shadows, the ring or the
/// outline gets the list of `base` and `state` together.
pub fn state_refinement(base: &Decl, state: &Decl, ctx: &StyleCtx) -> StyleRefinement {
    let mut s = base_refinement(state, ctx);
    if sets_shadows(state) || state.offset_x.is_some() || state.offset_y.is_some() {
        let mut both = base.clone();
        both.merge_from(state);
        if sets_shadows(state) {
            s.box_shadow = Some(shadows_of(&both, ctx));
        }
        // The offset moves the base's own insets.
        apply_offset(&mut s, &both);
    }
    s
}

/// `translate-x/y` in px as a relative offset (D1): the box moves by it without moving the boxes
/// around it. It is added to a px inset on the same side (or taken from the opposite one); a box
/// with a percentage inset there is not moved along that axis.
fn apply_offset(s: &mut StyleRefinement, decl: &Decl) {
    let (dx, dy) = (decl.offset_x.unwrap_or(0.0), decl.offset_y.unwrap_or(0.0));
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    if decl.position.is_none() {
        s.position = Some(Position::Relative);
    }
    let shift = |start: &mut Option<Length>, end: &mut Option<Length>, from: Option<Len>, to: Option<Len>, d: f32| {
        if d == 0.0 {
            return;
        }
        match (from, to) {
            (Some(Len::Px(v)), _) => *start = Some(px(v + d).into()),
            (None | Some(Len::Auto), Some(Len::Px(v))) => *end = Some(px(v - d).into()),
            (None | Some(Len::Auto), None | Some(Len::Auto)) => *start = Some(px(d).into()),
            _ => {}
        }
    };
    shift(&mut s.inset.left, &mut s.inset.right, decl.left, decl.right, dx);
    shift(&mut s.inset.top, &mut s.inset.bottom, decl.top, decl.bottom, dy);
}

static TABULAR_NUMS: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

/// Maps one decl to a refinement. Hover/focus variants are not handled here (see
/// [`state_refinement`]).
pub fn base_refinement(decl: &Decl, ctx: &StyleCtx) -> StyleRefinement {
    let mut s = StyleRefinement::default();
    let (x, y) = (Axis::X, Axis::Y);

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
    s.inset.top = decl.top.map(|l| length(l, ctx, y));
    s.inset.right = decl.right.map(|l| length(l, ctx, x));
    s.inset.bottom = decl.bottom.map(|l| length(l, ctx, y));
    s.inset.left = decl.left.map(|l| length(l, ctx, x));
    s.flex_direction = decl.flex_direction.map(|d| match d {
        kt::FlexDirection::Row => FlexDirection::Row,
        kt::FlexDirection::Column => FlexDirection::Column,
    });
    s.flex_wrap = decl.flex_wrap.map(|w| if w { FlexWrap::Wrap } else { FlexWrap::NoWrap });
    s.flex_grow = decl.flex_grow;
    s.flex_shrink = decl.flex_shrink;
    s.flex_basis = decl.flex_basis.map(|l| length(l, ctx, x));
    s.align_items = decl.align_items.map(align_items);
    s.align_self = decl.align_self.map(align_items);
    s.justify_content = decl.justify_content.map(justify);
    s.gap.width = decl.column_gap.map(|l| definite(l, ctx, x));
    s.gap.height = decl.row_gap.map(|l| definite(l, ctx, y));
    s.grid_cols = decl.grid_cols.map(|g| match g {
        kt::GridCols::Repeat(n) => GridTemplate { repeat: n, min_size: GridTemplateMinSize::Zero },
        // Taffy lays out the auto-fill repetition (`grid_cols_auto_fill`), so the column count
        // follows the grid's width in the same layout.
        kt::GridCols::AutoFill { .. } => GridTemplate { repeat: 1, min_size: GridTemplateMinSize::Zero },
    });
    s.grid_cols_auto_fill = match decl.grid_cols {
        Some(kt::GridCols::AutoFill { min_px }) => Some(px(min_px)),
        _ => None,
    };
    if decl.grid_row.is_some() || decl.grid_column.is_some() {
        let line = |l: Option<i16>| l.map_or(GridPlacement::Auto, GridPlacement::Line);
        s.grid_location = Some(GridLocation {
            row: line(decl.grid_row)..GridPlacement::Auto,
            column: line(decl.grid_column)..GridPlacement::Auto,
        });
    }
    s.size.width = decl.width.map(|l| length(l, ctx, x));
    s.size.height = decl.height.map(|l| length(l, ctx, y));
    s.min_size.width = decl.min_width.map(|l| length(l, ctx, x));
    s.min_size.height = decl.min_height.map(|l| length(l, ctx, y));
    s.max_size.width = decl.max_width.map(|l| length(l, ctx, x));
    s.max_size.height = decl.max_height.map(|l| length(l, ctx, y));
    // `overflow-wrap: anywhere / break-word`: the box may shrink below its longest word (GPUI
    // already breaks a word that does not fit the line).
    if matches!(decl.overflow_wrap, Some(kt::OverflowWrap::Anywhere | kt::OverflowWrap::BreakWord))
        && s.min_size.width.is_none()
    {
        s.min_size.width = Some(px(0.).into());
    }
    s.aspect_ratio = decl.aspect_ratio;
    s.margin.top = decl.margin_top.map(|l| length(l, ctx, x));
    s.margin.right = decl.margin_right.map(|l| length(l, ctx, x));
    s.margin.bottom = decl.margin_bottom.map(|l| length(l, ctx, x));
    s.margin.left = decl.margin_left.map(|l| length(l, ctx, x));
    s.padding.top = decl.padding_top.map(|l| definite(l, ctx, x));
    s.padding.right = decl.padding_right.map(|l| definite(l, ctx, x));
    s.padding.bottom = decl.padding_bottom.map(|l| definite(l, ctx, x));
    s.padding.left = decl.padding_left.map(|l| definite(l, ctx, x));
    s.border_widths.top = decl.border_top_width.map(width);
    s.border_widths.right = decl.border_right_width.map(width);
    s.border_widths.bottom = decl.border_bottom_width.map(width);
    s.border_widths.left = decl.border_left_width.map(width);
    s.border_color = decl.border_color.as_ref().map(|c| paint(c, ctx));
    s.border_style = decl.border_style.map(|b| match b {
        kt::BorderStyle::Solid => BorderStyle::Solid,
        kt::BorderStyle::Dashed => BorderStyle::Dashed,
    });
    if let Some(r) = decl.radius {
        let r = width(r);
        s.corner_radii.top_left = Some(r);
        s.corner_radii.top_right = Some(r);
        s.corner_radii.bottom_left = Some(r);
        s.corner_radii.bottom_right = Some(r);
    }

    apply_offset(&mut s, decl);

    // `translateY(p%)` of a box with a definite height is a margin shift (CSS moves the box
    // without affecting layout; this is the closest GPUI has).
    if let (Some(pct), Some(h)) = (decl.translate_y_pct, px_of(decl.height)) {
        let base = px_of(decl.margin_top).unwrap_or(0.0);
        s.margin.top = Some(px(base + h * pct / 100.0).into());
    }

    // Paint and effects.
    s.background = match &decl.background {
        Some(kt::Background::Color(c)) => Some(Fill::from(paint(c, ctx))),
        None => single_gradient(decl, ctx),
    };
    if sets_shadows(decl) {
        s.box_shadow = Some(shadows_of(decl, ctx));
    }
    s.opacity = decl.opacity;
    // Blur sigmas in px (GPUI draws nothing for zero, which a later `blur-none` sets).
    s.backdrop_blur = decl.backdrop_blur.map(|sigma| px(sigma.max(0.0)));
    s.blur = decl.blur.map(|sigma| px(sigma.max(0.0)));
    s.visibility = decl.visibility_hidden.map(|hidden| if hidden { Visibility::Hidden } else { Visibility::Visible });
    s.mouse_cursor = decl.cursor.map(|c| match c {
        kt::Cursor::Default => CursorStyle::Arrow,
        kt::Cursor::Pointer => CursorStyle::PointingHand,
        kt::Cursor::NotAllowed => CursorStyle::OperationNotAllowed,
        kt::Cursor::Text => CursorStyle::IBeam,
    });

    s.text = text_refinement(decl, ctx);

    // Overflow goes last: `truncate` and `line-clamp` imply `overflow: hidden` unless the decl
    // says otherwise, and the view applies `overflow_*_scroll` after this (it writes base_style).
    let implied = (decl.truncate == Some(true) || decl.line_clamp.is_some()).then_some(Overflow::Hidden);
    s.overflow.x = decl.overflow_x.map(overflow).or(implied);
    s.overflow.y = decl.overflow_y.map(overflow).or(implied);
    s
}

/// The text part of a node's style: what GPUI's text style passes on to its children.
pub(crate) fn text_refinement(decl: &Decl, ctx: &StyleCtx) -> TextStyleRefinement {
    let y = Axis::Y;
    let mut text = TextStyleRefinement::default();
    let t = &mut text;
    t.color = decl.color.as_ref().map(|c| paint(c, ctx));
    if let Some(families) = &decl.font_family {
        t.font_family = Some(pick_family(families, &ctx.font_fallback).into());
    }
    t.font_size = decl.font_size.map(|v| px(v).into());
    t.font_weight = decl.font_weight.map(|w| FontWeight(w as f32));
    // `leading-*` overrides `line-height`.
    t.line_height = match (decl.leading, decl.line_height) {
        (Some(l), _) | (None, Some(l)) => match l {
            Len::Auto | Len::Fit => None,
            l => Some(definite(l, ctx, y)),
        },
        _ => None,
    };
    t.text_align = decl.text_align.map(|a| match a {
        kt::TextAlign::Left => TextAlign::Left,
        kt::TextAlign::Center => TextAlign::Center,
        kt::TextAlign::Right => TextAlign::Right,
    });
    t.white_space = decl.white_space.map(|w| match w {
        kt::WhiteSpace::Nowrap | kt::WhiteSpace::Pre => WhiteSpace::Nowrap,
        kt::WhiteSpace::Normal | kt::WhiteSpace::PreWrap | kt::WhiteSpace::PreLine => WhiteSpace::Normal,
    });
    if decl.truncate == Some(true) {
        t.white_space = Some(WhiteSpace::Nowrap);
    }
    t.font_features = decl.font_variant_numeric.map(|f| match f {
        kt::FontVariantNumeric::TabularNums => TABULAR_NUMS.clone(),
        kt::FontVariantNumeric::Normal => FontFeatures::default(),
    });
    if decl.truncate == Some(true) {
        t.text_overflow = Some(TextOverflow::Truncate("…".into()));
    }
    if let Some(n) = decl.line_clamp {
        t.line_clamp = Some(n as usize);
    }
    if decl.underline == Some(true) {
        t.underline = Some(UnderlineStyle { thickness: px(1.), ..Default::default() });
    }
    text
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
