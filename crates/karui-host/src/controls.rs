//! Form controls that are not a text field: checkbox, radio and range `<input>`s, and what
//! `<label>` does for them; plus the keyboard of a number field (its text is a [`TextInput`] in
//! [`Mode::Number`]).
//!
//! A control is controlled the way a text field is (see `interact::InputState`): the view shows
//! its own state at once and tells the page (`change` with `checked`, or `input` with `value` as a
//! string); a prop that matches a state it sent is an echo and leaves the shown state alone, any
//! other prop replaces it, and a page that kept its old state says so with `__restoreChecked` /
//! `__restoreValue` (React DOM's restoreControlledState). So a fast double click shows (and sends)
//! checked then unchecked, whatever the page answers in between.
//!
//! Drawing: a native box (16 px, rounded square or circle), filled with `accent-color` when checked
//! (else the border colour: the node's `border-color`, else half its text colour); a range is a
//! track with a thumb. `appearance-none` leaves the drawing to the node's own classes, and
//! `sr-only` leaves an invisible 1x1 px box: the input can still be focused and takes its keys
//! (its label toggles it).
//!
//! `name` groups radios for the arrow keys only: the page decides what is checked.

use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{
    AnyElement, BorderStyle, Bounds, ClickEvent, Context, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, StyleRefinement, WeakEntity, Window, canvas, point, px, quad, size,
};
use karui_tree::{BODY, Decl, Node, NodeKind, Props, ROOT, Tag, Tree};

use crate::events;
use crate::interact::Shared;
use crate::text_input::Mode;
use crate::view::{Builder, WindowView};

/// A range's thumb diameter: the track runs between the thumb's centres at either end.
const THUMB: f32 = 16.0;
/// Sent states the page has not echoed yet are kept up to this many.
const IN_FLIGHT_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Checkbox,
    Radio,
    Range,
}

impl Kind {
    /// The control an element is, if it is one.
    pub(crate) fn of(tag: &Tag, props: &Props) -> Option<Kind> {
        if *tag != Tag::Input {
            return None;
        }
        match props.input_type.as_deref()? {
            "checkbox" => Some(Kind::Checkbox),
            "radio" => Some(Kind::Radio),
            "range" => Some(Kind::Range),
            _ => None,
        }
    }
}

/// The text-field mode of an `<input>` or `<textarea>` drawn as a [`crate::text_input::TextInput`],
/// or `None` for one that is not a text field.
pub(crate) fn text_mode(tag: &Tag, props: &Props) -> Option<Mode> {
    if *tag == Tag::Textarea {
        return Some(Mode::Text);
    }
    if *tag != Tag::Input {
        return None;
    }
    match props.input_type.as_deref() {
        None | Some("" | "text" | "search") => Some(Mode::Text),
        Some("password") => Some(Mode::Password),
        Some("number") => Some(Mode::Number),
        _ => None,
    }
}

/// What the view keeps about one control between frames.
pub(crate) struct ControlState {
    /// The checked state shown (a checkbox or radio).
    pub(crate) checked: bool,
    /// The `checked` prop as last applied.
    prop_checked: bool,
    /// States sent to the page that its `checked` prop has not echoed yet, oldest first.
    checked_in_flight: Vec<bool>,
    /// The value shown (a range).
    pub(crate) value: f64,
    /// The `value` prop as last applied.
    prop_value: Option<String>,
    /// Values sent to the page that its `value` prop has not echoed yet, oldest first.
    value_in_flight: Vec<f64>,
}

