//! Transitions and keyframe animations.
//!
//! One [`Animator`] per window keeps, per `(node, property)`, the last resolved value and the
//! transition in flight, and per node the start of its animation. The view calls it while it
//! builds a frame ([`animate_node`]) and asks for the next frame only while something runs, so an
//! idle window draws nothing (which keeps the quiet-time memory trim quiet too).
//!
//! What moves: opacity, the text, background and border colours (resolved colours, interpolated
//! premultiplied, as CSS does), a px or % width and the relative offset (`translate-x/y`).
//! Keyframes carry opacity, offset and `rotate`; rotation is drawn on SVGs only (GPUI's svg
//! transformation), which is what `animate-spin` is used for.
//!
//! A transition starts when a transitioned property's resolved value changes, from the value it
//! has at that moment. The resolved value includes the `hover:` style while the node is hovered:
//! for a property it transitions, the node's GPUI hover layer leaves that property to the
//! transition. Other GPUI states (`active:`, `focus:`, `group-hover:`) still switch at once.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use karui_tree::{
    Animation, Background, Color, Decl, Ease, Iterations, Keyframe, Len, Rgba, Transition, TransitionProp, Vars,
};

/// A property's value, as the animator interpolates it. Values of different kinds (a px width
/// becoming a percentage) do not interpolate: the new one applies at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f32),
    /// sRGB, straight alpha.
    Color([f32; 4]),
    Px(f32),
    Pct(f32),
    Offset(f32, f32),
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

impl Value {
    fn lerp(self, to: Value, k: f32) -> Value {
        match (self, to) {
            (Value::Number(a), Value::Number(b)) => Value::Number(mix(a, b, k)),
            (Value::Px(a), Value::Px(b)) => Value::Px(mix(a, b, k)),
            (Value::Pct(a), Value::Pct(b)) => Value::Pct(mix(a, b, k)),
            (Value::Offset(ax, ay), Value::Offset(bx, by)) => Value::Offset(mix(ax, bx, k), mix(ay, by, k)),
            (Value::Color(a), Value::Color(b)) => {
                // Premultiplied, so a fade from transparent keeps the target's hue.
                let alpha = mix(a[3], b[3], k);
                let channel = |i: usize| {
                    if alpha <= 0.0 { 0.0 } else { mix(a[i] * a[3], b[i] * b[3], k) / alpha }
                };
                Value::Color([channel(0), channel(1), channel(2), alpha])
            }
            (_, to) => to,
        }
    }
}

/// A timing function as a cubic Bézier (CSS's keywords are ones): the eased progress at
/// progress `t` (0-1).
pub fn ease(e: Ease, t: f32) -> f32 {
    let (x1, y1, x2, y2) = match e {
        _ if t <= 0.0 => return 0.0,
        _ if t >= 1.0 => return 1.0,
        Ease::Linear => return t,
        Ease::Ease => (0.25, 0.1, 0.25, 1.0),
        Ease::EaseIn => (0.42, 0.0, 1.0, 1.0),
        Ease::EaseOut => (0.0, 0.0, 0.58, 1.0),
        Ease::EaseInOut => (0.42, 0.0, 0.58, 1.0),
        Ease::CubicBezier([x1, y1, x2, y2]) => (x1, y1, x2, y2),
    };
    cubic_bezier(x1, y1, x2, y2, t)
}

fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let curve = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    // Bisection on x(s) = x (x1 and x2 are within 0-1 in CSS, so x(s) is monotonic).
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if curve(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    curve(y1, y2, (lo + hi) / 2.0)
}

/// A transition in flight.
#[derive(Debug, Clone, Copy)]
struct Run {
    from: Value,
    to: Value,
    start: Instant,
    ms: u32,
    ease: Ease,
}

impl Run {
    /// The progress (0-1, unclamped above) at `now`.
    fn progress(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000.0 / self.ms.max(1) as f32
    }

    fn value_at(&self, now: Instant) -> Value {
        let p = self.progress(now);
        if p >= 1.0 { self.to } else { self.from.lerp(self.to, ease(self.ease, p)) }
    }
}

/// The node's own values, which a keyframe without the property stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Own {
    pub opacity: f32,
    pub offset: (f32, f32),
}

/// An animation's values this frame; a property no keyframe has is `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub opacity: Option<f32>,
    pub offset: Option<(f32, f32)>,
    /// Degrees, clockwise.
    pub rotate: Option<f32>,
}

