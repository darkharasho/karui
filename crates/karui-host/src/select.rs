//! `<select>` and its `<option>`s.
//!
//! The closed select draws the chosen option's text and a chevron in the node's own box (its
//! classes). A click, or Space or Enter while it has focus, opens a popup in the window's overlay
//! layer, below the select (above it when it would not fit), listing the options; the popup takes
//! the node's font, text colour and background (a contrasting pair when the node has no opaque
//! background). Choosing an option, or Up and Down on the closed select, sends
//! `{"type":"change","target":id,"value":optionValue}`.
//!
//! A select is controlled the way a checkbox is (see `controls`): it shows its own choice at once,
//! a `value` prop that matches a choice it sent is an echo, any other prop replaces it, and a page
//! that kept its old value says so with `__restoreValue`.
//!
//! While the popup is open it consumes Escape, Enter, Space and the arrows: the window's key
//! interceptor does not forward them to the page, so Escape closes the popup and not the dialog
//! around it. A mouse press outside the popup closes it and still reaches the page.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, ElementId, Hsla, KeyDownEvent, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels,
    Point, ScrollHandle, ScrollbarMode, Scrollbars, SharedString, canvas, div, point, px,
};
use karui_tree::{Node, NodeKind, Props, Tag, Tree};

use crate::interact::Shared;
use crate::style_map::{base_refinement, paint};
use crate::view::{Builder, WindowView};

/// Sent choices the page has not echoed yet are kept up to this many.
const IN_FLIGHT_MAX: usize = 64;
/// Space above the first and below the last row of the popup.
const POPUP_PAD: f32 = 4.0;
/// The tallest the popup gets; a longer list scrolls.
const MAX_POPUP: f32 = 280.0;
/// Space kept between the popup and the window's edge.
const MARGIN: f32 = 4.0;

/// One `<option>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    pub(crate) value: String,
    pub(crate) label: String,
    pub(crate) disabled: bool,
}

fn text_under(tree: &Tree, id: u64, out: &mut String) {
    for &child in tree.children(id) {
        match tree.node(child).map(|n| &n.kind) {
            Some(NodeKind::Text(text)) => out.push_str(text),
            Some(NodeKind::Element { .. }) => text_under(tree, child, out),
            None => {}
        }
    }
}

/// The options of select `select`, in document order (an `<option>` inside another element, an
/// `<optgroup>`, counts). An option's value is its `value`, else its text.
pub(crate) fn choices(tree: &Tree, select: u64) -> Vec<Choice> {
    let mut out = Vec::new();
    let mut stack: Vec<u64> = tree.children(select).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(id) else { continue };
        if *tag == Tag::Option {
            let mut text = String::new();
            text_under(tree, id, &mut text);
            let label = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let value = props.value.clone().unwrap_or_else(|| label.clone());
            out.push(Choice { value, label, disabled: props.disabled });
        } else {
            stack.extend(tree.children(id).iter().rev().copied());
        }
    }
    out
}

/// The option shown for value `shown`: the one with that value, else the first that can be
/// chosen (as a browser's select does).
fn effective(list: &[Choice], shown: Option<&str>) -> Option<usize> {
    shown
        .and_then(|v| list.iter().position(|c| c.value == v))
        .or_else(|| list.iter().position(|c| !c.disabled))
        .or(if list.is_empty() { None } else { Some(0) })
}

/// The nearest option that can be chosen from `from` (exclusive) in direction `dir`.
fn next_enabled(list: &[Choice], from: Option<usize>, dir: i32) -> Option<usize> {
    let mut at = from.map_or(if dir > 0 { -1 } else { list.len() as i64 }, |f| f as i64);
    loop {
        at += i64::from(dir);
        if at < 0 || at >= list.len() as i64 {
            return None;
        }
        if !list[at as usize].disabled {
            return Some(at as usize);
        }
    }
}

fn change_json(target: u64, value: &str) -> String {
    serde_json::json!({"type": "change", "target": target, "value": value}).to_string()
}

/// What the view keeps about one select between frames.
struct SelectState {
    /// The value shown (`None`: the first option that can be chosen).
    shown: Option<String>,
    /// The `value` prop as last applied.
    prop: Option<String>,
    /// Values sent to the page that its `value` prop has not echoed yet, oldest first.
    in_flight: Vec<String>,
}

