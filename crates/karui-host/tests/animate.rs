//! Transitions and keyframe animations: the Animator's clock maths, and the view drawing them on
//! GPUI's test platform (its clock is the test executor's, moved with `advance_clock`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{Fill, TestAppContext, VisualTestContext, point, px};
use karui_host::animate::{Animator, Own, Value};
use karui_host::commands::HostCore;
use karui_host::view::WindowView;
use karui_tree::{Animation, Ease, Iterations, Keyframe, StyleTable, Transition, TransitionProp, Tree, decode_batch};
use tokio::sync::mpsc::unbounded_channel;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn number(v: Value) -> f32 {
    match v {
        Value::Number(n) => n,
        other => panic!("not a number: {other:?}"),
    }
}

#[test]
fn opacity_transition_interpolates() {
    let t = Transition { props: Some(vec![TransitionProp::Opacity]), ms: Some(200), ease: Some(Ease::Linear) };
    let t0 = Instant::now();
    let mut a = Animator::default();
    // First sighting: no transition, nothing running.
    a.begin(t0);
    assert_eq!(number(a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t))), 1.0);
    assert!(!a.finish());
    // The resolved value changes: it starts from the current one.
    a.begin(t0);
    assert_eq!(number(a.transition(1, TransitionProp::Opacity, Value::Number(0.0), Some(&t))), 1.0);
    assert!(a.finish(), "a running transition wants another frame");
    a.begin(t0 + ms(100));
    let mid = number(a.transition(1, TransitionProp::Opacity, Value::Number(0.0), Some(&t)));
    assert!((mid - 0.5).abs() <= 0.05, "at 100 of 200 ms: {mid}");
    assert!(a.finish());
    // Turned back halfway: from the current value, not from the old target.
    a.begin(t0 + ms(100));
    let back = number(a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t)));
    assert!((back - 0.5).abs() <= 0.05, "the reversal starts where it was: {back}");
    a.begin(t0 + ms(200));
    let later = number(a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t)));
    assert!((later - 0.75).abs() <= 0.05, "half of the way back: {later}");
    a.begin(t0 + ms(300));
    assert_eq!(number(a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t))), 1.0);
    assert!(!a.finish(), "done: no more frames");
    // A property the transition does not list changes at once.
    a.begin(t0 + ms(400));
    let w = a.transition(1, TransitionProp::Width, Value::Px(10.0), Some(&t));
    a.begin(t0 + ms(400));
    assert_eq!(a.transition(1, TransitionProp::Width, Value::Px(20.0), Some(&t)), Value::Px(20.0));
    assert_eq!(w, Value::Px(10.0));
    assert!(!a.finish());
}

#[test]
fn tailwind_default_curve_is_exact() {
    // `cubic-bezier(0.4, 0, 0.2, 1)` (every Tailwind `transition-*`) at half the time: the curve's
    // own value, x(s) = 0.5 solved for s, then y(s). Not CSS's `ease-in-out` (0.5 there).
    let curve = Ease::CubicBezier([0.4, 0.0, 0.2, 1.0]);
    let t = Transition { props: Some(vec![TransitionProp::Opacity]), ms: Some(200), ease: Some(curve) };
    let bez = |a: f64, b: f64, s: f64| 3.0 * (1.0 - s).powi(2) * s * a + 3.0 * (1.0 - s) * s * s * b + s.powi(3);
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if bez(0.4, 0.2, mid) < 0.5 { lo = mid } else { hi = mid }
    }
    let want = bez(0.0, 1.0, lo) as f32;
    assert!(want > 0.75, "the exact curve is well past halfway: {want}");
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.begin(t0);
    a.transition(1, TransitionProp::Opacity, Value::Number(0.0), Some(&t));
    a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t));
    a.begin(t0 + ms(100));
    let got = number(a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t)));
    assert!((got - want).abs() <= 0.01, "at 100 of 200 ms: {got}, the curve says {want}");
}

#[test]
fn colour_and_width_transitions_interpolate() {
    let t = Transition {
        props: Some(vec![TransitionProp::BackgroundColor, TransitionProp::Width]),
        ms: Some(100),
        ease: Some(Ease::Linear),
    };
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.begin(t0);
    a.transition(1, TransitionProp::BackgroundColor, Value::Color([0.0, 0.0, 0.0, 0.0]), Some(&t));
    a.transition(1, TransitionProp::Width, Value::Pct(10.0), Some(&t));
    a.finish();
    a.begin(t0);
    a.transition(1, TransitionProp::BackgroundColor, Value::Color([1.0, 0.5, 0.0, 1.0]), Some(&t));
    a.transition(1, TransitionProp::Width, Value::Pct(30.0), Some(&t));
    a.begin(t0 + ms(50));
    // Colours interpolate premultiplied: from transparent, the hue holds and the alpha ramps.
    let Value::Color(c) = a.transition(1, TransitionProp::BackgroundColor, Value::Color([1.0, 0.5, 0.0, 1.0]), Some(&t)) else {
        panic!("not a colour")
    };
    assert!((c[0] - 1.0).abs() < 0.01 && (c[1] - 0.5).abs() < 0.01 && (c[3] - 0.5).abs() < 0.01, "{c:?}");
    assert_eq!(a.transition(1, TransitionProp::Width, Value::Pct(30.0), Some(&t)), Value::Pct(20.0));
}

