//! Interaction state of a window's view: what pointer, focus and text-field handling keep between
//! frames, and the parts of the node builder that attach them to elements.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, Context, Entity, FocusHandle, Hsla, MouseButton, MouseDownEvent, SharedString, StyleRefinement, Subscription, Window};
use gpui::Focusable as _;
use karui_tree::{AppRegion, EventMask, NodeKind};

use crate::commands::NodeFocus;
use crate::edit::{selection_of, with_selection};
use crate::events::{self, Pointer};
use crate::in_flight::{Change, InFlight};
use crate::text_input::{InputEvent, TextInput};
use crate::view::{Builder, WindowView};
use crate::window_events::MoveThrottle;

/// One text field (`<input>` or `<textarea>`): its entity, and what the page last heard from it.
pub(crate) struct InputState {
    pub(crate) entity: Entity<TextInput>,
    /// Edits sent to the page that it has not answered yet: a fast typist is ahead of it.
    pub(crate) in_flight: InFlight,
    /// The text as the page and the field last agreed on or changed it: what the next edit starts
    /// from.
    pub(crate) shown: SharedString,
    /// The `value` prop as last applied, as the field holds it (a textarea's line breaks are
    /// `\n`); `None` for an uncontrolled field.
    pub(crate) prop: Option<String>,
    pub(crate) _changed: Subscription,
    pub(crate) _focus: [Subscription; 2],
}

impl InputState {
    /// The page set `value` on its own: it replaces the text.
    fn replace(&mut self, value: &str, cx: &mut Context<WindowView>) {
        self.in_flight.clear();
        self.shown = self.entity.update(cx, |input, cx| {
            input.apply_value(value, cx);
            input.content()
        });
    }

    /// The page kept `value` for edit `seq`: the field shows it, with what was typed since.
    fn answer(&mut self, seq: u64, value: &str, cx: &mut Context<WindowView>) {
        let value = self.entity.read(cx).as_shown(value).into_owned();
        match self.in_flight.answer(seq, &value) {
            Some(text) => {
                let old = std::mem::replace(&mut self.shown, text.clone());
                if old != text {
                    let change = Change::between(&old, &text);
                    self.entity.update(cx, |input, cx| input.follow(text, |range| change.map_selection(range), cx));
                }
            }
            // Its edit is no longer in the text. A later edit's answer will say what is; with none
            // to come, this is the page's value.
            None if self.in_flight.is_empty() => self.replace(&value, cx),
            None => {}
        }
    }
}

/// A focusable node's handle, and the listeners that report its focus and blur.
pub(crate) struct FocusEntry {
    pub(crate) handle: FocusHandle,
    pub(crate) _subs: [Subscription; 2],
}

/// What the view keeps between frames about interaction.
#[derive(Default)]
pub(crate) struct Interact {
    /// What the borders take from each node that has any.
    pub(crate) borders: Rc<RefCell<HashMap<u64, gpui::Size<gpui::Pixels>>>>,
    pub(crate) inputs: HashMap<u64, InputState>,
    pub(crate) focus: HashMap<u64, FocusEntry>,
    /// Nodes whose `autoFocus` already took focus.
    pub(crate) auto_focused: HashSet<u64>,
    /// The focus change of the last press, held until the page answers its `mousedown`.
    held_focus: Option<HeldFocus>,
    /// Focus requests for nodes that have no handle yet; retried after the next frame.
    pub(crate) pending: Vec<NodeFocus>,
    /// Checkboxes, radios and ranges (see `controls`).
    pub(crate) controls: crate::controls::Controls,
    /// Selects and their open popup (see `select`).
    pub(crate) selects: crate::select::Selects,
    /// Details and dialogs and whether each is open (see `disclosure`).
    pub(crate) disclosure: crate::disclosure::Disclosures,
    /// What the mouse does with the scrollbars of each node that has any (see `scrollbar`).
    pub(crate) scrollbars: HashMap<u64, Rc<crate::scrollbar::Interaction>>,
    /// `karui-markdown` documents, their details' state and what they drew (see `markdown`).
    pub(crate) markdown: crate::markdown::MarkdownState,
}

