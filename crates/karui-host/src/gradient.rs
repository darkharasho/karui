//! `background-image` gradients GPUI cannot draw as a node's own background.
//!
//! GPUI's `linear_gradient` has two stops. A node with one two-stop layer and no
//! `background-color` gets it as its GPUI background (style_map's `single_gradient`). Anything
//! else (a `background-color` under the gradient, several layers, more than two stops) is painted
//! here: an absolutely positioned canvas, the node's first child, paints each layer over the node's
//! background and behind its children, the last layer first, as CSS stacks them. A layer of more
//! than two stops is split into consecutive two-stop bands laid out at the stop positions along
//! the gradient axis (the vite plugin only lets more than two stops through at multiples of 90deg).
//! Stop colours are resolved when the frame is built, so var stops follow the page's variables.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, Bounds, Corners, Hsla, IntoElement, Pixels, Styled, canvas, point, px, size};
use karui_tree::{Decl, MixSpace, Rgba, Vars};

use crate::style_map::{StyleCtx, color, color_space};

/// One two-stop band of a layer: the part of the box it covers (fractions of the width and
/// height, `[x0, y0, x1, y1]`) and its stops, positioned within the band (0-1, GPUI clamps).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub rect: [f32; 4],
    pub angle: f32,
    pub space: MixSpace,
    pub from: (Rgba, f32),
    pub to: (Rgba, f32),
}

/// A band as painted: where (window px) and the GPUI colours of its two stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintedBand {
    pub bounds: Bounds<Pixels>,
    pub from: Hsla,
    pub to: Hsla,
}

/// Bands each node's overlay painted in the last frame, by node id (for tests and diagnostics).
pub(crate) type Painted = Rc<RefCell<HashMap<u64, Vec<PaintedBand>>>>;

/// Whether `decl`'s gradients need the overlay when some GPUI state variant of the node sets a
/// background colour: GPUI would replace a gradient background with it, where CSS keeps the image
/// on top of the colour, so the gradient goes to the overlay instead.
pub fn needs_overlay_with(decl: &Decl, state_sets_background: bool) -> bool {
    needs_overlay(decl) || state_sets_background && decl.background_image.as_ref().is_some_and(|l| !l.is_empty())
}

/// Whether `decl`'s gradients need the overlay (see the module docs).
pub fn needs_overlay(decl: &Decl) -> bool {
    match decl.background_image.as_deref() {
        None | Some([]) => false,
        Some([layer]) => {
            decl.background.is_some()
                || !matches!(&layer.stops, karui_tree::GradientStops::List(l) if l.len() == 2)
                    && !matches!(&layer.stops, karui_tree::GradientStops::Named(_) if decl.gradient_via.is_none())
        }
        Some(_) => true,
    }
}

/// The two-stop bands of one layer whose stops are (colour, position 0-1). Bands of a gradient
/// along an axis (0, 90, 180, 270deg) sit side by side: the first runs from the box edge to the
/// second stop, the last from the second-last stop to the far edge, each one between. Any other
/// angle gets one band over the whole box from the first stop to the last.
pub fn bands(angle: f32, space: MixSpace, stops: &[(Rgba, f32)]) -> Vec<Band> {
    let a = angle.rem_euclid(360.0);
    let axis = [0.0, 90.0, 180.0, 270.0].into_iter().position(|x| (a - x).abs() < 1e-3);
    let n = stops.len();
    if n < 2 {
        return Vec::new();
    }
    let Some(axis) = axis.filter(|_| n > 2) else {
        return vec![Band { rect: [0.0, 0.0, 1.0, 1.0], angle: a, space, from: stops[0], to: stops[n - 1] }];
    };
    let mut out = Vec::new();
    for i in 0..n - 1 {
        let (t0, t1) = (if i == 0 { 0.0 } else { stops[i].1 }, if i == n - 2 { 1.0 } else { stops[i + 1].1 });
        if t1 <= t0 {
            continue;
        }
        let local = |p: f32| (p - t0) / (t1 - t0);
        // The band's span along the axis, in box fractions, the gradient running from t0 to t1.
        let rect = match axis {
            0 => [0.0, 1.0 - t1, 1.0, 1.0 - t0],
            1 => [t0, 0.0, t1, 1.0],
            2 => [0.0, t0, 1.0, t1],
            _ => [1.0 - t1, 0.0, 1.0 - t0, 1.0],
        };
        out.push(Band {
            rect,
            angle: a,
            space,
            from: (stops[i].0, local(stops[i].1)),
            to: (stops[i + 1].0, local(stops[i + 1].1)),
        });
    }
    out
}