fn toast_in() -> (Animation, Vec<Keyframe>) {
    (
        Animation { name: "toast-in".into(), ms: 180, iterations: Iterations::Count(1), ease: Ease::EaseOut },
        vec![Keyframe { at: 0.0, opacity: Some(0.0), offset_y: Some(8.0), ..Default::default() }],
    )
}

#[test]
fn toast_in_keyframes_offset_and_fade() {
    let (anim, frames) = toast_in();
    let own = Own { opacity: 1.0, offset: (0.0, 0.0) };
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.begin(t0);
    let s = a.animation(7, Some(&anim), &frames, own).expect("running");
    assert_eq!((s.opacity, s.offset, s.rotate), (Some(0.0), Some((0.0, 8.0)), None));
    assert!(a.finish());
    // Halfway in time, ease-out is past halfway in value.
    a.begin(t0 + ms(90));
    let s = a.animation(7, Some(&anim), &frames, own).expect("running");
    let o = s.opacity.unwrap();
    assert!(o > 0.6 && o < 0.8, "ease-out at 0.5: {o}");
    let (_, y) = s.offset.unwrap();
    assert!((y - 8.0 * (1.0 - o)).abs() < 0.01, "offset and fade move together: {y}");
    assert!(a.finish());
    // Over: the element's own style again, and no more frames (it does not restart).
    a.begin(t0 + ms(180));
    assert_eq!(a.animation(7, Some(&anim), &frames, own), None);
    assert!(!a.finish());
    a.begin(t0 + ms(5000));
    assert_eq!(a.animation(7, Some(&anim), &frames, own), None);
    assert!(!a.finish());
}

#[test]
fn infinite_animations_repeat_and_stop_when_removed() {
    let spin = Animation { name: "spin".into(), ms: 1000, iterations: Iterations::INFINITE, ease: Ease::Linear };
    let frames = vec![Keyframe { at: 1.0, rotate: Some(360.0), ..Default::default() }];
    let own = Own { opacity: 1.0, offset: (0.0, 0.0) };
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.begin(t0);
    assert_eq!(a.animation(3, Some(&spin), &frames, own).unwrap().rotate, Some(0.0));
    a.finish();
    a.begin(t0 + ms(2250));
    let r = a.animation(3, Some(&spin), &frames, own).unwrap().rotate.unwrap();
    assert!((r - 90.0).abs() < 0.01, "a quarter into the third turn: {r}");
    assert!(a.finish());
    // The class goes away (`refreshing` false): the node is drawn without it, nothing runs.
    a.begin(t0 + ms(2300));
    assert_eq!(a.animation(3, None, &frames, own), None);
    assert!(!a.finish());
}

// ---- The view ----

fn styles() -> StyleTable {
    StyleTable::from_json(
        r#"{"classes":{
            "box":{"variant":"base","order":1,"decl":{"width":{"px":100},"height":{"px":40}}},
            "toast-in":{"variant":"base","order":2,"decl":{"animation":{"name":"toast-in","ms":180,"iterations":1,"ease":"ease-out"}}},
            "animate-spin":{"variant":"base","order":3,"decl":{"animation":{"name":"spin","ms":1000,"iterations":"infinite","ease":"linear"}}},
            "size-4":{"variant":"base","order":4,"decl":{"width":{"px":16},"height":{"px":16}}},
            "transition-colors":{"variant":"base","order":5,"decl":{"transition":{"props":["color","backgroundColor","borderColor"],"ms":150,"ease":"ease-in-out"}}},
            "linear":{"variant":"base","order":6,"decl":{"transition":{"ease":"linear"}}},
            "bg-line":{"variant":"base","order":7,"decl":{"background":{"color":[0,0,0,1]}}},
            "hover:bg-raised":{"variant":"hover","order":8,"decl":{"background":{"color":[1,1,1,1]}}},
            "hidden":{"variant":"base","order":9,"decl":{"display":"none"}}
        },
        "root":{"fontSize":14},
        "keyframes":{
            "toast-in":[{"at":0,"opacity":0,"offsetY":8}],
            "spin":[{"at":1,"rotate":360}]
        }}"#,
    )
    .unwrap()
}