/// When a node's current animation (by name) started.
#[derive(Debug, Clone)]
struct Started {
    name: String,
    start: Instant,
}

/// The window's transitions and animations; see the module docs.
#[derive(Debug, Default)]
pub struct Animator {
    now: Option<Instant>,
    values: HashMap<(u64, TransitionProp), Value>,
    runs: HashMap<(u64, TransitionProp), Run>,
    animations: HashMap<u64, Started>,
    /// Nodes asked about this frame; the others are forgotten at [`Animator::finish`].
    seen: HashSet<u64>,
    /// The reused pieces' nodes, which count as drawn (see `piece`).
    kept: crate::piece::Kept,
    running: bool,
    /// Something ran since [`Animator::begin`] whose running values move or size its node (a
    /// width or offset).
    layout_ran: bool,
    /// When each node last had something running (see [`Animator::ran_within`]).
    last_ran: HashMap<u64, Instant>,
}

/// How long a node that stopped animating stays a piece (see `view::Builder::piece_root`).
pub(crate) const DEMOTE_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// What ran in a piece's render (see [`Animator::end_piece`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PieceRun {
    pub(crate) running: bool,
    /// Something running moves or sizes its node: the frame must lay the page out again.
    pub(crate) layout: bool,
}

impl Animator {
    /// Starts a frame drawn at `now`.
    pub fn begin(&mut self, now: Instant) {
        self.now = Some(now);
        self.running = false;
        self.layout_ran = false;
    }

    fn ran(&mut self, id: u64, layout: bool) {
        self.running = true;
        self.layout_ran |= layout;
        let now = self.now();
        self.last_ran.insert(id, now);
    }

    /// Whether something ran in node `id` within `window` of this frame.
    pub(crate) fn ran_within(&self, id: u64, window: std::time::Duration) -> bool {
        self.last_ran.get(&id).is_some_and(|at| self.now().saturating_duration_since(*at) < window)
    }

    /// Whether node `id`, whose style is `decl`, animates this frame: its animation has not
    /// run its course (or is about to start), or one of its transitions runs.
    pub(crate) fn animates(&self, id: u64, decl: &Decl) -> bool {
        if let Some(anim) = &decl.animation {
            let over = match (self.animations.get(&id), anim.iterations) {
                (Some(s), Iterations::Count(n)) if s.name == anim.name => {
                    self.now().saturating_duration_since(s.start).as_secs_f32() * 1000.0 >= n as f32 * anim.ms.max(1) as f32
                }
                _ => false,
            };
            if !over {
                return true;
            }
        }
        decl.transition.is_some() && self.runs.keys().any(|(node, _)| *node == id)
    }

    fn now(&self) -> Instant {
        self.now.unwrap_or_else(Instant::now)
    }

    /// Node `id`'s `prop` this frame, whose resolved value is `target`, under transition `t`.
    pub fn transition(&mut self, id: u64, prop: TransitionProp, target: Value, t: Option<&Transition>) -> Value {
        self.seen.insert(id);
        let key = (id, prop);
        let now = self.now();
        let Some(t) = t.filter(|t| t.covers(prop)) else {
            self.runs.remove(&key);
            self.values.insert(key, target);
            return target;
        };
        match self.values.insert(key, target) {
            Some(previous) if previous != target => {
                let from = self.runs.get(&key).map_or(previous, |run| run.value_at(now));
                let run = Run { from, to: target, start: now, ms: t.ms.unwrap_or(0), ease: t.ease.unwrap_or_default() };
                self.runs.insert(key, run);
            }
            _ => {}
        }
        let Some(run) = self.runs.get(&key) else { return target };
        if run.progress(now) >= 1.0 {
            self.runs.remove(&key);
            return target;
        }
        let value = run.value_at(now);
        self.ran(id, matches!(prop, TransitionProp::Width | TransitionProp::Offset));
        value
    }

    /// Stops tracking node `id`'s `prop` (it has no value to transition this frame).
    pub fn forget(&mut self, id: u64, prop: TransitionProp) {
        self.values.remove(&(id, prop));
        self.runs.remove(&(id, prop));
    }