/// The overlay's bands for `decl`: every layer, bottom (last) first.
pub fn layer_bands(decl: &Decl, vars: &Vars) -> Vec<Band> {
    let layers = decl.background_image.as_deref().unwrap_or(&[]);
    layers.iter().rev().flat_map(|layer| bands(layer.angle, layer.space, &layer.stops_for(decl, vars))).collect()
}

/// The colour a box-aligned band set gives at (x, y) (fractions of the box), blending the bands
/// in paint order with straight sRGB interpolation and source-over: what GPUI's shader draws for
/// an sRGB axis gradient. For tests.
pub fn sample(bands: &[Band], x: f32, y: f32) -> Rgba {
    let mut out = [0.0f32; 4];
    for b in bands {
        let [x0, y0, x1, y1] = b.rect;
        // Bands tile the box: each holds its start edge, and the far edge only at the box's edge.
        let inside = |v: f32, lo: f32, hi: f32| v >= lo && (v < hi || hi >= 1.0 && v <= hi);
        if !inside(x, x0, x1) || !inside(y, y0, y1) {
            continue;
        }
        // Position along the gradient line within the band (0 at its start edge).
        let t = match b.angle.round() as i32 {
            0 => (y1 - y) / (y1 - y0),
            90 => (x - x0) / (x1 - x0),
            180 => (y - y0) / (y1 - y0),
            _ => (x1 - x) / (x1 - x0),
        };
        let (a, b_) = (b.from, b.to);
        let k = if b_.1 == a.1 { if t < a.1 { 0.0 } else { 1.0 } } else { ((t - a.1) / (b_.1 - a.1)).clamp(0.0, 1.0) };
        let c: [f32; 4] = std::array::from_fn(|i| a.0.0[i] + (b_.0.0[i] - a.0.0[i]) * k);
        let alpha = c[3] + out[3] * (1.0 - c[3]);
        if alpha > 0.0 {
            for i in 0..3 {
                out[i] = (c[i] * c[3] + out[i] * out[3] * (1.0 - c[3])) / alpha;
            }
        }
        out[3] = alpha;
    }
    Rgba(out)
}

/// The overlay element for node `id`: a canvas over the node's padding box that paints `bands`.
/// Band corners on the box's own corners get the node's radius.
pub(crate) fn overlay(id: u64, decl: &Decl, ctx: &StyleCtx, painted: &Painted) -> AnyElement {
    let bands = layer_bands(decl, &ctx.vars);
    let radius = decl.radius.unwrap_or(0.0);
    let painted = painted.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut record = Vec::with_capacity(bands.len());
            for band in &bands {
                let [x0, y0, x1, y1] = band.rect;
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let at = bounds.origin + point(px(x0 * w), px(y0 * h));
                let rect = Bounds { origin: at, size: size(px((x1 - x0) * w), px((y1 - y0) * h)) };
                let corner = |on: bool| if on { px(radius) } else { px(0.) };
                let corners = Corners {
                    top_left: corner(x0 == 0.0 && y0 == 0.0),
                    top_right: corner(x1 == 1.0 && y0 == 0.0),
                    bottom_right: corner(x1 == 1.0 && y1 == 1.0),
                    bottom_left: corner(x0 == 0.0 && y1 == 1.0),
                };
                let (from, to) = (color(band.from.0), color(band.to.0));
                let background = gpui::linear_gradient(
                    band.angle,
                    gpui::linear_color_stop(from, band.from.1),
                    gpui::linear_color_stop(to, band.to.1),
                )
                .color_space(color_space(band.space));
                window.paint_quad(gpui::fill(rect, background).corner_radii(corners));
                record.push(PaintedBand { bounds: rect, from, to });
            }
            if crate::interact::RECORD_DIAGNOSTICS {
                painted.borrow_mut().insert(id, record);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}
