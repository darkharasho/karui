//! Colour values of the style table, and the page's CSS variables they may reference.
//!
//! The vite plugin bakes colours that are constant at build time as `[r,g,b,a]`. A colour that
//! references an app `@theme` token compiles to a var form, `{"var":"--color-ember",
//! "fallback":"#rrggbbaa","alpha":0.3}`, and a `color-mix()` with such an input to a mix form,
//! `{"mix":[a,b,share],"space":"srgb"|"oklab"}`. The host resolves both at styling time against
//! the page's variables (`["v", name, value]` ops; see [`crate::Tree::vars`]), so a token the
//! page sets on `documentElement.style` restyles everything that uses it on the next frame.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Rgba;

/// The page's CSS variables that hold a colour, by name (`--color-ember`).
pub type Vars = HashMap<String, Rgba>;

/// A colour as the style table writes it. The live forms are boxed: a `Decl` holds a dozen
/// colours, and most are baked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Color {
    Rgba(Rgba),
    Var(Box<VarColor>),
    Mix(Box<MixColor>),
}

/// A page variable's colour, or `fallback` (its build-time value) while the page has not set it,
/// with the alpha scaled by `alpha` (an opacity modifier, `bg-ember/30`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VarColor {
    pub var: String,
    #[serde(serialize_with = "hex_out", deserialize_with = "hex_in")]
    pub fallback: Rgba,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f32>,
}

/// `color-mix(in <space>, a <share>%, b)`: `mix` is `[a, b, share]`, share a percentage of `a`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixColor {
    pub mix: (Color, Color, f32),
    pub space: MixSpace,
}

/// The interpolation space of a mix or a gradient.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MixSpace {
    #[default]
    Srgb,
    Oklab,
}

impl From<Rgba> for Color {
    fn from(c: Rgba) -> Color {
        Color::Rgba(c)
    }
}

impl Color {
    pub const TRANSPARENT: Color = Color::Rgba(Rgba([0.0, 0.0, 0.0, 0.0]));

    /// The colour now, with the page's variables.
    pub fn resolve(&self, vars: &Vars) -> Rgba {
        match self {
            Color::Rgba(c) => *c,
            Color::Var(v) => {
                let Rgba([r, g, b, a]) = vars.get(&v.var).copied().unwrap_or(v.fallback);
                Rgba([r, g, b, a * v.alpha.unwrap_or(1.0)])
            }
            Color::Mix(m) => mix(m.mix.0.resolve(vars), m.mix.1.resolve(vars), m.mix.2, m.space),
        }
    }

    /// Whether the colour depends on a page variable.
    pub fn is_live(&self) -> bool {
        !matches!(self, Color::Rgba(_))
    }
}

fn hex_out<S: Serializer>(c: &Rgba, s: S) -> Result<S::Ok, S::Error> {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b, a] = c.0.map(byte);
    s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}{a:02x}"))
}

fn hex_in<'de, D: Deserializer<'de>>(d: D) -> Result<Rgba, D::Error> {
    let s = String::deserialize(d)?;
    match s.len() {
        9 if s.starts_with('#') => parse_hex(&s),
        _ => None,
    }
    .ok_or_else(|| serde::de::Error::custom(format!("fallback must be #rrggbbaa, got {s}")))
}

/// `color-mix(in <space>, a <share>%, b)` with premultiplied alpha, as CSS Color 5 mixes (the
/// vite plugin's `mixColors` is the same).
pub fn mix(a: Rgba, b: Rgba, share: f32, space: MixSpace) -> Rgba {
    let p = share / 100.0;
    let (aa, ba) = (a.0[3], b.0[3]);
    let alpha = aa * p + ba * (1.0 - p);
    if alpha <= 0.0 {
        return Rgba([0.0; 4]);
    }
    let (ca, cb) = match space {
        MixSpace::Srgb => ([a.0[0], a.0[1], a.0[2]], [b.0[0], b.0[1], b.0[2]]),
        MixSpace::Oklab => (to_oklab(a), to_oklab(b)),
    };
    let c: [f32; 3] = std::array::from_fn(|i| (ca[i] * aa * p + cb[i] * ba * (1.0 - p)) / alpha);
    let [r, g, b] = match space {
        MixSpace::Srgb => c.map(|v| v.clamp(0.0, 1.0)),
        MixSpace::Oklab => from_oklab(c),
    };
    Rgba([r, g, b, alpha.clamp(0.0, 1.0)])
}

fn to_linear(x: f32) -> f32 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(x: f32) -> f32 {
    let v = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    v.clamp(0.0, 1.0)
}