impl SelectState {
    fn new(props: &Props) -> SelectState {
        SelectState { shown: props.value.clone(), prop: props.value.clone(), in_flight: Vec::new() }
    }

    fn sync(&mut self, props: &Props) {
        if self.prop == props.value {
            return;
        }
        self.prop = props.value.clone();
        let Some(value) = &props.value else {
            self.in_flight.clear();
            return;
        };
        match self.in_flight.iter().position(|sent| sent == value) {
            Some(i) => {
                self.in_flight.drain(..=i);
            }
            None => {
                self.in_flight.clear();
                self.shown = Some(value.clone());
            }
        }
    }
}

/// The open popup.
struct Open {
    id: u64,
    /// The option the keyboard or pointer is on.
    active: Option<usize>,
    scroll: ScrollHandle,
    /// Where the last frame put the popup, and how tall its rows are.
    popup: Option<(Bounds<Pixels>, f32)>,
    /// The popup's bounds as painted (its width is its widest row's).
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// The selects' state between frames, inside `Interact`.
#[derive(Default)]
pub(crate) struct Selects {
    states: HashMap<u64, SelectState>,
    /// The selects the frame being built met.
    seen: HashSet<u64>,
    /// The reused pieces' nodes, which count as met (see `piece`).
    kept: crate::piece::Kept,
    open: Option<Open>,
}

impl Selects {
    /// These nodes count as met this frame (a reused piece's, see `piece`).
    pub(crate) fn keep(&mut self, ids: &crate::piece::Kept) {
        self.kept = ids.clone();
    }

    fn met(&self, id: u64) -> bool {
        self.seen.contains(&id) || self.kept.contains(&id)
    }

    /// Drops what a piece render marked (the frame's prune has run; the piece's record counts).
    pub(crate) fn forget_seen(&mut self) {
        self.seen.clear();
    }

