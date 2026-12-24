//! `Decl`: the style declaration set shared with Task 6's CSS compiler (JSON contract).

use serde::{Deserialize, Serialize};

/// sRGB, components 0-1, serialised as `[r,g,b,a]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba(pub [f32; 4]);

/// A CSS length. `Vw`/`Vh` and `Calc` are resolved by the host at layout, against the viewport
/// (and, for a `Calc` with a percentage, the parent's last laid-out size).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Len {
    Px(f32),
    Pct(f32),
    Vw(f32),
    Vh(f32),
    /// `calc()` of mixed units, as a sum.
    Calc(CalcLen),
    Auto,
    /// `fit-content` (width and height): an auto size that does not stretch.
    Fit,
}

/// `calc(a px + b% + c vw + d vh)`. In JSON a list of single-unit terms,
/// `{"calc":[{"px":-32},{"vw":100}]}`; repeated units add up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CalcLen {
    pub px: f32,
    pub pct: f32,
    pub vw: f32,
    pub vh: f32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum CalcTerm {
    Px(f32),
    Pct(f32),
    Vw(f32),
    Vh(f32),
}

impl Serialize for CalcLen {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let terms: Vec<CalcTerm> = [
            (self.px, CalcTerm::Px as fn(f32) -> CalcTerm),
            (self.pct, CalcTerm::Pct),
            (self.vw, CalcTerm::Vw),
            (self.vh, CalcTerm::Vh),
        ]
        .into_iter()
        .filter(|(n, _)| *n != 0.0)
        .map(|(n, f)| f(n))
        .collect();
        terms.serialize(s)
    }
}

impl<'de> Deserialize<'de> for CalcLen {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<CalcLen, D::Error> {
        let mut out = CalcLen::default();
        for term in Vec::<CalcTerm>::deserialize(d)? {
            match term {
                CalcTerm::Px(n) => out.px += n,
                CalcTerm::Pct(n) => out.pct += n,
                CalcTerm::Vw(n) => out.vw += n,
                CalcTerm::Vh(n) => out.vh += n,
            }
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Display {
    Flex,
    Grid,
    Block,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Position {
    Relative,
    Absolute,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlexDirection {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
    Between,
    /// `align-items` / `align-self: baseline`.
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Overflow {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// `white-space`. Inherited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhiteSpace {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "nowrap")]
    Nowrap,
    #[serde(rename = "pre")]
    Pre,
    #[serde(rename = "pre-wrap")]
    PreWrap,
    #[serde(rename = "pre-line")]
    PreLine,
}

/// `text-transform`, applied to the text before shaping. Inherited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextTransform {
    Uppercase,
    Lowercase,
    None,
}

/// `font-variant-numeric`. Inherited (through GPUI's text style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FontVariantNumeric {
    #[serde(rename = "normal")]
    Normal,
    /// GPUI's `tnum` font feature.
    #[serde(rename = "tabular-nums")]
    TabularNums,
}

/// `overflow-wrap`. Inherited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverflowWrap {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "anywhere")]
    Anywhere,
    #[serde(rename = "break-word")]
    BreakWord,
}

/// `outline-style`: an outline draws only when solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutlineStyle {
    Solid,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BorderStyle {
    Solid,
    Dashed,
}

/// `list-style-type` other than `none`. Inherited (an `li` draws the marker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListStyle {
    Disc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cursor {
    Default,
    Pointer,
    NotAllowed,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppRegion {
    Drag,
    NoDrag,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GridCols {
    Repeat(u16),
    AutoFill { min_px: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Background {
    Color(Rgba),
    Linear { angle: f32, from: Rgba, to: Rgba },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
}

macro_rules! decl {
    ($($(#[$m:meta])* $f:ident : $t:ty),* $(,)?) => {
        /// Every field is optional; `merge_from` overlays the fields set in another decl.
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct Decl {
            $(
                $(#[$m])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $f: Option<$t>,
            )*
        }

        impl Decl {
            /// Overlays every field set in `other` onto `self`.
            pub fn merge_from(&mut self, other: &Decl) {
                $( if other.$f.is_some() { self.$f = other.$f.clone(); } )*
            }

            pub fn is_empty(&self) -> bool {
                true $( && self.$f.is_none() )*
            }

            /// Clears every field that `other` sets (a later rule that overrides them).
            pub fn clear_set_in(&mut self, other: &Decl) {
                $( if other.$f.is_some() { self.$f = None; } )*
            }
        }
    };
}

decl! {
    // Layout and box.
    display: Display,
    position: Position,
    top: Len,
    right: Len,
    bottom: Len,
    left: Len,
    flex_direction: FlexDirection,
    flex_wrap: bool,
    flex_grow: f32,
    flex_shrink: f32,
    flex_basis: Len,
    align_items: Align,
    align_self: Align,
    justify_content: Align,
    column_gap: Len,
    row_gap: Len,
    grid_cols: GridCols,
    /// `grid-area: <row> / <column>` start lines (items with the same lines stack in one cell).
    grid_row: i16,
    grid_column: i16,
    width: Len,
    height: Len,
    min_width: Len,
    min_height: Len,
    max_width: Len,
    max_height: Len,
    aspect_ratio: f32,
    margin_top: Len,
    margin_right: Len,
    margin_bottom: Len,
    margin_left: Len,
    padding_top: Len,
    padding_right: Len,
    padding_bottom: Len,
    padding_left: Len,
    overflow_x: Overflow,
    overflow_y: Overflow,
    border_top_width: f32,
    border_right_width: f32,
    border_bottom_width: f32,
    border_left_width: f32,
    border_color: Rgba,
    border_style: BorderStyle,
    radius: f32,
    /// `divide-y`: a top border of this width on every element child but the first.
    divide_y: f32,
    divide_color: Rgba,
    // Paint and effects.
    background: Background,
    shadow: Vec<Shadow>,
    ring_width: f32,
    ring_color: Rgba,
    /// An outline is drawn as a spread shadow, like `ring`, reaching `offset + width` out.
    outline_width: f32,
    outline_color: Rgba,
    outline_offset: f32,
    outline_style: OutlineStyle,
    opacity: f32,
    // Text.
    color: Rgba,
    font_family: Vec<String>,
    font_size: f32,
    font_weight: u16,
    line_height: Len,
    leading: Len,
    text_align: TextAlign,
    white_space: WhiteSpace,
    text_transform: TextTransform,
    font_variant_numeric: FontVariantNumeric,
    overflow_wrap: OverflowWrap,
    list_style: ListStyle,
    truncate: bool,
    line_clamp: u32,
    underline: bool,
    // Interaction and misc.
    cursor: Cursor,
    pointer_events_none: bool,
    visibility_hidden: bool,
    grayscale: f32,
    object_fit_cover: bool,
    /// `object-position` as [x%, y%] of the slack (50, 50 is centred).
    object_position: [f32; 2],
    z_index: i32,
    translate_y_pct: f32,
    app_region: AppRegion,
    select_text: bool,
    /// `user-select: all` (a click selects the whole text; read by the text selection).
    select_all: bool,
    /// `accent-color`, for checkboxes, radios and ranges.
    accent_color: Rgba,
}