/// Window-wide state the node listeners share.
/// Mouse presses the page can prevent: while it listens for `mousedown`, each is numbered, the
/// `mousedown` carries the number, and the focus change the press asked for waits for the page's
/// answer (`NodeFocus::Press`). A prevented one never happens, as in a browser: no blur, no focus.
/// With no listener nothing can prevent it, and focus moves at once.
#[derive(Default)]
pub(crate) struct Press {
    count: Cell<u64>,
    /// The number of the press being dispatched, if the page listens.
    current: Cell<Option<u64>>,
    /// The last number a `mousedown` was sent with: the one answer that counts.
    sent: Cell<Option<u64>>,
}

impl Press {
    /// A press begins (capture phase). Returns its number if the page can prevent it.
    pub(crate) fn begin(&self, listens: bool) -> Option<u64> {
        let press = listens.then(|| {
            self.count.set(self.count.get() + 1);
            self.count.get()
        });
        self.current.set(press);
        press
    }

    /// The number to send with this press's `mousedown`.
    fn send(&self) -> Option<u64> {
        let press = self.current.get();
        if press.is_some() {
            self.sent.set(press);
        }
        press
    }
}

impl Interact {
    /// Whether element `id` has focus, or the held press is to give it (the page has not
    /// answered its `mousedown` yet). Read from the window: a focus given just now is only
    /// reported to `Shared::focused` once drawn.
    pub(crate) fn has_or_gets_focus(&self, id: u64, window: &Window) -> bool {
        let Some(handle) = self.focus.get(&id).map(|entry| &entry.handle) else { return false };
        handle.is_focused(window) || self.held_focus.as_ref().is_some_and(|held| held.wanted.as_ref() == Some(handle))
    }
}

struct HeldFocus {
    press: u64,
    /// What had focus before the press, and has it still.
    from: Option<FocusHandle>,
    /// What the press gives focus to (`None`: nothing), unless the page prevents it.
    wanted: Option<FocusHandle>,
}

fn give_focus(to: &Option<FocusHandle>, window: &mut Window, cx: &mut Context<WindowView>) {
    match to {
        Some(handle) => window.focus(handle, cx),
        None => window.blur(cx),
    }
    cx.notify();
}