fn push_capped<T>(list: &mut Vec<T>, item: T) {
    list.push(item);
    if list.len() > IN_FLIGHT_MAX {
        list.remove(0);
    }
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

impl ControlState {
    fn new(props: &Props) -> ControlState {
        ControlState {
            checked: props.checked,
            prop_checked: props.checked,
            checked_in_flight: Vec::new(),
            value: Spec::range(props).initial(props),
            prop_value: props.value.clone(),
            value_in_flight: Vec::new(),
        }
    }

    /// Follows the props: an echo of a sent state is dropped from the in-flight list, anything
    /// else replaces what is shown. True when the checked state shown changed.
    fn sync(&mut self, props: &Props, kind: Kind) -> bool {
        let shown = self.checked;
        if self.prop_checked != props.checked {
            self.prop_checked = props.checked;
            match self.checked_in_flight.iter().position(|&sent| sent == props.checked) {
                Some(i) => {
                    self.checked_in_flight.drain(..=i);
                }
                None => {
                    self.checked_in_flight.clear();
                    self.checked = props.checked;
                }
            }
        }
        if kind == Kind::Range && self.prop_value != props.value {
            self.prop_value = props.value.clone();
            let value = Spec::range(props).initial(props);
            match self.value_in_flight.iter().position(|&sent| same(sent, value)) {
                Some(i) => {
                    self.value_in_flight.drain(..=i);
                }
                None => {
                    self.value_in_flight.clear();
                    self.value = value;
                }
            }
        }
        self.checked != shown
    }
}

/// A number or range input's `min`, `max` and `step`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spec {
    min: f64,
    max: f64,
    /// `None` for `step="any"`.
    step: Option<f64>,
    /// Decimals to print a value with (from how `step` and `min` are written); `None`: as needed.
    decimals: Option<usize>,
}