    /// Node `id`'s animation this frame (`None`: it has none, or it is over and the node's own
    /// style applies). An animation starts when the node first has it (by name).
    pub fn animation(&mut self, id: u64, anim: Option<&Animation>, frames: &[Keyframe], own: Own) -> Option<Sample> {
        self.seen.insert(id);
        let Some(anim) = anim else {
            self.animations.remove(&id);
            return None;
        };
        let now = self.now();
        let start = match self.animations.get(&id) {
            Some(s) if s.name == anim.name => s.start,
            _ => {
                self.animations.insert(id, Started { name: anim.name.clone(), start: now });
                now
            }
        };
        let iteration = now.saturating_duration_since(start).as_secs_f32() * 1000.0 / anim.ms.max(1) as f32;
        if let Iterations::Count(n) = anim.iterations
            && iteration >= n as f32
        {
            return None;
        }
        let p = iteration.fract();
        self.ran(id, frames.iter().any(|k| k.offset_x.is_some() || k.offset_y.is_some()));
        let track = |get: &dyn Fn(&Keyframe) -> Option<f32>, own: f32| sample(frames, get, own, p, anim.ease);
        let opacity = track(&|k| k.opacity, own.opacity);
        let x = track(&|k| k.offset_x, own.offset.0);
        let y = track(&|k| k.offset_y, own.offset.1);
        let offset = (x.is_some() || y.is_some()).then(|| (x.unwrap_or(own.offset.0), y.unwrap_or(own.offset.1)));
        Some(Sample { opacity, offset, rotate: track(&|k| k.rotate, 0.0) })
    }

    /// These nodes count as drawn this frame (a reused piece's, which keeps its runs).
    pub(crate) fn keep(&mut self, ids: &crate::piece::Kept) {
        self.kept = ids.clone();
    }

    /// Ends a cached piece's render, after the frame's [`Animator::finish`]: what runs in the
    /// piece (the piece's record keeps its nodes, so its marks are dropped).
    pub(crate) fn end_piece(&mut self) -> PieceRun {
        self.seen.clear();
        PieceRun { running: std::mem::take(&mut self.running), layout: std::mem::take(&mut self.layout_ran) }
    }

    /// Ends the frame: forgets nodes that were not drawn, and says whether anything is still
    /// running (then the view asks for another frame).
    pub fn finish(&mut self) -> bool {
        let (seen, kept) = (std::mem::take(&mut self.seen), std::mem::take(&mut self.kept));
        let met = |id: &u64| seen.contains(id) || kept.contains(id);
        self.values.retain(|(id, _), _| met(id));
        self.runs.retain(|(id, _), _| met(id));
        self.animations.retain(|id, _| met(id));
        self.last_ran.retain(|id, _| met(id));
        std::mem::take(&mut self.running)
    }
}

/// One property along `frames` at progress `p`: the keyframes that set it, with the node's own
/// value at 0 and 1 where no keyframe is, eased per interval.
fn sample(frames: &[Keyframe], get: &dyn Fn(&Keyframe) -> Option<f32>, own: f32, p: f32, e: Ease) -> Option<f32> {
    let mut stops: Vec<(f32, f32)> = frames.iter().filter_map(|k| get(k).map(|v| (k.at, v))).collect();
    if stops.is_empty() {
        return None;
    }
    if stops[0].0 > 0.0 {
        stops.insert(0, (0.0, own));
    }
    if stops[stops.len() - 1].0 < 1.0 {
        stops.push((1.0, own));
    }
    let i = stops.windows(2).position(|w| p <= w[1].0).unwrap_or(stops.len() - 2);
    let ((a, va), (b, vb)) = (stops[i], stops[i + 1]);
    let local = if b > a { (p - a) / (b - a) } else { 1.0 };
    Some(mix(va, vb, ease(e, local)))
}

/// What the animator makes of a node this frame: its decl with the animated values in, the
/// rotation (degrees) of its animation, and its hover style minus what the transition animates.
pub(crate) struct Animated {
    pub(crate) decl: Decl,
    pub(crate) rotate: Option<f32>,
    pub(crate) hover: Option<Decl>,
}

const PROPS: [TransitionProp; 6] = [
    TransitionProp::Opacity,
    TransitionProp::Color,
    TransitionProp::BackgroundColor,
    TransitionProp::BorderColor,
    TransitionProp::Width,
    TransitionProp::Offset,
];

