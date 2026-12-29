//! `Decl`: the style declaration set shared with Task 6's CSS compiler (JSON contract).

use serde::{Deserialize, Serialize};

use crate::{Color, MixSpace, Vars};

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
    /// Scrolls as `Scroll` does; its scrollbar takes space only while the content overflows.
    Auto,
}

impl Overflow {
    /// Whether the box is a scroll container.
    pub fn scrolls(self) -> bool {
        matches!(self, Overflow::Scroll | Overflow::Auto)
    }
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

/// `background-color` (gradients are `background_image`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Background {
    Color(Color),
}

/// One `linear-gradient()` layer of `background-image`. `angle` is CSS's (0 points up, 90
/// right); stops are at percentages along the gradient line. In JSON `stops` is a list, or
/// `"tw"` for Tailwind's `bg-gradient-to-*`, whose stops are the element's `gradient_from` /
/// `gradient_via` / `gradient_to` (see [`Gradient::stops_for`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gradient {
    pub angle: f32,
    #[serde(default)]
    pub space: MixSpace,
    pub stops: GradientStops,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GradientStops {
    List(Vec<GradientStop>),
    Named(NamedStops),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NamedStops {
    /// Tailwind's `--tw-gradient-from` / `-via` / `-to`, from the element's classes.
    #[serde(rename = "tw")]
    Tailwind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GradientStop {
    pub color: Color,
    /// Percent along the gradient line (0-100).
    pub at: f32,
}

impl Gradient {
    /// The layer's stops as (colour, fraction 0-1) for an element whose decl is `decl`, with the
    /// page's variables. Tailwind's stops are from at 0, via at 0.5 (when set) and to at 1; an
    /// unset end is transparent, as Tailwind's `@property` initial values are.
    pub fn stops_for(&self, decl: &Decl, vars: &Vars) -> Vec<(Rgba, f32)> {
        match &self.stops {
            GradientStops::List(list) => list.iter().map(|s| (s.color.resolve(vars), s.at / 100.0)).collect(),
            GradientStops::Named(NamedStops::Tailwind) => {
                let at = |c: &Option<Color>| c.as_ref().unwrap_or(&Color::TRANSPARENT).resolve(vars);
                let mut out = vec![(at(&decl.gradient_from), 0.0)];
                if let Some(via) = &decl.gradient_via {
                    out.push((via.resolve(vars), 0.5));
                }
                out.push((at(&decl.gradient_to), 1.0));
                out
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// A CSS timing function: a keyword (JSON `"ease-out"`) or an exact `cubic-bezier()` (JSON
/// `{"cubicBezier":[x1,y1,x2,y2]}`, Tailwind's own curves among them).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Ease {
    #[serde(rename = "linear")]
    Linear,
    #[default]
    #[serde(rename = "ease")]
    Ease,
    #[serde(rename = "ease-in")]
    EaseIn,
    #[serde(rename = "ease-out")]
    EaseOut,
    #[serde(rename = "ease-in-out")]
    EaseInOut,
    #[serde(rename = "cubicBezier")]
    CubicBezier([f32; 4]),
}

/// What the host can transition. `Offset` is the relative offset (`offset_x` / `offset_y`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionProp {
    Opacity,
    Color,
    BackgroundColor,
    BorderColor,
    Width,
    Offset,
}

/// `transition-*`. Each part comes from its own longhand (`transition-colors` sets all three,
/// `duration-300` only `ms`), so decls merge it part by part (see [`Decl::merge_from`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<Vec<TransitionProp>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Ease>,
}

impl Transition {
    /// `self` with the parts `later` sets replaced.
    pub fn overlaid(&self, later: &Transition) -> Transition {
        Transition {
            props: later.props.clone().or_else(|| self.props.clone()),
            ms: later.ms.or(self.ms),
            ease: later.ease.or(self.ease),
        }
    }

    /// Whether `prop` transitions (a listed property and a non-zero duration).
    pub fn covers(&self, prop: TransitionProp) -> bool {
        self.ms.unwrap_or(0) > 0 && self.props.as_ref().is_some_and(|p| p.contains(&prop))
    }
}

/// `animation-iteration-count`: a count, or `"infinite"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Iterations {
    Count(u32),
    Infinite(InfiniteKeyword),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InfiniteKeyword {
    #[serde(rename = "infinite")]
    Infinite,
}

impl Iterations {
    pub const INFINITE: Iterations = Iterations::Infinite(InfiniteKeyword::Infinite);
}

/// `animation: <name> <ms> [<iterations>] [<ease>]`; `name` is a key of the table's keyframes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Animation {
    pub name: String,
    pub ms: u32,
    pub iterations: Iterations,
    pub ease: Ease,
}

/// One frame of a `@keyframes` rule: `at` is 0-1 along an iteration; an unset property takes the
/// element's own value there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Keyframe {
    pub at: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_y: Option<f32>,
    /// Degrees, clockwise (drawn on SVGs only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<f32>,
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
            /// Overlays every field set in `other` onto `self`; `transition` part by part.
            pub fn merge_from(&mut self, other: &Decl) {
                let earlier = if other.transition.is_some() { self.transition.take() } else { None };
                $( if other.$f.is_some() { self.$f = other.$f.clone(); } )*
                if let (Some(earlier), Some(t)) = (earlier, self.transition.as_mut()) {
                    *t = earlier.overlaid(t);
                }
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
    border_color: Color,
    border_style: BorderStyle,
    radius: f32,
    /// `divide-y`: a top border of this width on every element child but the first.
    divide_y: f32,
    divide_color: Color,
    // Paint and effects.
    background: Background,
    /// `background-image` gradient layers, the first on top (painted over `background`).
    background_image: Vec<Gradient>,
    /// Tailwind's gradient stops (`from-*`, `via-*`, `to-*`) for a `stops: "tw"` layer.
    gradient_from: Color,
    gradient_via: Color,
    gradient_to: Color,
    shadow: Vec<Shadow>,
    ring_width: f32,
    ring_color: Color,
    /// Like `ring`, drawn around the box without filling it, reaching `offset + width` out.
    outline_width: f32,
    outline_color: Color,
    outline_offset: f32,
    outline_style: OutlineStyle,
    opacity: f32,
    /// `backdrop-filter: blur(Npx)`: the standard deviation, in px, of the Gaussian blur of what
    /// is drawn behind the node's rounded box (0 draws no blur).
    backdrop_blur: f32,
    /// `filter: blur(Npx)`: the standard deviation, in px, of the Gaussian blur of the node and
    /// its subtree, drawn as one layer (0 draws no blur).
    blur: f32,
    // Text.
    color: Color,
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
    /// `translate-x/y` in px: a relative offset (D1), which moves the box without moving others.
    offset_x: f32,
    offset_y: f32,
    app_region: AppRegion,
    select_text: bool,
    /// `user-select: all` (a click selects the whole text; read by the text selection).
    select_all: bool,
    /// `accent-color`, for checkboxes, radios and ranges.
    accent_color: Color,
    /// `appearance: none`: a checkbox, radio or range draws no native box (its own styles show).
    appearance_none: bool,
    /// Tailwind's `sr-only`: an invisible 1x1 px box out of the flow, still in the tree and
    /// focusable.
    sr_only: bool,
    // Motion (host: crate karui-host's animate.rs).
    transition: Transition,
    animation: Animation,
}