    /// End of a frame: forgets the selects it did not meet (closing the popup of one that went).
    pub(crate) fn prune(&mut self, shared: &Shared) {
        let seen = std::mem::take(&mut self.seen);
        let kept = std::mem::take(&mut self.kept);
        self.states.retain(|id, _| seen.contains(id) || kept.contains(id));
        if self.open.as_ref().is_some_and(|o| !seen.contains(&o.id) && !kept.contains(&o.id)) {
            self.open = None;
            shared.select_open.set(None);
        }
    }
}

fn dim(c: Hsla, by: f32) -> Hsla {
    Hsla { a: c.a * by, ..c }
}

impl Builder<'_, '_> {
    /// Brings select `id`'s state in step with its props, and returns what its box holds: the
    /// chosen option's text and a chevron.
    pub(crate) fn select_child(&mut self, id: u64, props: &Props, disabled: bool) -> AnyElement {
        let selects = &mut self.interact.selects;
        selects.seen.insert(id);
        let state = selects.states.entry(id).or_insert_with(|| SelectState::new(props));
        state.sync(props);
        let list = choices(self.tree, id);
        let label = effective(&list, state.shown.as_deref()).map(|i| list[i].label.clone()).unwrap_or_default();
        let chevron = canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let color = window.text_style().color;
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let at = |x: f32, y: f32| bounds.origin + point(px(x * w), px(y * h));
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(0.1, 0.2));
                path.line_to(at(0.5, 0.8));
                path.line_to(at(0.9, 0.2));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .w(px(10.0))
        .h(px(7.0))
        .ml(px(6.0))
        .flex_shrink_0();
        let mut row = div()
            .flex()
            .items_center()
            .w_full()
            .child(
                // The box is as wide as the widest option (a hidden, zero-height column of every
                // label), so it does not change width with the choice.
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(0.0))
                            .overflow_hidden()
                            .invisible()
                            .flex()
                            .flex_col()
                            .children(list.iter().map(|c| div().child(SharedString::from(c.label.clone())))),
                    )
                    .child(SharedString::from(label)),
            )
            .child(chevron);
        if disabled {
            row = row.opacity(0.5);
        }
        row.into_any_element()
    }

    /// The popup of the open select, for the window's overlay layer (`None` when none is open).
    pub(crate) fn select_popup(&mut self) -> Option<AnyElement> {
        let open_id = self.interact.selects.open.as_ref()?.id;
        let tree = self.tree;
        let usable = match tree.node(open_id).map(|n| &n.kind) {
            Some(NodeKind::Element { tag: Tag::Select, props }) => {
                !props.hidden
                    && !crate::tags::blocked(tree, open_id)
                    && self.interact.selects.met(open_id)
                    && self.interact.has_or_gets_focus(open_id, self.window)
                    && self.last_bounds.borrow().contains_key(&open_id)
            }
            _ => false,
        };
        let Some(NodeKind::Element { props, .. }) = tree.node(open_id).map(|n| &n.kind).filter(|_| usable) else {
            self.interact.selects.open = None;
            self.shared.select_open.set(None);
            return None;
        };
        let bounds = self.last_bounds.borrow().get(&open_id).copied()?;
        let list = choices(tree, open_id);
        let styled = self.styled_decl(open_id, props);
        let decl = styled.decl();
        let root = self.styles.root();
        let font = decl.font_size.or(root.font_size).unwrap_or(14.0);
        let fg = decl.color.as_ref().or(root.color.as_ref()).map_or(gpui::black(), |c| paint(c, &self.ctx));
        let fallback = if fg.l > 0.5 { gpui::hsla(0.0, 0.0, 0.13, 1.0) } else { gpui::white() };
        let bg = match &decl.background {
            Some(karui_tree::Background::Color(c)) => Some(paint(c, &self.ctx)).filter(|c| c.a >= 0.95),
            None => None,
        }
        .unwrap_or(fallback);
        let text = base_refinement(decl, &self.ctx).text;

        // Below the select, or above it when that has more room and the list does not fit.
        let row_h = (font * 1.4 + 8.0).round();
        let want = (list.len() as f32 * row_h + 2.0 * POPUP_PAD + 2.0).min(MAX_POPUP);
        let (vw, vh) = self.ctx.viewport;
        let below = vh - f32::from(bounds.bottom()) - MARGIN;
        let above = f32::from(bounds.top()) - MARGIN;
        let up = want > below && above > below;
        let h = want.min(if up { above } else { below }.max(row_h + 2.0 * POPUP_PAD + 2.0));
        let width = f32::from(bounds.size.width).max(80.0);
        let x = f32::from(bounds.left()).min(vw - width - MARGIN).max(0.0);
        let y = if up { f32::from(bounds.top()) - h - 2.0 } else { f32::from(bounds.bottom()) + 2.0 };
        let popup = Bounds::new(point(px(x), px(y)), gpui::size(px(width), px(h)));

        let shown = self.interact.selects.states.get(&open_id).and_then(|s| s.shown.clone());
        let chosen = effective(&list, shown.as_deref());
        let open = self.interact.selects.open.as_mut()?;
        // The list may have changed since the active option was set.
        open.active = open.active.filter(|&i| i < list.len());
        open.popup = Some((popup, row_h));
        let active = open.active;
        let measured = open.measured.clone();
        let scroll = open.scroll.clone();

        let look = self.styles.scrollbar();
        let space = Scrollbars { x: ScrollbarMode::Never, y: ScrollbarMode::Auto, width: px(look.width), height: px(look.height) };
        // The page hears nothing of the list, as in a browser.
        let mouse = crate::scrollbar::Mouse { state: self.interact.scrollbars.entry(open_id).or_default().clone(), pressed: None };
        let bars = crate::scrollbar::scrollbars(Rc::new(scroll.clone()), look, &self.ctx, Some(mouse));

        let mut rows = Vec::new();
        for (i, choice) in list.iter().enumerate() {
            let mut row = div()
                .id(ElementId::NamedInteger("karui-select-option".into(), i as u64))
                .h(px(row_h))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(8.0))
                .overflow_hidden()
                .whitespace_nowrap();
            if choice.disabled {
                row = row.text_color(dim(fg, 0.4));
            } else {
                if active == Some(i) {
                    row = row.bg(dim(fg, 0.14));
                } else if chosen == Some(i) && active.is_none() {
                    row = row.bg(dim(fg, 0.07));
                }
                row = row
                    .cursor_pointer()
                    .on_mouse_move(self.cx.listener(move |this, _: &MouseMoveEvent, _, cx| this.select_hover(i, cx)))
                    .on_click(self.cx.listener(move |this, _: &ClickEvent, _, cx| this.select_choose(open_id, i, cx)));
            }
            rows.push(row.child(SharedString::from(choice.label.clone())));
        }

        // A press outside the popup (and not on the select itself, whose click toggles it) closes
        // it; the press still goes on to the page.
        let view = self.cx.entity().downgrade();
        let outside = canvas(
            |_, _, _| (),
            move |own, _, window, _| {
                let view = view.clone();
                // The canvas is inside the border: the popup is a pixel bigger on every side.
                let own = Bounds::new(own.origin - point(px(1.0), px(1.0)), own.size + gpui::size(px(2.0), px(2.0)));
                measured.set(Some(own));
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() && !own.contains(&ev.position) && !bounds.contains(&ev.position) {
                        let _ = view.update(cx, |this, cx| this.close_select(cx));
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let list = div()
            .id("karui-select-list")
            .h_full()
            .flex()
            .flex_col()
            .py(px(POPUP_PAD))
            .overflow_y_scroll()
            .scrollbars(space)
            .track_scroll(&scroll)
            .scroll_overlay(bars)
            .children(rows);
        let mut el = div()
            .id("karui-select-popup")
            .absolute()
            .left(px(x))
            .top(px(y))
            .min_w(px(width))
            .max_w(px((vw - x - MARGIN).max(width)))
            .h(px(h))
            .flex()
            .flex_col()
            .occlude()
            .bg(bg)
            .border_1()
            .border_color(dim(fg, 0.25))
            .rounded(px(4.0))
            .shadow_md();
        el.style().text = text;
        Some(el.text_color(fg).child(list).child(outside).into_any_element())
    }
}

impl WindowView {
    /// The value select `id` shows.
    pub fn select_value(&self, id: u64) -> Option<String> {
        let state = self.interact.selects.states.get(&id)?;
        let core = self.core.try_borrow().ok()?;
        let list = choices(core.tree(self.wc)?, id);
        effective(&list, state.shown.as_deref()).map(|i| list[i].value.clone())
    }

    /// The text select `id` shows in its box.
    pub fn select_label(&self, id: u64) -> Option<String> {
        let state = self.interact.selects.states.get(&id)?;
        let core = self.core.try_borrow().ok()?;
        let list = choices(core.tree(self.wc)?, id);
        effective(&list, state.shown.as_deref()).map(|i| list[i].label.clone())
    }

    /// The options of select `id` as (text, value, disabled) while its popup is open.
    pub fn select_popup_options(&self, id: u64) -> Option<Vec<(String, String, bool)>> {
        self.interact.selects.open.as_ref().filter(|o| o.id == id)?;
        let core = self.core.try_borrow().ok()?;
        Some(choices(core.tree(self.wc)?, id).into_iter().map(|c| (c.label, c.value, c.disabled)).collect())
    }

    /// Whether select `id`'s popup is open.
    pub fn select_is_open(&self, id: u64) -> bool {
        self.interact.selects.open.as_ref().is_some_and(|o| o.id == id)
    }

    /// Where the open popup was drawn.
    pub fn select_popup_bounds(&self) -> Option<Bounds<Pixels>> {
        let open = self.interact.selects.open.as_ref()?;
        open.measured.get().or(open.popup.map(|(b, _)| b))
    }

    /// The middle of option `index`'s row in the open popup (scrolled).
    pub fn select_option_center(&self, index: usize) -> Option<Point<Pixels>> {
        let open = self.interact.selects.open.as_ref()?;
        let (estimate, row_h) = open.popup?;
        let popup = open.measured.get().unwrap_or(estimate);
        let y = f32::from(popup.top()) + 1.0 + POPUP_PAD + (index as f32 + 0.5) * row_h + f32::from(open.scroll.offset().y);
        Some(point(popup.center().x, px(y)))
    }

    /// The option the pointer or keyboard is on in the open popup.
    pub fn select_active(&self) -> Option<usize> {
        self.interact.selects.open.as_ref()?.active
    }

    /// Reads select `id`'s list and shown option, if it is one that takes input.
    fn select_info(&self, id: u64) -> Option<(Vec<Choice>, Option<usize>)> {
        let core = self.core.try_borrow().ok()?;
        let tree = core.tree(self.wc)?;
        match tree.node(id).map(|n| &n.kind) {
            Some(NodeKind::Element { tag: Tag::Select, .. }) if !crate::tags::blocked(tree, id) => {}
            _ => return None,
        }
        let list = choices(tree, id);
        let shown = self.interact.selects.states.get(&id).and_then(|s| s.shown.as_deref());
        let at = effective(&list, shown);
        Some((list, at))
    }

    /// A click on select `id`: opens its popup, or closes it.
    pub(crate) fn select_click(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.interact.selects.open.as_ref().is_some_and(|o| o.id == id) {
            self.close_select(cx);
        } else {
            self.open_select(id, cx);
        }
    }

    fn open_select(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((list, at)) = self.select_info(id) else { return };
        if !self.interact.selects.states.contains_key(&id) {
            return;
        }
        let active = at.filter(|&i| !list[i].disabled);
        let scroll = ScrollHandle::new();
        self.interact.selects.open = Some(Open { id, active, scroll: scroll.clone(), popup: None, measured: Rc::default() });
        self.shared.select_open.set(Some(id));
        if let Some(i) = active {
            scroll.scroll_to_item(i);
        }
        self.pieces.mark_nodes(&[id]);
        cx.notify();
    }

    pub(crate) fn close_select(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.interact.selects.open.take() {
            self.shared.select_open.set(None);
            self.pieces.mark_nodes(&[open.id]);
            cx.notify();
        }
    }

    pub(crate) fn select_hover(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(open) = self.interact.selects.open.as_mut().filter(|o| o.active != Some(index)) {
            open.active = Some(index);
            cx.notify();
        }
    }

    /// Option `index` of select `id` was chosen in the popup: it closes, and the page hears of a
    /// new value. An option that cannot be chosen does nothing.
    pub(crate) fn select_choose(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        let Some((list, at)) = self.select_info(id) else { return };
        let Some(choice) = list.get(index).filter(|c| !c.disabled) else { return };
        self.close_select(cx);
        if at != Some(index) {
            self.select_commit(id, choice.value.clone(), cx);
        }
    }

    fn select_commit(&mut self, id: u64, value: String, cx: &mut Context<Self>) {
        let Some(state) = self.interact.selects.states.get_mut(&id) else { return };
        state.shown = Some(value.clone());
        state.in_flight.push(value.clone());
        if state.in_flight.len() > IN_FLIGHT_MAX {
            state.in_flight.remove(0);
        }
        (self.sink)(change_json(id, &value));
        self.pieces.mark_nodes(&[id]);
        cx.notify();
    }

    /// Select `id` shows `value` again: the page kept its old one. False when `id` is no select.
    pub(crate) fn restore_select(&mut self, id: u64, value: &str, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.interact.selects.states.get_mut(&id) else { return false };
        state.in_flight.clear();
        state.prop = Some(value.to_owned());
        state.shown = Some(value.to_owned());
        self.pieces.mark_nodes(&[id]);
        cx.notify();
        true
    }

    /// Keys for a focused select; true when it took the key. Closed: Space and Enter open the
    /// popup, Up and Down change the value. Open: Up, Down, Home and End move through the options,
    /// Enter and Space choose, Escape closes.
    pub(crate) fn select_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.shared.focused.get() else { return false };
        let Some((list, at)) = self.select_info(id) else { return false };
        let key = ev.keystroke.key.as_str();
        let open = self.interact.selects.open.as_ref().filter(|o| o.id == id).map(|o| o.active.filter(|&i| i < list.len()));
        match (open, key) {
            (Some(_), "escape") => self.close_select(cx),
            (Some(active), "up" | "down" | "home" | "end") => {
                let next = match key {
                    "up" => next_enabled(&list, active.or(at), -1),
                    "down" => next_enabled(&list, active.or(at), 1),
                    "home" => next_enabled(&list, None, 1),
                    _ => next_enabled(&list, None, -1),
                };
                if let (Some(next), Some(open)) = (next, self.interact.selects.open.as_mut()) {
                    open.active = Some(next);
                    open.scroll.scroll_to_item(next);
                    cx.notify();
                }
            }
            (Some(active), "enter" | "space") => match active {
                Some(i) => self.select_choose(id, i, cx),
                None => self.close_select(cx),
            },
            (None, "space" | "enter") => self.open_select(id, cx),
            (None, "up" | "down") => {
                let next = next_enabled(&list, at, if key == "up" { -1 } else { 1 });
                if let Some(next) = next {
                    self.select_commit(id, list[next].value.clone(), cx);
                }
            }
            _ => return false,
        }
        true
    }
}
