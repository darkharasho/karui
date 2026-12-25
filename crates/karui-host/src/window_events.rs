//! Window-wide events: `mousemove` (one per frame), `mouseenter` / `mouseleave`, `keyup`, window
//! focus and blur, and `visibilitychange`; and the page-wide listener mask that decides which
//! node events are sent at all (see `Tree::listeners`).
//!
//! A node's own `onX` handlers are in its [`EventMask`]; a type that `document` or `window`
//! listens for is in the page mask. The union of both for the whole frame is `Shared::mask`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, KeyUpEvent, MouseMoveEvent, Window, WindowVisibility};
use karui_tree::{EventMask, Tree};
use serde_json::json;

use crate::edit::{selection_of, with_selection};
use crate::events;
use crate::interact::Shared;
use crate::view::{Builder, EventSink, WindowView};

/// At most one `mousemove` per frame: the first one goes out at once, the latest of the rest
/// follows when the next frame starts, so the page always ends on where the pointer stopped.
#[derive(Default)]
pub(crate) struct MoveThrottle {
    sent: Cell<bool>,
    trailing: RefCell<Option<String>>,
}

impl MoveThrottle {
    pub(crate) fn send(self: &Rc<Self>, json: String, sink: &EventSink, window: &mut Window) {
        if self.sent.get() {
            *self.trailing.borrow_mut() = Some(json);
            return;
        }
        self.sent.set(true);
        sink(json);
        let (this, sink) = (self.clone(), sink.clone());
        window.on_next_frame(move |window, _| {
            this.sent.set(false);
            let trailing = this.trailing.borrow_mut().take();
            if let Some(json) = trailing {
                this.send(json, &sink, window);
            }
        });
    }
}

impl MoveThrottle {
    /// Forgets the move waiting for the next frame (the drag it belonged to is over).
    pub(crate) fn cancel(&self) {
        self.trailing.borrow_mut().take();
    }
}

/// The union of the masks of every element in the tree and the page's listener mask.
pub(crate) fn frame_mask(tree: &Tree, elements: &[u64]) -> EventMask {
    let mut mask = tree.listeners();
    for id in elements {
        if let Some(karui_tree::Node { kind: karui_tree::NodeKind::Element { props, .. }, .. }) = tree.node(*id) {
            mask.insert(props.events);
        }
    }
    mask
}

/// A window-level event with no node: `focus`, `blur`.
fn window_json(kind: &str) -> String {
    json!({"type": kind, "target": null}).to_string()
}

/// `visibilitychange` with the new `state`.
fn visibility_json(visibility: WindowVisibility) -> String {
    let state = if visibility.is_visible() { "visible" } else { "hidden" };
    json!({"type": "visibilitychange", "state": state}).to_string()
}

impl Builder<'_, '_> {
    /// `mousemove` for node `id`: the topmost node under the pointer claims the event; it is sent
    /// (throttled) when that node or an ancestor has `onMouseMove`, or the page listens for it.
    /// Only built when some node or the page wants moves at all.
    pub(crate) fn move_listener(&self, el: gpui::Stateful<gpui::Div>, id: u64, relevant: bool) -> gpui::Stateful<gpui::Div> {
        if !self.shared.mask.get().contains(EventMask::MOUSE_MOVE) {
            return el;
        }
        let (sink, moved, throttle) = (self.sink.clone(), self.shared.moved.clone(), self.shared.throttle.clone());
        el.on_mouse_move(move |ev: &MouseMoveEvent, window, _| {
            if moved.claim(None, id) && relevant {
                let json = events::move_json(id, ev.position, &ev.modifiers);
                throttle.send(json, &sink, window);
            }
        })
    }
}

/// The window-level listeners a frame registers while it paints: the capture-phase reset that
/// makes "the first node to claim" a `mousemove` mean "the topmost".
pub(crate) fn paint_listeners(shared: &Shared, window: &mut Window) {
    let moved = shared.moved.clone();
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, _| {
        if phase.capture() {
            moved.reset();
        }
    });
    crate::scroll_events::paint_listeners(shared.wheeled.clone(), window);
}

/// `keyup` for the focused node: the listener the root element carries. GPUI hands key events to
/// the nodes on the focus path only, so a key released while nothing has focus is not heard (a
/// `keydown` is: see `WindowView::attach`).
impl WindowView {
    pub(crate) fn key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.shared.mask.get().contains(EventMask::KEY_UP) || events::is_modifier_key(&ev.keystroke) {
            return;
        }
        let focused = self.shared.focused.get();
        let field = focused.and_then(|id| self.interact.inputs.get(&id)).map(|state| &state.entity);
        let json = events::key_event_json("keyup", focused, &ev.keystroke);
        (self.sink)(with_selection(json, selection_of(field, cx)));
    }

    /// Reports the window gaining or losing focus (`focus` / `blur` on `window`) and showing or
    /// hiding (`visibilitychange`, as the platform tells: minimised, covered, suspended).
    pub(crate) fn attach_window_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A page starts out focused (the window is being activated as it opens), so only a
        // change from there is news.
        let focused = Cell::new(true);
        self._subs.push(cx.observe_window_activation(window, move |this, window, _| {
            let now = window.is_window_active();
            if focused.replace(now) != now {
                (this.sink)(window_json(if now { "focus" } else { "blur" }));
            }
        }));
        let sink = self.sink.clone();
        self._subs.push(window.observe_window_visibility(move |visibility, _, _| sink(visibility_json(visibility))));
    }
}