fn number(text: Option<&str>) -> Option<f64> {
    text.and_then(|t| t.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}

fn decimals(text: Option<&str>) -> usize {
    text.and_then(|t| t.trim().split_once('.')).map_or(0, |(_, frac)| frac.len())
}

impl Spec {
    /// A range: defaults 0, 100 and 1 (a `max` below `min` is `min`).
    pub(crate) fn range(props: &Props) -> Spec {
        let min = number(props.min.as_deref()).unwrap_or(0.0);
        let max = number(props.max.as_deref()).unwrap_or(100.0).max(min);
        Spec::with(props, min, max)
    }

    /// A number field: no bounds unless given.
    fn number(props: &Props) -> Spec {
        let min = number(props.min.as_deref()).unwrap_or(f64::NEG_INFINITY);
        let max = number(props.max.as_deref()).unwrap_or(f64::INFINITY).max(min);
        Spec::with(props, min, max)
    }

    fn with(props: &Props, min: f64, max: f64) -> Spec {
        let step = match props.step.as_deref().map(str::trim) {
            Some(s) if s.eq_ignore_ascii_case("any") => None,
            s => Some(number(s).filter(|v| *v > 0.0).unwrap_or(1.0)),
        };
        let decimals = step.map(|_| decimals(props.step.as_deref()).max(decimals(props.min.as_deref())).min(12));
        Spec { min, max, step, decimals }
    }

    /// Where the step grid starts.
    fn base(&self) -> f64 {
        if self.min.is_finite() { self.min } else { 0.0 }
    }

    /// The largest value on the grid that is not above `max`.
    fn top(&self) -> f64 {
        match self.step {
            Some(step) if self.max.is_finite() => self.base() + ((self.max - self.base()) / step + 1e-9).floor() * step,
            _ => self.max,
        }
    }

    fn clamp(&self, v: f64) -> f64 {
        v.min(self.top()).max(self.min)
    }

    /// Where value `v` sits on a range's track, 0 to 1. The track ends at the last grid value, not
    /// at `max` (the pointer maps through the same span, so thumb and pointer agree).
    pub(crate) fn fraction(&self, v: f64) -> f32 {
        let span = self.top() - self.min;
        if span > 0.0 { ((v - self.min) / span).clamp(0.0, 1.0) as f32 } else { 0.0 }
    }

    /// `v` on the nearest grid step, within `min` and `max`.
    pub(crate) fn snap(&self, v: f64) -> f64 {
        let v = match self.step {
            Some(step) => self.base() + ((v - self.base()) / step).round() * step,
            None => v,
        };
        self.clamp(v)
    }

    /// One step up (or down) from `v`, as `stepUp()` does: a value off the grid goes to the next
    /// grid value in that direction.
    fn step_from(&self, v: f64, up: bool) -> f64 {
        let step = self.step.unwrap_or(1.0);
        let n = (v - self.base()) / step;
        let on_grid = (n - n.round()).abs() < 1e-7;
        let n = match (up, on_grid) {
            (true, true) => n.round() + 1.0,
            (false, true) => n.round() - 1.0,
            (true, false) => n.ceil(),
            (false, false) => n.floor(),
        };
        self.clamp(self.base() + n * step)
    }

    /// A range's value from its `value` prop; without one, half way (as a browser does).
    fn initial(&self, props: &Props) -> f64 {
        match number(props.value.as_deref()) {
            Some(v) => self.snap(v),
            None => self.snap(self.min + (self.max - self.min) / 2.0),
        }
    }

    /// `v` as the page reads it: no trailing zeros, no float noise.
    pub(crate) fn format(&self, v: f64) -> String {
        let text = format!("{:.*}", self.decimals.unwrap_or(6), v);
        let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
        if text == "-0" { "0".into() } else { text.to_owned() }
    }
}

/// Every element of `tree` in document order.
fn elements(tree: &Tree) -> Vec<u64> {
    let mut out = Vec::new();
    let mut stack: Vec<u64> = tree.children(BODY).iter().rev().chain(tree.children(ROOT).iter().rev()).copied().collect();
    while let Some(id) = stack.pop() {
        if let Some(Node { kind: NodeKind::Element { .. }, children, .. }) = tree.node(id) {
            out.push(id);
            stack.extend(children.iter().rev().copied());
        }
    }
    out
}

fn element(tree: &Tree, id: u64) -> Option<(&Tag, &Props)> {
    match tree.node(id) {
        Some(Node { kind: NodeKind::Element { tag, props }, .. }) => Some((tag, props)),
        _ => None,
    }
}

/// The control a `<label>` is for: the element its `htmlFor` names, else the first form control
/// inside it.
fn labelled(tree: &Tree, label: u64) -> Option<u64> {
    let (_, props) = element(tree, label)?;
    if let Some(target) = props.html_for.as_deref() {
        return elements(tree).into_iter().find(|&id| element(tree, id).is_some_and(|(_, p)| p.id.as_deref() == Some(target)));
    }
    let mut stack: Vec<u64> = tree.children(label).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if let Some((tag, _)) = element(tree, id) {
            if matches!(tag, Tag::Input | Tag::Textarea | Tag::Select) {
                return Some(id);
            }
            stack.extend(tree.children(id).iter().rev().copied());
        }
    }
    None
}

/// The group radio `id` is in: the `form` around it (none outside one) and its `name`. `None` for
/// another element and for a radio without a name, which is in no group.
pub(crate) fn radio_key(tree: &Tree, id: u64) -> Option<(Option<u64>, &str)> {
    let (tag, props) = element(tree, id)?;
    let name = props.name.as_deref().filter(|n| !n.is_empty() && Kind::of(tag, props) == Some(Kind::Radio))?;
    let mut form = tree.parent(id);
    while form.is_some_and(|f| !element(tree, f).is_some_and(|(tag, _)| *tag == Tag::Form)) {
        form = form.and_then(|f| tree.parent(f));
    }
    Some((form, name))
}

/// The radios of `keep`'s group that take input, in document order (`keep` is kept even when it
/// does not).
fn radio_group(tree: &Tree, keep: u64) -> Vec<u64> {
    let Some(key) = radio_key(tree, keep) else { return Vec::new() };
    elements(tree)
        .into_iter()
        .filter(|&id| radio_key(tree, id) == Some(key) && (id == keep || !crate::tags::blocked(tree, id)))
        .collect()
}