fn open<'a>(cx: &'a mut TestAppContext, batch: &str) -> (gpui::Entity<WindowView>, &'a mut VisualTestContext) {
    let (events, _rx) = unbounded_channel();
    let mut core = HostCore::new(events, std::sync::Arc::new(|_, _| {}));
    let mut tree = Tree::new();
    tree.apply(decode_batch(batch).unwrap()).unwrap();
    core.attach_static_page(1, 1, tree, styles());
    let core = Rc::new(RefCell::new(core));
    let (view, cx) = cx.add_window_view(|_, _| WindowView::new(core, 1));
    cx.run_until_parked();
    (view, cx)
}

/// Moves the test clock and delivers the frame the view asked for; returns how many frame
/// callbacks were waiting.
fn next_frame(cx: &mut VisualTestContext, by: Duration) -> usize {
    cx.executor().advance_clock(by);
    let n = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    n
}

const SVG: &str = r#"["c",4,"svg",{"className":"animate-spin size-4","svg":{"viewBox":"0 0 24 24","fill":"none","stroke":"currentColor"}}],["c",5,"path",{"svg":{"d":"M4 4h16"}}],["a",4,5]"#;

#[gpui::test]
fn toast_in_moves_and_settles_in_the_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, r#"[["c",2,"div",{"className":"box toast-in"}],["a",0,2]]"#);
    let top = |cx: &mut VisualTestContext| f32::from(view.read_with(cx, |v, _| v.bounds_of(2)).unwrap().origin.y);
    assert_eq!(top(cx), 8.0, "it starts 8px down");
    assert_eq!(view.read_with(cx, |v, _| v.opacity_of(2)), Some(0.0), "and transparent");
    next_frame(cx, ms(90));
    let y = top(cx);
    assert!(y > 0.0 && y < 4.0, "on its way up at 90 ms: {y}");
    next_frame(cx, ms(100));
    assert_eq!(top(cx), 0.0, "settled after 180 ms");
    assert_eq!(view.read_with(cx, |v, _| v.opacity_of(2)), None, "its own opacity again");
}

#[gpui::test]
fn spin_rotates_svg_only(cx: &mut TestAppContext) {
    let batch = format!(r#"[{SVG},["c",6,"div",{{"className":"animate-spin box"}}],["a",0,4],["a",0,6]]"#);
    let (view, cx) = open(cx, &batch);
    assert_eq!(view.read_with(cx, |v, _| v.rotation_of(4)), Some(0.0));
    next_frame(cx, ms(250));
    let r = view.read_with(cx, |v, _| v.rotation_of(4)).expect("the svg is rotated");
    assert!((r - 90.0).abs() < 0.5, "a quarter turn at 250 ms: {r}");
    // `rotate` is drawn on SVGs only (GPUI's svg transformation); a div keeps its place.
    assert_eq!(view.read_with(cx, |v, _| v.rotation_of(6)), None);
    let b = view.read_with(cx, |v, _| v.bounds_of(6)).unwrap();
    assert_eq!(b.size, gpui::size(px(100.), px(40.)));
    assert!(next_frame(cx, ms(16)) >= 1, "an infinite spin keeps asking for frames");
}

#[gpui::test]
fn still_page_requests_no_frames(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, r#"[["c",2,"div",{"className":"box transition-colors"}],["a",0,2]]"#);
    assert_eq!(next_frame(cx, ms(16)), 0, "nothing animated: no frame requested");
}

#[gpui::test]
fn idle_after_animation_requests_no_frames(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, r#"[["c",2,"div",{"className":"box toast-in"}],["a",0,2]]"#);
    assert_eq!(next_frame(cx, ms(16)), 1, "the running animation asked for the next frame");
    // Frames keep coming while it runs, and stop once it is over.
    let mut frames = 1;
    while next_frame(cx, ms(16)) == 1 {
        frames += 1;
        assert!(frames < 20, "180 ms is about 12 frames of 16 ms");
    }
    assert!(frames >= 10, "it ran for its 180 ms: {frames} frames");
    assert_eq!(view.read_with(cx, |v, _| v.opacity_of(2)), None);
    assert_eq!(next_frame(cx, ms(1000)), 0, "idle: no frame requested");
    assert_eq!(next_frame(cx, ms(1000)), 0);
}

#[gpui::test]
fn hover_colour_transitions(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, r#"[["c",2,"button",{"className":"box bg-line hover:bg-raised transition-colors linear"}],["a",0,2]]"#);
    let bg = |cx: &mut VisualTestContext| match view.read_with(cx, |v, _| v.background_of(2)) {
        Some(Fill::Color(b)) => b.as_solid().map(|c| c.to_rgb().r).expect("solid"),
        other => panic!("no background: {other:?}"),
    };
    assert!(bg(cx) < 0.01);
    let at = view.read_with(cx, |v, _| v.bounds_of(2)).unwrap().center();
    cx.simulate_mouse_move(point(at.x, at.y), None, gpui::Modifiers::default());
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.is_hovered(2)));
    // GPUI's hover layer leaves the transitioned background to the transition.
    assert_eq!(view.read_with(cx, |v, _| v.hover_background(2)), None);
    next_frame(cx, ms(75));
    let mid = bg(cx);
    assert!((mid - 0.5).abs() < 0.1, "halfway through 150 ms: {mid}");
    while next_frame(cx, ms(16)) > 0 {}
    assert!(bg(cx) > 0.99, "hovered colour reached");
}

