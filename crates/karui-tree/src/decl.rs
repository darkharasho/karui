//! `Decl`: the style declaration set shared with Task 6's CSS compiler (JSON contract).

use serde::{Deserialize, Serialize};

/// sRGB, components 0-1, serialised as `[r,g,b,a]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba(pub [f32; 4]);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Len {
    Px(f32),
    Pct(f32),
    Auto,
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
    align_items: Align,
    align_self: Align,
    justify_content: Align,
    column_gap: Len,
    row_gap: Len,
    grid_cols: GridCols,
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
    radius: f32,
    // Paint and effects.
    background: Background,
    shadow: Vec<Shadow>,
    ring_width: f32,
    ring_color: Rgba,
    opacity: f32,
    // Text.
    color: Rgba,
    font_family: Vec<String>,
    font_size: f32,
    font_weight: u16,
    line_height: Len,
    leading: Len,
    text_align: TextAlign,
    nowrap: bool,
    truncate: bool,
    line_clamp: u32,
    underline: bool,
    // Interaction and misc.
    cursor: Cursor,
    pointer_events_none: bool,
    visibility_hidden: bool,
    grayscale: f32,
    object_fit_cover: bool,
    z_index: i32,
    translate_y_pct: f32,
    app_region: AppRegion,
    select_text: bool,
}