/// `{"type":"change","target":id,"checked":bool}`.
pub(crate) fn change_json(target: u64, checked: bool) -> String {
    serde_json::json!({"type": "change", "target": target, "checked": checked}).to_string()
}

/// A control's default size (a browser's), where its classes set none. A checkbox or radio does
/// not shrink in a flex row.
pub(crate) fn default_size(kind: Kind, style: &mut StyleRefinement) {
    let (w, h) = match kind {
        Kind::Checkbox | Kind::Radio => (THUMB, THUMB),
        Kind::Range => (128.0, THUMB),
    };
    if style.size.width.is_none() {
        style.size.width = Some(px(w).into());
    }
    if style.size.height.is_none() {
        style.size.height = Some(px(h).into());
    }
    if kind != Kind::Range && style.flex_shrink.is_none() {
        style.flex_shrink = Some(0.0);
    }
}

/// What the native drawing of a control needs.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    checked: bool,
    /// Where a range's thumb is, 0 to 1.
    fraction: f32,
    accent: Option<Hsla>,
    border: Option<Hsla>,
    disabled: bool,
}

impl Look {
    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let text = window.text_style().color;
        let dim = |c: Hsla| if self.disabled { Hsla { a: c.a * 0.5, ..c } } else { c };
        let border = dim(self.border.unwrap_or(Hsla { a: text.a * 0.5, ..text }));
        let accent = dim(self.accent.unwrap_or(border));
        let white = dim(gpui::white());
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        match self.kind {
            Kind::Checkbox => {
                let fill = if self.checked { accent } else { gpui::transparent_black() };
                let edge = if self.checked { accent } else { border };
                window.paint_quad(quad(bounds, px(3.0), fill, px(1.0), edge, BorderStyle::Solid));
                if self.checked {
                    let at = |x: f32, y: f32| bounds.origin + point(px(x * w), px(y * h));
                    let mut path = PathBuilder::stroke(px((w.min(h) / 8.0).max(1.5)));
                    path.move_to(at(0.22, 0.52));
                    path.line_to(at(0.42, 0.72));
                    path.line_to(at(0.78, 0.30));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, white);
                    }
                }
            }
            Kind::Radio => {
                let d = w.min(h);
                let circle = Bounds::new(bounds.center() - point(px(d / 2.0), px(d / 2.0)), size(px(d), px(d)));
                let (fill, edge) = if self.checked { (accent, accent) } else { (gpui::transparent_black(), border) };
                window.paint_quad(quad(circle, px(d / 2.0), fill, px(1.0), edge, BorderStyle::Solid));
                if self.checked {
                    let dot = d * 0.4;
                    let inner = Bounds::new(bounds.center() - point(px(dot / 2.0), px(dot / 2.0)), size(px(dot), px(dot)));
                    window.paint_quad(quad(inner, px(dot / 2.0), white, px(0.0), white, BorderStyle::Solid));
                }
            }
            Kind::Range => {
                let thumb = THUMB.min(h).min(w);
                let track_h = 4.0_f32.min(h);
                let (left, cy) = (bounds.left(), bounds.center().y);
                let x = f32::from(left) + thumb / 2.0 + self.fraction * (w - thumb).max(0.0);
                let track = Bounds::new(point(left, cy - px(track_h / 2.0)), size(bounds.size.width, px(track_h)));
                window.paint_quad(quad(track, px(track_h / 2.0), border, px(0.0), border, BorderStyle::Solid));
                let done = Bounds::new(track.origin, size(px(x) - left, px(track_h)));
                window.paint_quad(quad(done, px(track_h / 2.0), accent, px(0.0), accent, BorderStyle::Solid));
                let knob = Bounds::new(point(px(x - thumb / 2.0), cy - px(thumb / 2.0)), size(px(thumb), px(thumb)));
                window.paint_quad(quad(knob, px(thumb / 2.0), accent, px(0.0), accent, BorderStyle::Solid));
            }
        }
    }
}