#[derive(Clone, Default)]
pub(crate) struct Shared {
    pub(crate) down: Rc<Pointer>,
    pub(crate) up: Rc<Pointer>,
    pub(crate) click: Rc<Pointer>,
    /// The node that has focus (reported by the focus listeners); key events go to it.
    pub(crate) focused: Rc<Cell<Option<u64>>>,
    pub(crate) hovered: Rc<RefCell<HashSet<u64>>>,
    /// The nodes hovered now that the page was sent `mouseenter` for, by node id: a node whose
    /// element changes GPUI identity (a piece made or undone, Task 13) gets a fresh hover state,
    /// and GPUI reports the hover again; the page hears it once. Each frame drops the nodes not
    /// drawn or not under the pointer once laid out (see `left_unsent`), and a new page empties it.
    pub(crate) entered: Rc<RefCell<HashSet<u64>>>,
    /// Nodes dropped from `entered` without a `mouseleave` (not drawn, or not under the
    /// pointer, in a frame just laid out): if GPUI still counts their element as hovered, its leave
    /// is sent when it comes.
    pub(crate) left_unsent: Rc<RefCell<HashSet<u64>>>,
    pub(crate) hover_built: Rc<RefCell<HashMap<u64, StyleRefinement>>>,
    /// The topmost node under the pointer for the `mousemove` being routed.
    pub(crate) moved: Rc<Pointer>,
    pub(crate) throttle: Rc<MoveThrottle>,
    /// The OS file drag in progress (see `drag`).
    pub(crate) drag: Rc<crate::drag::DragState>,
    /// Who handles the click being routed as a checkbox or radio toggle: the control itself, or
    /// (when the click is not on it) the label around it.
    pub(crate) toggle: Rc<Pointer>,
    /// The select whose popup is open: it takes Escape, Enter, Space and the arrows (the key
    /// interceptor does not forward them to the page).
    pub(crate) select_open: Rc<Cell<Option<u64>>>,
    /// The range whose thumb is being dragged.
    pub(crate) dragging: Rc<Cell<Option<u64>>>,
    /// At most one range `input` event a frame while dragging.
    pub(crate) range_throttle: Rc<MoveThrottle>,
    /// The topmost node under the pointer for the wheel event being routed.
    pub(crate) wheeled: Rc<Pointer>,
    /// Scroll offsets as of the last frame (`scroll` events are the changes).
    pub(crate) scroll_watch: Rc<crate::scroll_events::ScrollWatch>,
    /// The events some node of the last frame or the page itself wants (`window_events::frame_mask`).
    pub(crate) mask: Rc<Cell<EventMask>>,
    /// The mouse press whose focus change may wait for the page (see `Press`).
    pub(crate) press: Rc<Press>,
    /// The window moves and zooms drag regions asked for (recorded for tests only).
    pub(crate) gestures: Rc<RefCell<Vec<crate::view::WindowGesture>>>,
    /// The gradient bands each node's overlay painted in the last frame.
    pub(crate) gradients: crate::gradient::Painted,
    /// Each node's own GPUI background as last built (for tests).
    pub(crate) built_background: Rc<RefCell<HashMap<u64, gpui::Fill>>>,
    /// Each element's text colour as built (own or inherited), while pieces are in use (tests).
    pub(crate) built_text_color: Rc<RefCell<HashMap<u64, gpui::Hsla>>>,
    /// The page root's text style (tests).
    pub(crate) root_text: Rc<RefCell<gpui::TextStyleRefinement>>,
    /// The text style each element was last built with (tests).
    pub(crate) built_text_style: Rc<RefCell<HashMap<u64, Rc<gpui::TextStyleRefinement>>>>,
    /// Each node's own opacity as last built, when it has one (for tests).
    pub(crate) built_opacity: Rc<RefCell<HashMap<u64, f32>>>,
    /// Each node's own (backdrop blur, layer blur) sigmas as last built, when it has one (for tests).
    pub(crate) built_blur: Rc<RefCell<HashMap<u64, (Option<f32>, Option<f32>)>>>,
    /// Each SVG's rotation (degrees) as last drawn, when its animation rotates it (for tests).
    pub(crate) rotations: Rc<RefCell<HashMap<u64, f32>>>,
    /// The node and font size (px) of the last title tooltips GPUI built, in order (for tests).
    pub(crate) tooltips: Rc<RefCell<Vec<(u64, f32)>>>,
    /// The text selection in `select-text` blocks (see `selection`).
    pub(crate) selection: Rc<RefCell<crate::selection::Selection>>,
}


impl WindowView {
    /// Press `press` (sent to the page) has been dispatched, and whatever it focuses or blurs
    /// has: puts focus back on `from` until the page answers. GPUI reports focus changes when it
    /// draws, and this runs before that, so the page hears nothing of either move.
    pub(crate) fn hold_focus(&mut self, press: u64, from: Option<FocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        if self.shared.press.sent.get() != Some(press) {
            return;
        }
        let wanted = window.focused(cx);
        self.interact.held_focus = (wanted != from).then(|| {
            give_focus(&from, window, cx);
            HeldFocus { press, from, wanted }
        });
    }