/// Node `id` (whose decl is `decl`, hover style `hover`, hovered or not) through the animator.
/// `None` when the node has neither a transition nor an animation.
pub(crate) fn animate_node(
    animator: &mut Animator,
    id: u64,
    decl: &Decl,
    hover: Option<(&Decl, bool)>,
    keyframes: impl Fn(&str) -> Option<Vec<Keyframe>>,
    vars: &Vars,
) -> Option<Animated> {
    if decl.transition.is_none() && decl.animation.is_none() {
        return None;
    }
    let mut out = decl.clone();
    let mut hover_out = hover.map(|(h, _)| h.clone());
    if let Some(t) = &decl.transition {
        // The value the property resolves to now: the hover style's while hovered.
        let target: Cow<Decl> = match hover {
            Some((h, true)) => {
                let mut d = decl.clone();
                d.merge_from(h);
                Cow::Owned(d)
            }
            _ => Cow::Borrowed(decl),
        };
        let resolve = |c: &Color| c.resolve(vars).0;
        let rgba = |c: [f32; 4]| Color::Rgba(Rgba(c));
        for prop in PROPS.into_iter().filter(|p| t.covers(*p)) {
            let value = match prop {
                TransitionProp::Opacity => Some(Value::Number(target.opacity.unwrap_or(1.0))),
                TransitionProp::Color => target.color.as_ref().map(|c| Value::Color(resolve(c))),
                TransitionProp::BackgroundColor => match (&target.background, &target.background_image) {
                    (_, Some(_)) => None,
                    (Some(Background::Color(c)), None) => Some(Value::Color(resolve(c))),
                    (None, None) => Some(Value::Color([0.0; 4])),
                },
                TransitionProp::BorderColor => target.border_color.as_ref().map(|c| Value::Color(resolve(c))),
                TransitionProp::Width => match target.width {
                    Some(Len::Px(v)) => Some(Value::Px(v)),
                    Some(Len::Pct(v)) => Some(Value::Pct(v)),
                    _ => None,
                },
                TransitionProp::Offset => {
                    Some(Value::Offset(target.offset_x.unwrap_or(0.0), target.offset_y.unwrap_or(0.0)))
                }
            };
            let Some(value) = value else {
                animator.forget(id, prop);
                continue;
            };
            match (prop, animator.transition(id, prop, value, Some(t))) {
                (TransitionProp::Opacity, Value::Number(n)) => out.opacity = Some(n),
                (TransitionProp::Color, Value::Color(c)) => out.color = Some(rgba(c)),
                (TransitionProp::BackgroundColor, Value::Color(c)) => out.background = Some(Background::Color(rgba(c))),
                (TransitionProp::BorderColor, Value::Color(c)) => out.border_color = Some(rgba(c)),
                (TransitionProp::Width, Value::Px(v)) => out.width = Some(Len::Px(v)),
                (TransitionProp::Width, Value::Pct(v)) => out.width = Some(Len::Pct(v)),
                (TransitionProp::Offset, Value::Offset(x, y)) => (out.offset_x, out.offset_y) = (Some(x), Some(y)),
                _ => {}
            }
            if let Some(h) = hover_out.as_mut() {
                match prop {
                    TransitionProp::Opacity => h.opacity = None,
                    TransitionProp::Color => h.color = None,
                    TransitionProp::BackgroundColor => h.background = None,
                    TransitionProp::BorderColor => h.border_color = None,
                    TransitionProp::Width => h.width = None,
                    TransitionProp::Offset => (h.offset_x, h.offset_y) = (None, None),
                }
            }
        }
    }
    let mut rotate = None;
    if let Some(anim) = &decl.animation {
        let frames = keyframes(&anim.name).unwrap_or_default();
        let own = Own {
            opacity: out.opacity.unwrap_or(1.0),
            offset: (out.offset_x.unwrap_or(0.0), out.offset_y.unwrap_or(0.0)),
        };
        if let Some(s) = animator.animation(id, Some(anim), &frames, own) {
            if let Some(o) = s.opacity {
                out.opacity = Some(o);
            }
            if let Some((x, y)) = s.offset {
                (out.offset_x, out.offset_y) = (Some(x), Some(y));
            }
            rotate = s.rotate;
        }
    }
    Some(Animated { decl: out, rotate, hover: hover_out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_curves() {
        assert_eq!(ease(Ease::Linear, 0.3), 0.3);
        for e in [Ease::Ease, Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut] {
            assert!(ease(e, 0.0).abs() < 1e-4 && (ease(e, 1.0) - 1.0).abs() < 1e-4);
        }
        assert!((ease(Ease::EaseInOut, 0.5) - 0.5).abs() < 1e-3);
        assert!(ease(Ease::EaseOut, 0.5) > 0.6 && ease(Ease::EaseIn, 0.5) < 0.4);
    }
}