/// The controls' state between frames, inside `Interact`.
#[derive(Default)]
pub(crate) struct Controls {
    pub(crate) states: HashMap<u64, ControlState>,
    /// The controls the frame being built met.
    seen: HashSet<u64>,
    /// The reused pieces' nodes, which count as met (see `piece`).
    kept: crate::piece::Kept,
    /// Bumped whenever the checked state the controls show changes (or a control's state is
    /// dropped, so its prop shows again): the state variants read it (see `FrameInputs`).
    checked_gen: u64,
}

impl Controls {
    /// These nodes count as met this frame (a reused piece's, see `piece`).
    pub(crate) fn keep(&mut self, ids: &crate::piece::Kept) {
        self.kept = ids.clone();
    }

    /// Drops what a piece render marked (the frame's prune has run; the piece's record counts).
    pub(crate) fn forget_seen(&mut self) {
        self.seen.clear();
    }

    /// End of a frame: forgets the controls it did not meet.
    pub(crate) fn prune(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        let kept = std::mem::take(&mut self.kept);
        let before = self.states.len();
        self.states.retain(|id, _| seen.contains(id) || kept.contains(id));
        if self.states.len() != before {
            self.checked_gen += 1;
        }
    }

    /// Brings each control's shown state in step with its props before the frame's state pass
    /// reads it (a page that checks a box draws `has-[:checked]` and `peer-checked` in the same
    /// frame, not after the control is next built). Building the control syncs it again, a no-op.
    pub(crate) fn sync_props(&mut self, tree: &karui_tree::Tree) {
        for (id, state) in self.states.iter_mut() {
            if let Some((tag, props)) = element(tree, *id)
                && let Some(kind) = Kind::of(tag, props)
                && state.sync(props, kind)
            {
                self.checked_gen += 1;
            }
        }
    }

    /// Changes whenever [`WindowView::shown_checked`] may have.
    pub(crate) fn checked_gen(&self) -> u64 {
        self.checked_gen
    }
}

impl Builder<'_, '_> {
    /// Brings control `id`'s state in step with its props, and returns its native drawing (none
    /// under `appearance-none`).
    pub(crate) fn control(&mut self, id: u64, kind: Kind, props: &Props, decl: &Decl, disabled: bool) -> Option<AnyElement> {
        let controls = &mut self.interact.controls;
        controls.seen.insert(id);
        let state = controls.states.entry(id).or_insert_with(|| ControlState::new(props));
        if state.sync(props, kind) {
            controls.checked_gen += 1;
        }
        if decl.appearance_none == Some(true) {
            return None;
        }
        let spec = Spec::range(props);
        let look = Look {
            kind,
            checked: state.checked,
            fraction: spec.fraction(state.value),
            accent: decl.accent_color.as_ref().map(|c| crate::style_map::paint(c, &self.ctx)),
            border: decl.border_color.as_ref().map(|c| crate::style_map::paint(c, &self.ctx)),
            disabled,
        };
        Some(canvas(|_, _, _| (), move |bounds, _, window, _| look.paint(bounds, window)).size_full().into_any_element())
    }

    /// What a click (or press, on a range) on control `id` does; for a `<label>`, what a click on
    /// it does to its control. A blocked (disabled, inert) control does nothing.
    pub(crate) fn control_listeners(
        &mut self,
        mut el: gpui::Stateful<gpui::Div>,
        id: u64,
        tag: &Tag,
        kind: Option<Kind>,
        blocked: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let toggle = self.shared.toggle.clone();
        match kind {
            Some(Kind::Checkbox | Kind::Radio) => {
                el = el.on_click(self.cx.listener(move |this, _: &ClickEvent, window, cx| {
                    // The click is this control's, not the label's around it.
                    if toggle.claim(None, id) && !blocked {
                        this.toggle(id, window, cx);
                    }
                }));
            }
            Some(Kind::Range) if !blocked => {
                el = el.on_mouse_down(
                    MouseButton::Left,
                    self.cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.shared.dragging.set(Some(id));
                        this.range_at(id, ev.position.x, window, cx);
                    }),
                );
            }
            _ if *tag == Tag::Select => {
                el = el.on_click(self.cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if toggle.claim(None, id) && !blocked {
                        this.select_click(id, cx);
                    }
                }));
            }
            _ if *tag == Tag::Label => {
                el = el.on_click(self.cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if toggle.claim(None, id) {
                        this.label_click(id, window, cx);
                    }
                }));
            }
            _ => {}
        }
        el
    }
}