    /// Runs a focus request from the page (`el.focus()`, `el.blur()`, `el.select()`). A node that
    /// is gone is ignored; one that has no handle yet waits for the next frame.
    pub fn node_focus(&mut self, op: NodeFocus, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_current_page();
        // A value, checked or open state the view holds draws in the node's piece (focus moves
        // redraw the whole window; a text field's answer redraws the field).
        if let NodeFocus::Restore(id, _) | NodeFocus::RestoreChecked(id, _) | NodeFocus::SetOpen(id, ..) = op {
            self.pieces.mark_nodes(&[id]);
        }
        match op.clone() {
            NodeFocus::Focus(id) => match self.handle_for(id, window, cx) {
                Some(handle) => {
                    window.focus(&handle, cx);
                    cx.notify();
                }
                None => self.interact.pending.push(op),
            },
            NodeFocus::Blur(id) => {
                if self.shared.focused.get() == Some(id) {
                    window.blur(cx);
                }
            }
            NodeFocus::Select(id) => match self.interact.inputs.get(&id) {
                Some(input) => input.entity.update(cx, |input, cx| input.select_all_text(cx)),
                None => self.interact.pending.push(op),
            },
            NodeFocus::ScrollTop(id, top) => {
                if !self.scroll_to(id, top, cx) {
                    self.interact.pending.push(op);
                }
            }
            NodeFocus::ScrollIntoView(id) => {
                if !self.scroll_into_view(id, cx) {
                    self.interact.pending.push(op);
                }
            }
            NodeFocus::Press(press, prevented) => {
                if self.shared.press.sent.get() != Some(press) {
                    return;
                }
                let held = self.interact.held_focus.take().filter(|held| held.press == press);
                if prevented {
                    self.keep_selection(cx);
                // Something else that moved focus meanwhile (`el.focus()`, a click on a label)
                // came after the press, and stands.
                } else if let Some(held) = held.filter(|held| window.focused(cx) == held.from) {
                    give_focus(&held.wanted, window, cx);
                }
            }
            NodeFocus::Restore(id, value) => {
                if let Some(state) = self.interact.inputs.get_mut(&id) {
                    state.prop = Some(state.entity.read(cx).as_shown(&value).into_owned());
                    state.replace(&value, cx);
                } else {
                    if !self.restore_range(id, &value, cx) {
                        self.restore_select(id, &value, cx);
                    }
                }
            }
            NodeFocus::Answer(id, seq, value) => {
                if let Some(state) = self.interact.inputs.get_mut(&id) {
                    state.answer(seq, &value, cx);
                    state.prop = Some(state.entity.read(cx).as_shown(&value).into_owned());
                }
            }
            NodeFocus::FocusNext(direction) => {
                if !self.focus_next(direction, window, cx) {
                    self.interact.pending.push(op);
                    cx.notify();
                }
            }
            NodeFocus::RestoreChecked(id, checked) => self.restore_checked(id, checked, cx),
            NodeFocus::SetOpen(id, open, close) => {
                if !self.set_open(id, open, close, cx) {
                    self.interact.pending.push(op);
                }
            }
        }
    }

    /// The focus handle of element `id`: its input's, or one made now (it is tracked by the
    /// element from the next frame on). `None` for a node that is not an element.
    pub(crate) fn handle_for(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
        // A disabled or inert node cannot be focused.
        if self.core.borrow().tree(self.wc).is_some_and(|tree| crate::tags::blocked(tree, id)) {
            return None;
        }
        if let Some(input) = self.interact.inputs.get(&id) {
            return Some(input.entity.read(cx).focus_handle(cx));
        }
        if let Some(entry) = self.interact.focus.get(&id) {
            return Some(entry.handle.clone());
        }
        let is_element = {
            let core = self.core.borrow();
            matches!(core.tree(self.wc)?.node(id)?.kind, NodeKind::Element { .. })
        };
        if !is_element {
            return None;
        }
        let handle = cx.focus_handle();
        self.interact.focus.insert(id, FocusEntry { _subs: focus_listeners(id, &handle, window, cx), handle: handle.clone() });
        Some(handle)
    }
}