fn to_oklab(c: Rgba) -> [f32; 3] {
    let [r, g, b] = [c.0[0], c.0[1], c.0[2]].map(to_linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
    .map(from_linear)
}

fn parse_hex(s: &str) -> Option<Rgba> {
    let h = s.strip_prefix('#')?;
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match h.len() {
        3 | 4 => h.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => h.to_owned(),
        _ => return None,
    };
    let byte = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    let a = if full.len() == 8 { byte(6)? } else { 1.0 };
    Some(Rgba([byte(0)?, byte(2)?, byte(4)?, a]))
}

/// Splits at top-level (outside parentheses) occurrences of `sep`.
fn split_top(s: &str, sep: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if depth == 0 && sep(c) => {
                out.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out.retain(|p| !p.is_empty());
    out
}

fn func<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let rest = s.get(..name.len()).filter(|p| p.eq_ignore_ascii_case(name)).map(|_| &s[name.len()..])?;
    rest.trim_start().strip_prefix('(')?.strip_suffix(')')
}

/// A number, or a percentage of `full`.
fn number(tok: &str, full: f32) -> Option<f32> {
    match tok.strip_suffix('%') {
        Some(p) => p.trim().parse::<f32>().ok().map(|v| v / 100.0 * full),
        None => tok.parse().ok(),
    }
}

fn parse_rgb(args: &str) -> Option<Rgba> {
    let parts: Vec<&str> = args.split(|c: char| c == ',' || c == '/' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let ch = |i: usize| number(parts[i], 255.0).map(|v| (v / 255.0).clamp(0.0, 1.0));
    let a = match parts.get(3) {
        Some(t) => number(t, 1.0)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    Some(Rgba([ch(0)?, ch(1)?, ch(2)?, a]))
}

fn parse_oklch(args: &str) -> Option<Rgba> {
    let parts: Vec<&str> = args.split(|c: char| c == '/' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let l = number(parts[0], 1.0)?;
    let c = number(parts[1], 0.4)?;
    let h = if parts[2] == "none" { 0.0 } else { parts[2].trim_end_matches("deg").parse::<f32>().ok()? };
    let alpha = match parts.get(3) {
        Some(t) => number(t, 1.0)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    let rad = h.to_radians();
    let [r, g, b] = from_oklab([l, c * rad.cos(), c * rad.sin()]);
    Some(Rgba([r, g, b, alpha]))
}

fn parse_mix(args: &str) -> Option<Rgba> {
    let parts = split_top(args, |c| c == ',');
    let [prelude, first, second] = parts.as_slice() else { return None };
    let space = match prelude.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["in", s] if s.eq_ignore_ascii_case("srgb") => MixSpace::Srgb,
        ["in", s] if s.eq_ignore_ascii_case("oklab") => MixSpace::Oklab,
        _ => return None,
    };
    let stop = |s: &str| -> Option<(Rgba, Option<f32>)> {
        let toks = split_top(s, char::is_whitespace);
        match toks.as_slice() {
            [c] => Some((parse_css_color(c)?, None)),
            [c, p] if p.ends_with('%') => Some((parse_css_color(c)?, Some(number(p, 100.0)?))),
            _ => None,
        }
    };
    let ((a, p1), (b, p2)) = (stop(first)?, stop(second)?);
    let share = match (p1, p2) {
        (Some(p), Some(q)) if (p + q - 100.0).abs() < 1e-3 => p,
        (Some(_), Some(_)) => return None,
        (Some(p), None) => p,
        (None, Some(q)) => 100.0 - q,
        (None, None) => 50.0,
    };
    Some(mix(a, b, share, space))
}

/// Parses a CSS colour value as a page sets it on a variable: hex, `rgb()`/`rgba()`, `oklch()`,
/// `transparent` / `white` / `black`, and `color-mix(in srgb|oklab, A [p%], B [q%])` of those.
/// `None` for anything else (including `var()` references).
pub fn parse_css_color(input: &str) -> Option<Rgba> {
    let s = input.trim();
    match s.to_ascii_lowercase().as_str() {
        "transparent" => return Some(Rgba([0.0; 4])),
        "white" => return Some(Rgba([1.0; 4])),
        "black" => return Some(Rgba([0.0, 0.0, 0.0, 1.0])),
        _ => {}
    }
    if s.starts_with('#') {
        return parse_hex(s);
    }
    if let Some(args) = func(s, "rgba").or_else(|| func(s, "rgb")) {
        return parse_rgb(args);
    }
    if let Some(args) = func(s, "oklch") {
        return parse_oklch(args);
    }
    if let Some(args) = func(s, "color-mix") {
        return parse_mix(args);
    }
    None
}