/// Window-level listeners a frame registers while it paints: a range drag follows the pointer
/// anywhere in the window until the button is released.
pub(crate) fn paint_listeners(shared: &Shared, view: WeakEntity<WindowView>, window: &mut Window) {
    let dragging = shared.dragging.clone();
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        let Some(id) = dragging.get().filter(|_| phase.bubble()) else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            dragging.set(None);
            return;
        }
        let x = ev.position.x;
        let _ = view.update(cx, |this, cx| this.range_at(id, x, window, cx));
    });
    let dragging = shared.dragging.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
        if phase.capture() {
            dragging.set(None);
        }
    });
}

impl WindowView {
    /// The checked state checkbox or radio `id` shows (`None` for a node that is not one).
    pub fn checked_of(&self, id: u64) -> Option<bool> {
        Some(self.interact.controls.states.get(&id)?.checked)
    }

    /// The value range `id` shows, as the page reads it.
    pub fn control_value(&self, id: u64) -> Option<String> {
        let state = self.interact.controls.states.get(&id)?;
        let core = self.core.try_borrow().ok()?;
        let (_, props) = element(core.tree(self.wc)?, id)?;
        Some(Spec::range(props).format(state.value))
    }

    /// Where range `id`'s thumb is drawn, 0 (min) to 1 (the track's end).
    pub fn range_thumb(&self, id: u64) -> Option<f32> {
        let state = self.interact.controls.states.get(&id)?;
        let core = self.core.try_borrow().ok()?;
        let (_, props) = element(core.tree(self.wc)?, id)?;
        Some(Spec::range(props).fraction(state.value))
    }

    /// The checked state each control shows, for the state variants (`peer-checked`, `has-*`).
    pub(crate) fn shown_checked(&self) -> HashMap<u64, bool> {
        self.interact.controls.states.iter().map(|(id, s)| (*id, s.checked)).collect()
    }

    /// Reads what an action on node `id` needs from the tree, if it is an element.
    fn read_node<T>(&self, id: u64, f: impl FnOnce(&Tree, &Tag, &Props) -> T) -> Option<T> {
        let core = self.core.try_borrow().ok()?;
        let tree = core.tree(self.wc)?;
        let (tag, props) = element(tree, id)?;
        Some(f(tree, tag, props))
    }

    /// A click on checkbox or radio `id`: a checkbox flips, an unchecked radio becomes checked
    /// (a checked one stays). The page hears `change` with the new state.
    pub(crate) fn toggle(&mut self, id: u64, _: &mut Window, cx: &mut Context<Self>) {
        let Some(Some((kind, props))) = self.read_node(id, |tree, tag, props| {
            let kind = Kind::of(tag, props).filter(|_| !crate::tags::blocked(tree, id))?;
            Some((kind, props.clone()))
        }) else {
            return;
        };
        let state = self.interact.controls.states.entry(id).or_insert_with(|| ControlState::new(&props));
        let checked = match kind {
            Kind::Checkbox => !state.checked,
            Kind::Radio if !state.checked => true,
            _ => return,
        };
        state.checked = checked;
        push_capped(&mut state.checked_in_flight, checked);
        if kind == Kind::Radio {
            self.uncheck_others(id);
        }
        self.interact.controls.checked_gen += 1;
        (self.sink)(change_json(id, checked));
        self.pieces.mark_nodes(&[id]);
        cx.notify();
    }