impl Builder<'_, '_> {
    /// Sends the page a press as node `id`'s: `mousedown`, and `contextmenu` for the right button.
    pub(crate) fn press_sender(&self, id: u64, region: Option<AppRegion>, disabled: bool) -> impl Fn(&MouseDownEvent, &App) + 'static {
        let (sink, down, press) = (self.sink.clone(), self.shared.down.clone(), self.shared.press.clone());
        // A text field's `contextmenu` says what is selected in it: a menu reads it.
        let field = self.interact.inputs.get(&id).map(|state| state.entity.clone());
        move |ev, cx| {
            if !down.claim(region, id) || disabled {
                return;
            }
            sink(events::mouse_down_json(id, ev.position, ev.button, &ev.modifiers, press.send()));
            if ev.button == MouseButton::Right {
                let json = events::mouse_json("contextmenu", id, ev.position, ev.button, &ev.modifiers);
                sink(with_selection(json, selection_of(field.as_ref(), cx)));
            }
        }
    }

    /// Mouse listeners for node `id`: `mousedown` (and `contextmenu` on a right button) and
    /// `mouseup` go to the topmost node under the pointer, whatever its handlers, since
    /// `document` listeners may want them. A click is reported once, for the node that took the
    /// mouse press (the page bubbles it to the `onClick` handlers), but only when some node under
    /// the pointer has an `onClick` or the page listens for `click` on `document` or `window`
    /// (the page-wide listener mask, `Builder::page`). A disabled node takes the pointer and sends nothing, so
    /// the nodes around it do not react to it.
    pub(crate) fn pointer_listeners(
        &self,
        mut el: gpui::Stateful<gpui::Div>,
        id: u64,
        region: Option<AppRegion>,
        click: bool,
        disabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let pressed = self.press_sender(id, region, disabled);
        el = el.on_any_mouse_down(move |ev, _, cx| pressed(ev, cx));
        // A text field's `mouseup` says what is selected in it, as its `contextmenu` does:
        // selecting with the mouse sends no `input` or `keyup`.
        let field = self.interact.inputs.get(&id).map(|state| state.entity.clone());
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let (sink, up, field) = (self.sink.clone(), self.shared.up.clone(), field.clone());
            el = el.on_mouse_up(button, move |ev, _, cx| {
                if up.claim(region, id) && !disabled {
                    let json = events::mouse_json("mouseup", id, ev.position, ev.button, &ev.modifiers);
                    sink(with_selection(json, selection_of(field.as_ref(), cx)));
                }
            });
        }
        if click {
            let (sink, claims, down) = (self.sink.clone(), self.shared.click.clone(), self.shared.down.clone());
            el = el.on_click(move |ev, _, _| {
                if claims.claim(region, id) && !disabled {
                    let target = down.target().unwrap_or(id);
                    sink(events::mouse_json("click", target, ev.position(), MouseButton::Left, &ev.modifiers()));
                }
            });
        }
        el
    }

    /// The `TextInput` of `<input>` or `<textarea>` node `id` (`multi_line`), made on first sight and kept in step with the
    /// node's props.
    pub(crate) fn input_entity(
        &mut self,
        id: u64,
        props: &karui_tree::Props,
        hint: Option<Hsla>,
        transform: Option<karui_tree::TextTransform>,
        mode: crate::text_input::Mode,
        multi_line: bool,
    ) -> Entity<TextInput> {
        self.seen_inputs.insert(id);
        let placeholder = props.placeholder.as_deref().unwrap_or_default();
        // The placeholder follows `text-transform` (the typed text does not yet).
        let placeholder =
            crate::text_flow::shape_text(placeholder, Some(karui_tree::WhiteSpace::Pre), transform).into_owned();
        if !self.interact.inputs.contains_key(&id) {
            let value = props.value.clone().unwrap_or_default();
            let entity = self.cx.new(|cx| {
                let mut input = TextInput::new(placeholder.clone(), cx).multi_line(multi_line);
                input.apply_value(&value, cx);
                input
            });
            let changed = self.cx.subscribe(&entity, move |this, input, _: &InputEvent, cx| {
                let Some(state) = this.interact.inputs.get_mut(&id) else { return };
                let text = input.read(cx).content();
                // Only a controlled field's edits wait for an answer: an uncontrolled one gets none.
                let json = match state.prop.is_some() {
                    true => events::field_input_json(id, &text, state.in_flight.push(&state.shown, text.clone())),
                    false => events::input_json(id, &text),
                };
                state.shown = text;
                let selection = input.read(cx).selection_utf16();
                (this.sink)(with_selection(json, Some(selection)));
                crate::bench_drive::trace_event_sent(this.wc, id);
            });
            let handle = entity.read(self.cx).focus_handle(self.cx);
            let focus = focus_listeners(id, &handle, self.window, self.cx);
            let shown = entity.read(self.cx).content();
            let prop = props.value.as_deref().map(|v| entity.read(self.cx).as_shown(v).into_owned());
            let in_flight = InFlight::default();
            self.interact.inputs.insert(id, InputState { entity, in_flight, shown, prop, _changed: changed, _focus: focus });
        }
        let state = self.interact.inputs.get_mut(&id).expect("just inserted");
        let entity = state.entity.clone();
        // Compared as the field holds it: a CRLF prop matches the LF text the page restored.
        let now = props.value.as_deref().map(|v| entity.read(self.cx).as_shown(v));
        if state.prop.as_deref() != now.as_deref() {
            state.prop = now.map(|v| v.into_owned());
            if let Some(value) = &props.value {
                let echoed = state.in_flight.echoed(&entity.read(self.cx).as_shown(value));
                match echoed {
                    // The page caught up with what was typed.
                    Some(seq) => state.answer(seq, value, self.cx),
                    None => state.replace(value, self.cx),
                }
            }
        }
        entity.update(self.cx, |input, cx| {
            input.set_read_only(props.read_only);
            input.set_mode(mode, cx);
            input.set_placeholder(placeholder, hint, cx);
            input.set_rows(props.rows.map_or(crate::text_input::DEFAULT_ROWS, |rows| rows as usize), cx);
        });
        entity
    }

    /// Node `id` takes no input this frame (disabled, or inert): its text field ignores clicks, and
    /// focus inside it moves to the body (the page hears the blur). A node that keeps a focus
    /// handle is kept (seen) so the blur is reported.
    pub(crate) fn apply_blocked(&mut self, id: u64, blocked: bool) {
        let handle = match self.interact.inputs.get(&id) {
            Some(state) => {
                let entity = state.entity.clone();
                entity.update(self.cx, |input, cx| input.set_blocked(blocked, cx));
                Some(entity.read(self.cx).focus_handle(self.cx))
            }
            None if blocked => self.interact.focus.get(&id).map(|entry| {
                self.seen_focus.insert(id);
                entry.handle.clone()
            }),
            None => None,
        };
        if blocked && let Some(handle) = handle.filter(|h| h.is_focused(self.window)) {
            self.window.defer(self.cx, move |window, cx| {
                if handle.is_focused(window) {
                    window.blur(cx);
                }
            });
        }
    }

    /// The focus handle `track_focus` should use for element `id` (an input's own, or one made
    /// for a node that styles, reports or asks for focus); `None` for a node nothing focuses.
    pub(crate) fn focus_handle(&mut self, id: u64, wanted: bool) -> Option<FocusHandle> {
        if let Some(input) = self.interact.inputs.get(&id) {
            self.seen_focus.insert(id);
            return Some(input.entity.read(self.cx).focus_handle(self.cx));
        }
        if !wanted && !self.interact.focus.contains_key(&id) {
            return None;
        }
        self.seen_focus.insert(id);
        if !self.interact.focus.contains_key(&id) {
            let handle = self.cx.focus_handle();
            let subs = focus_listeners(id, &handle, self.window, self.cx);
            self.interact.focus.insert(id, FocusEntry { handle, _subs: subs });
        }
        Some(self.interact.focus[&id].handle.clone())
    }
}

/// Listeners that report focus and blur of `handle` as events of node `id`.
fn focus_listeners(id: u64, handle: &FocusHandle, window: &mut Window, cx: &mut Context<WindowView>) -> [Subscription; 2] {
    [
        cx.on_focus(handle, window, move |this, _, _| {
            this.shared.focused.set(Some(id));
            (this.sink)(events::node_json("focus", id));
        }),
        cx.on_blur(handle, window, move |this, _, _| {
            if this.shared.focused.get() == Some(id) {
                this.shared.focused.set(None);
            }
            (this.sink)(events::node_json("blur", id));
        }),
    ]
}

/// Whether the view records test-only diagnostics (built backgrounds, opacities, hover
/// refinements, gradient bands, rotations). Off in release builds of the host; on for unit tests
/// and for integration tests, which enable the `test-support` feature.
pub(crate) const RECORD_DIAGNOSTICS: bool = cfg!(any(test, feature = "test-support"));