#[test]
fn running_nodes_lists_what_runs() {
    let t = Transition { props: Some(vec![TransitionProp::Opacity]), ms: Some(100), ease: Some(Ease::Linear) };
    let spin = Animation { name: "spin".into(), ms: 1000, iterations: Iterations::INFINITE, ease: Ease::Linear };
    let frames = vec![Keyframe { at: 1.0, rotate: Some(360.0), ..Default::default() }];
    let own = Own { opacity: 1.0, offset: (0.0, 0.0) };
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.begin(t0);
    a.transition(1, TransitionProp::Opacity, Value::Number(1.0), Some(&t));
    a.animation(2, Some(&spin), &frames, own);
    assert!(a.finish());
    assert_eq!(a.running_nodes(), [2].into_iter().collect(), "a first sighting starts no transition");
    a.begin(t0 + ms(10));
    a.transition(1, TransitionProp::Opacity, Value::Number(0.0), Some(&t));
    a.animation(2, Some(&spin), &frames, own);
    assert!(a.finish());
    assert_eq!(a.running_nodes(), [1, 2].into_iter().collect());
    a.begin(t0 + ms(500));
    a.transition(1, TransitionProp::Opacity, Value::Number(0.0), Some(&t));
    a.animation(2, None, &frames, own);
    assert!(!a.finish());
    assert!(a.running_nodes().is_empty());
}

/// Two groups of 20 boxes with `extra` after them (no long list: nothing is a piece but what
/// animates).
fn with_boxes(extra: &str) -> String {
    let mut ops = vec![r#"["c",8,"div",{}],["c",9,"div",{}],["a",0,8],["a",0,9]"#.to_string()];
    ops.extend((10..50).map(|id| format!(r#"["c",{id},"div",{{"className":"box"}}],["a",{},{id}]"#, if id < 30 { 8 } else { 9 })));
    ops.push(extra.to_string());
    format!("[{}]", ops.join(","))
}

#[gpui::test]
fn display_none_subtree_does_not_animate(cx: &mut TestAppContext) {
    let batch = with_boxes(&format!(r#"["c",3,"div",{{"className":"hidden"}}],{SVG},["a",3,4],["a",0,3]"#));
    let (view, cx) = open(cx, &batch);
    assert_eq!(view.read_with(cx, |v, _| v.rotation_of(4)), None, "a hidden svg is not turned");
    assert_eq!(next_frame(cx, ms(16)), 0, "and asks for no frame");
    cx.run_until_parked();
    assert_eq!(next_frame(cx, ms(16)), 0);
}

#[gpui::test]
fn spin_svg_rotates_in_its_own_piece(cx: &mut TestAppContext) {
    let batch = with_boxes(&format!(r#"{SVG},["a",0,4]"#));
    let (view, cx) = open(cx, &batch);
    // The first frame measures the svg's piece; the next places it cached.
    assert!(next_frame(cx, ms(16)) >= 1);
    view.update(cx, |v, _| v.take_frame_profiles());
    let mut last = view.read_with(cx, |v, _| v.rotation_of(4)).expect("the svg is rotated");
    for _ in 0..10 {
        assert!(next_frame(cx, ms(50)) >= 1, "the spin keeps asking for frames");
        let r = view.read_with(cx, |v, _| v.rotation_of(4)).expect("the svg is rotated");
        assert!((r - last).rem_euclid(360.0) > 10.0, "50 ms turns it 18 degrees: {last} then {r}");
        last = r;
    }
    let profiles = view.update(cx, |v, _| v.take_frame_profiles());
    assert!(!profiles.is_empty(), "the spin's frames were profiled");
    for p in &profiles {
        assert!(p.nodes_built <= 2 && p.whole_tree_passes == 0, "{p:?}");
    }
    assert!(view.read_with(cx, |v, _| v.piece_roots()).contains(&4), "the svg is a piece");
}