    /// Radio `id` was checked: the rest of its group shows unchecked, as in a browser.
    fn uncheck_others(&mut self, id: u64) {
        for other in self.read_node(id, |tree, _, _| radio_group(tree, id)).unwrap_or_default() {
            if other != id
                && let Some(state) = self.interact.controls.states.get_mut(&other)
                && state.checked
            {
                state.checked = false;
                push_capped(&mut state.checked_in_flight, false);
                self.pieces.mark_nodes(&[other]);
            }
        }
    }

    /// A click on `<label>` `label`: its checkbox or radio toggles; another control takes focus.
    fn label_click(&mut self, label: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Some((target, kind))) = self.read_node(label, |tree, _, _| {
            let target = labelled(tree, label)?;
            let (tag, props) = element(tree, target)?;
            Some((target, Kind::of(tag, props)))
        }) else {
            return;
        };
        match kind {
            Some(Kind::Checkbox | Kind::Radio) => self.toggle(target, window, cx),
            _ => {
                if let Some(handle) = self.handle_for(target, window, cx) {
                    window.focus(&handle, cx);
                }
            }
        }
    }

    /// Checkbox or radio `id` shows `checked` again: the page kept its old state.
    pub(crate) fn restore_checked(&mut self, id: u64, checked: bool, cx: &mut Context<Self>) {
        // A radio the page refused to check: the group shows what its props say again.
        let group = self.read_node(id, |tree, _, _| radio_group(tree, id)).unwrap_or_default();
        for other in group.into_iter().filter(|&other| !checked && other != id) {
            if let Some(state) = self.interact.controls.states.get_mut(&other) {
                state.checked_in_flight.clear();
                state.checked = state.prop_checked;
                self.pieces.mark_nodes(&[other]);
            }
        }
        if let Some(state) = self.interact.controls.states.get_mut(&id) {
            state.checked_in_flight.clear();
            state.prop_checked = checked;
            state.checked = checked;
            self.interact.controls.checked_gen += 1;
            self.pieces.mark_nodes(&[id]);
            cx.notify();
        }
    }

    /// Range `id` shows `value` again (the page kept its old value). False when `id` is no range.
    pub(crate) fn restore_range(&mut self, id: u64, value: &str, cx: &mut Context<Self>) -> bool {
        let Some(Some(spec)) = self.read_node(id, |_, tag, props| (Kind::of(tag, props) == Some(Kind::Range)).then(|| Spec::range(props)))
        else {
            return false;
        };
        let Some(state) = self.interact.controls.states.get_mut(&id) else { return false };
        state.value_in_flight.clear();
        state.prop_value = Some(value.to_owned());
        state.value = number(Some(value)).map_or(state.value, |v| spec.snap(v));
        self.pieces.mark_nodes(&[id]);
        cx.notify();
        true
    }

    /// The pointer at `x` on range `id` (pressed, or dragging): the value under it, snapped.
    fn range_at(&mut self, id: u64, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds_of(id) else { return };
        let Some(Some(spec)) = self.read_node(id, |tree, tag, props| {
            (Kind::of(tag, props) == Some(Kind::Range) && !crate::tags::blocked(tree, id)).then(|| Spec::range(props))
        }) else {
            return;
        };
        let thumb = THUMB.min(f32::from(bounds.size.width));
        let usable = (f32::from(bounds.size.width) - thumb).max(1.0);
        let fraction = ((f32::from(x - bounds.left()) - thumb / 2.0) / usable).clamp(0.0, 1.0) as f64;
        let value = spec.snap(spec.min + fraction * (spec.top() - spec.min));
        self.set_range(id, value, spec, true, window, cx);
    }

    /// Range `id` now shows `value`; the page hears it (at most once a frame while `throttled`).
    fn set_range(&mut self, id: u64, value: f64, spec: Spec, throttled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.interact.controls.states.get_mut(&id) else { return };
        if same(state.value, value) {
            return;
        }
        state.value = value;
        push_capped(&mut state.value_in_flight, value);
        let json = events::input_json(id, &spec.format(value));
        if throttled {
            self.shared.range_throttle.send(json, &self.sink, window);
        } else {
            (self.sink)(json);
        }
        self.pieces.mark_nodes(&[id]);
        cx.notify();
    }

    /// Keys for the focused control (the root element's key listener): Space toggles a checkbox
    /// or radio; arrows move through a radio group (checking the radio they land on), step a range
    /// (Home and End go to its ends) or step a number field.
    pub(crate) fn control_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.shared.focused.get() else { return };
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        if self.select_key(ev, cx) {
            return;
        }
        let key = ev.keystroke.key.as_str();
        if !matches!(key, "space" | "up" | "down" | "left" | "right" | "home" | "end") {
            return;
        }
        let Some(Some((kind, is_number, props))) = self.read_node(id, |tree, tag, props| {
            let (kind, is_number) = (Kind::of(tag, props), text_mode(tag, props) == Some(Mode::Number));
            if (kind.is_none() && !is_number) || crate::tags::blocked(tree, id) {
                return None;
            }
            Some((kind, is_number, props.clone()))
        }) else {
            return;
        };
        match (kind, key) {
            (Some(Kind::Checkbox | Kind::Radio), "space") => self.toggle(id, window, cx),
            (Some(Kind::Radio), "up" | "left" | "down" | "right") => {
                let Some(group) = self.read_node(id, |tree, _, _| radio_group(tree, id)) else { return };
                let Some(at) = group.iter().position(|&r| r == id) else { return };
                let next = match key {
                    "up" | "left" => group[(at + group.len() - 1) % group.len()],
                    _ => group[(at + 1) % group.len()],
                };
                if next == id {
                    return;
                }
                if let Some(handle) = self.handle_for(next, window, cx) {
                    window.focus(&handle, cx);
                }
                self.toggle(next, window, cx);
            }
            (Some(Kind::Range), _) => {
                let spec = Spec::range(&props);
                let Some(now) = self.interact.controls.states.get(&id).map(|s| s.value) else { return };
                let value = match key {
                    "right" | "up" => spec.step_from(now, true),
                    "left" | "down" => spec.step_from(now, false),
                    "home" => spec.min,
                    "end" => spec.top(),
                    _ => return,
                };
                self.set_range(id, value, spec, false, window, cx);
            }
            (None, "up" | "down") if is_number => {
                let Some(entity) = self.interact.inputs.get(&id).map(|s| s.entity.clone()) else { return };
                let spec = Spec::number(&props);
                let text = entity.read(cx).text().to_owned();
                let now = number(Some(&text)).unwrap_or_else(|| spec.clamp(0.0));
                let next = spec.format(spec.step_from(now, key == "up"));
                entity.update(cx, |input, cx| input.replace_all(&next, cx));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(min: &str, max: &str, step: &str) -> Props {
        Props { min: Some(min.into()), max: Some(max.into()), step: Some(step.into()), ..Default::default() }
    }

    #[test]
    fn snap_and_format() {
        let spec = Spec::range(&props("0", "1", "0.1"));
        assert_eq!(spec.format(spec.snap(0.34)), "0.3");
        assert_eq!(spec.format(spec.step_from(0.5, true)), "0.6");
        let spec = Spec::range(&props("0", "95", "10"));
        assert_eq!(spec.format(spec.snap(99.0)), "90", "max is clamped to the grid");
        let spec = Spec::range(&props("0", "1", "any"));
        assert_eq!(spec.format(spec.snap(1.0 / 3.0)), "0.333333");
    }

    #[test]
    fn step_from_an_off_grid_value_goes_to_the_grid() {
        let spec = Spec::number(&props("0", "20", "5"));
        assert_eq!(spec.step_from(14.0, true), 15.0);
        assert_eq!(spec.step_from(14.0, false), 10.0);
        assert_eq!(spec.step_from(20.0, true), 20.0);
    }
}
