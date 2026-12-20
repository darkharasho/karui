//! The GPUI view of a window's node tree: elements, styles, the fixed-position overlay and the
//! auto-fill grid. Rendering reads the tree out of [`HostCore`]; it never writes to it.
//!
//! Interaction: `hover`, `active`, `focus`, `group-hover` and `disabled` variants go through
//! GPUI's state APIs; pointer and key events go to the page as JSON (see [`crate::events`]);
//! `<input>` is a [`TextInput`] entity; `-webkit-app-region` drags the window.
//!
//! Spike gaps (not drawn): `backdrop-blur`, `letter-spacing`, transitions, animations; images
//! and inline SVG are empty boxes until Task 13.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::Focusable as _;
use gpui::{
    AlignContent, AnyElement, App, Bounds, Context, ElementId, Entity, EntityId, Fill, FocusHandle, Hsla,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, SharedString, StyleRefinement, Subscription, Window,
    WindowControlArea, canvas, div, px,
};
use karui_tree::{
    AppRegion, BODY, Decl, Display, EventMask, GridCols, Node, NodeKind, Position, ROOT, ResolvedStyle, StyleTable,
    Tag, Tree,
};

use crate::commands::{HostCore, NodeFocus};
use crate::events::{self, Pointer};
use crate::style_map::{StyleCtx, autofill_columns, base_refinement, color, px_of};
use crate::text_input::{InputEvent, TextInput};

static WARNED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Prints `message` to stderr and records it, once per `key` for the whole process.
fn warn_once(key: String, message: String) {
    let mut seen = WARNED.lock().unwrap();
    if seen.get_or_insert_with(HashSet::new).insert(key) {
        eprintln!("{message}");
        WARNINGS.lock().unwrap().push(message);
    }
}

/// Every warning the view has printed so far, in order.
pub fn warnings() -> Vec<String> {
    WARNINGS.lock().unwrap().clone()
}

/// What a node's auto-fill grid assumed when it was last built.
struct AutoFillUse {
    min_px: f32,
    gap_px: f32,
    /// Horizontal padding and border: subtracted from the node's width to get the track area.
    inset_px: f32,
    used: u16,
}

type SharedBounds = Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>;

/// Sends a host event (JSON) to the page.
pub type EventSink = Rc<dyn Fn(String)>;

/// One `<input>`: its entity, and what the page last heard from it.
struct InputState {
    entity: Entity<TextInput>,
    /// Values sent to the page that its `value` prop has not echoed yet, oldest first. A prop
    /// that matches one of them is an echo (a fast typist is ahead of it), not a new value.
    in_flight: Vec<String>,
    /// The `value` prop as last applied.
    prop: Option<String>,
    _changed: Subscription,
    _focus: [Subscription; 2],
}

/// A focusable node's handle, and the listeners that report its focus and blur.
struct FocusEntry {
    handle: FocusHandle,
    _subs: [Subscription; 2],
}

/// What the view keeps between frames about interaction.
#[derive(Default)]
struct Interact {
    inputs: HashMap<u64, InputState>,
    focus: HashMap<u64, FocusEntry>,
    /// Nodes whose `autoFocus` already took focus.
    auto_focused: HashSet<u64>,
    /// Focus requests for nodes that have no handle yet; retried after the next frame.
    pending: Vec<NodeFocus>,
}

/// Window-wide state the node listeners share.
#[derive(Clone, Default)]
struct Shared {
    down: Rc<Pointer>,
    up: Rc<Pointer>,
    click: Rc<Pointer>,
    /// The node that has focus (reported by the focus listeners); key events go to it.
    focused: Rc<Cell<Option<u64>>>,
    hovered: Rc<RefCell<HashSet<u64>>>,
    hover_built: Rc<RefCell<HashMap<u64, StyleRefinement>>>,
}

pub struct WindowView {
    core: Rc<RefCell<HostCore>>,
    wc: u32,
    last_bounds: SharedBounds,
    autofill: Rc<RefCell<HashMap<u64, AutoFillUse>>>,
    /// The text system's family names, read once.
    fonts: Option<Vec<String>>,
    /// The `backgroundColor` window option: painted behind the page.
    background: Option<Hsla>,
    sink: EventSink,
    shared: Shared,
    interact: Interact,
    /// Window-level listeners (keys, bounds, activation), kept for as long as the view lives.
    _subs: Vec<Subscription>,
}

impl WindowView {
    pub fn new(core: Rc<RefCell<HostCore>>, wc: u32) -> WindowView {
        let sink: EventSink = {
            let core = core.clone();
            Rc::new(move |json| match core.try_borrow() {
                Ok(core) => core.send_event(wc, json),
                Err(_) => eprintln!("karui: dropped an event while the host core was busy"),
            })
        };
        WindowView {
            core,
            wc,
            last_bounds: Rc::default(),
            autofill: Rc::default(),
            fonts: None,
            background: None,
            sink,
            shared: Shared::default(),
            interact: Interact::default(),
            _subs: Vec::new(),
        }
    }

    pub fn with_background(mut self, background: Option<Hsla>) -> WindowView {
        self.background = background;
        self
    }

    /// Replaces where events go (tests read them; the default sends them to the page).
    pub fn with_sink(mut self, sink: EventSink) -> WindowView {
        self.sink = sink;
        self
    }

    /// Where node `id` was laid out in the last frame, in window coordinates.
    pub fn bounds_of(&self, id: u64) -> Option<Bounds<Pixels>> {
        self.last_bounds.borrow().get(&id).copied()
    }

    /// Whether the pointer is over node `id` (known for nodes with a `hover:` style).
    pub fn is_hovered(&self, id: u64) -> bool {
        self.shared.hovered.borrow().contains(&id)
    }

    /// The background of the `hover` refinement last built for node `id`.
    pub fn hover_background(&self, id: u64) -> Option<Hsla> {
        let built = self.shared.hover_built.borrow();
        let Fill::Color(background) = built.get(&id)?.background.as_ref()?;
        background.as_solid()
    }

    /// The text of the `<input>` node `id`, as the user sees it.
    pub fn input_text(&self, id: u64, cx: &App) -> Option<String> {
        Some(self.interact.inputs.get(&id)?.entity.read(cx).text().to_owned())
    }

    /// Hooks the view to its window: key events, window size and focus changes. Call once, when
    /// the window opens.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sink, focused) = (self.sink.clone(), self.shared.focused.clone());
        let this_window = window.window_handle().window_id();
        // An interceptor, not `on_key_down`: it sees every key, including those a binding
        // (Backspace in a text field) consumes.
        self._subs.push(cx.intercept_keystrokes(move |event, window, _| {
            if window.window_handle().window_id() == this_window && !events::is_modifier_key(&event.keystroke) {
                sink(events::key_json(focused.get(), &event.keystroke));
            }
        }));
        self._subs.push(cx.observe_window_bounds(window, |this, window, _| this.sync_window(window)));
        self._subs.push(cx.observe_window_activation(window, |this, window, _| this.sync_window(window)));
    }

    /// Tells the host core what the window looks like now.
    fn sync_window(&self, window: &Window) {
        let size = window.bounds().size;
        let Ok(mut core) = self.core.try_borrow_mut() else { return };
        if let Some(id) = core.window_of(self.wc) {
            core.window_changed(
                id,
                f32::from(size.width).round() as i32,
                f32::from(size.height).round() as i32,
                window.is_maximized(),
                window.is_window_active(),
            );
        }
    }

    /// Runs a focus request from the page (`el.focus()`, `el.blur()`, `el.select()`). A node that
    /// is gone is ignored; one that has no handle yet waits for the next frame.
    pub fn node_focus(&mut self, op: NodeFocus, window: &mut Window, cx: &mut Context<Self>) {
        match op {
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
        }
    }

    /// The focus handle of element `id`: its input's, or one made now (it is tracked by the
    /// element from the next frame on). `None` for a node that is not an element.
    fn handle_for(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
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

impl Render for WindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fonts = self
            .fonts
            .take()
            .unwrap_or_else(|| window.text_system().all_font_names());
        let core_rc = self.core.clone();
        let mut core = core_rc.borrow_mut();
        let Some((tree, styles)) = core.page_mut(self.wc) else {
            self.fonts = Some(fonts);
            return div().id(ElementId::Name("karui-window".into())).size_full().into_any_element();
        };
        self.last_bounds.borrow_mut().retain(|id, _| tree.node(*id).is_some());
        let view_id = cx.entity_id();
        let viewport_width = f32::from(window.viewport_size().width);
        let mut builder = Builder {
            tree,
            styles,
            ctx: StyleCtx { rem_px: 16.0, font_fallback: fonts, autofill_cols: 1 },
            last_bounds: self.last_bounds.clone(),
            autofill: self.autofill.clone(),
            seen_autofill: HashSet::new(),
            viewport_width,
            view_id,
            fixed: Vec::new(),
            window,
            cx,
            interact: &mut self.interact,
            shared: &self.shared,
            sink: &self.sink,
            seen_inputs: HashSet::new(),
            seen_focus: HashSet::new(),
            pointer_none: false,
            region: None,
            groups: Vec::new(),
        };

        let root_decl = builder.styles.root().clone();
        let root_style = base_refinement(&root_decl, &builder.ctx);

        let page = builder.container(ROOT, &root_decl);
        let body = builder.container(BODY, &root_decl);
        let overlay = builder.overlay();

        for class in builder.styles.take_unknown() {
            warn_once(format!("class {class}"), format!("karui: unknown class {class}"));
        }
        let Builder { ctx, seen_autofill, seen_inputs, seen_focus, .. } = builder;
        drop(core);
        self.autofill.borrow_mut().retain(|id, _| seen_autofill.contains(id));
        self.interact.inputs.retain(|id, _| seen_inputs.contains(id));
        self.interact.focus.retain(|id, _| seen_focus.contains(id) || seen_inputs.contains(id));
        self.fonts = Some(ctx.font_fallback);
        if !self.interact.pending.is_empty() {
            // Requests for nodes that had no handle: the frame just built made them.
            cx.defer_in(window, |this, window, cx| {
                for op in std::mem::take(&mut this.interact.pending) {
                    match op {
                        NodeFocus::Focus(id) if this.handle_for(id, window, cx).is_none() => {}
                        NodeFocus::Select(id) if !this.interact.inputs.contains_key(&id) => {}
                        op => this.node_focus(op, window, cx),
                    }
                }
            });
        }

        // Pointer routing: before any node's listener sees a mouse event, forget who claimed
        // the last one; after all of them, start a window drag if the claimer is a drag region.
        let shared = self.shared.clone();
        let router = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (down, up, click) = (shared.down.clone(), shared.up.clone(), shared.click.clone());
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                    if phase.capture() {
                        down.reset();
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                    if phase.capture() {
                        up.reset();
                        click.reset();
                    }
                });
                #[cfg(target_os = "linux")]
                {
                    let down = shared.down.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                        if phase.bubble() && event.button == MouseButton::Left && down.region() == Some(AppRegion::Drag) {
                            if event.click_count == 2 {
                                window.zoom_window();
                            } else {
                                window.start_window_move();
                            }
                        }
                    });
                }
            },
        )
        .absolute()
        .size_0();

        let mut root = div()
            .id(ElementId::Name("karui-window".into()))
            .relative()
            .size_full()
            .flex()
            .flex_col();
        // The root text style is the base every node inherits.
        root.style().text = root_style.text;
        root.style().background = match self.background {
            Some(color) => Some(Fill::from(color)),
            None => root_style.background,
        };
        root.child(router).child(page).child(body).child(overlay).into_any_element()
    }
}

/// A child's part in its parent's flow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Draws nothing in this parent (hidden, missing, fixed).
    Skip,
    Inline,
    Block,
}

/// What a node inherits from its ancestors besides text style.
#[derive(Clone)]
struct Inherited {
    pointer_none: bool,
    region: Option<AppRegion>,
    groups: Vec<SharedString>,
}

struct Builder<'a, 'c> {
    tree: &'a Tree,
    styles: &'a mut StyleTable,
    ctx: StyleCtx,
    last_bounds: SharedBounds,
    autofill: Rc<RefCell<HashMap<u64, AutoFillUse>>>,
    seen_autofill: HashSet<u64>,
    viewport_width: f32,
    view_id: EntityId,
    /// `position: fixed` nodes met while building, in tree order, with their z-index and what
    /// they inherit (a fixed node sits in the overlay, but inherits from where it is in the tree).
    fixed: Vec<(u64, i32, Inherited)>,
    window: &'a mut Window,
    cx: &'a mut Context<'c, WindowView>,
    interact: &'a mut Interact,
    shared: &'a Shared,
    sink: &'a EventSink,
    seen_inputs: HashSet<u64>,
    seen_focus: HashSet<u64>,
    /// `pointer-events: none` is inherited.
    pointer_none: bool,
    /// `-webkit-app-region` is inherited.
    region: Option<AppRegion>,
    /// The `group` ancestors' names, nearest last.
    groups: Vec<SharedString>,
}

impl Builder<'_, '_> {
    fn inherited(&self) -> Inherited {
        Inherited { pointer_none: self.pointer_none, region: self.region, groups: self.groups.clone() }
    }

    fn inherit(&mut self, from: Inherited) {
        self.pointer_none = from.pointer_none;
        self.region = from.region;
        self.groups = from.groups;
    }

    /// Container 0 (the page) or 1 (the body layer). The page carries the root decl; the body
    /// layer only the inherited text style, and sits over the page without taking space.
    fn container(&mut self, id: u64, root: &Decl) -> AnyElement {
        let kids = self.children(id, 0.0, None);
        let mut el = self.element(id, &kids);
        let mut style = base_refinement(root, &self.ctx);
        style.display = Some(gpui::Display::Block);
        if id == BODY {
            let text = style.text;
            style = Default::default();
            style.text = text;
            style.position = Some(gpui::Position::Absolute);
            style.inset.top = Some(px(0.).into());
            style.inset.left = Some(px(0.).into());
            style.inset.right = Some(px(0.).into());
            style.inset.bottom = Some(px(0.).into());
        }
        *el.style() = style;
        if id == ROOT {
            // Bare page: a click that lands on no node still reaches `document` listeners.
            el = self.pointer_listeners(el, ROOT, None, false);
        }
        el.children(kids.into_iter().map(|(_, e)| e)).into_any_element()
    }

    /// The window-sized layer for `position: fixed` nodes, by z-index (stable, so tree order
    /// breaks ties). A fixed node's insets are measured against the window, not its parent.
    fn overlay(&mut self) -> AnyElement {
        let mut built: Vec<(i32, u64, AnyElement)> = Vec::new();
        let mut next = 0;
        while next < self.fixed.len() {
            let (id, z, inherited) = self.fixed[next].clone();
            next += 1;
            self.inherit(inherited);
            if let Some(el) = self.node(id, 0.0, true) {
                built.push((z, id, el));
            }
        }
        built.sort_by_key(|(z, ..)| *z);
        let ids: Vec<Option<u64>> = built.iter().map(|(_, id, _)| Some(*id)).collect();
        let mut el = div().absolute().top_0().left_0().right_0().bottom_0();
        if !ids.is_empty() {
            el = el.on_children_prepainted(self.recorder(ids));
        }
        el.children(built.into_iter().map(|(.., e)| e)).into_any_element()
    }

    /// A bare element with the node's id and (when it has children) the bounds recorder.
    fn element(&self, id: u64, kids: &[(Option<u64>, AnyElement)]) -> gpui::Stateful<gpui::Div> {
        let mut el = div();
        if !kids.is_empty() {
            el = el.on_children_prepainted(self.recorder(kids.iter().map(|(id, _)| *id).collect()));
        }
        el.id(ElementId::Integer(id))
    }

    /// How a child takes part in its parent's flow (see `children`).
    fn flow(&mut self, id: u64) -> Flow {
        let Some(node) = self.tree.node(id) else { return Flow::Skip };
        let (tag, props) = match &node.kind {
            NodeKind::Text(_) => return Flow::Inline,
            NodeKind::Element { tag, props } => (tag, props),
        };
        if props.hidden {
            return Flow::Skip;
        }
        let mut decl = props
            .class_name
            .as_deref()
            .map(|c| self.styles.resolve(c).base.clone())
            .unwrap_or_default();
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        if decl.position == Some(Position::Fixed) {
            return Flow::Skip;
        }
        let inline_tag = matches!(
            tag,
            Tag::Span | Tag::Label | Tag::Button | Tag::Img | Tag::Svg | Tag::Input
        );
        if inline_tag && decl.display.is_none() { Flow::Inline } else { Flow::Block }
    }

    /// A row that holds a run of inline children, so they sit side by side and shrink-wrap.
    fn inline_row(justify: Option<AlignContent>) -> gpui::Div {
        let mut row = div();
        let style = row.style();
        style.display = Some(gpui::Display::Flex);
        style.flex_wrap = Some(gpui::FlexWrap::Wrap);
        style.align_items = Some(gpui::AlignItems::Baseline);
        style.justify_content = justify;
        row
    }

    /// Records the children's bounds, and asks for another frame when an auto-fill grid among
    /// them now fits a different number of columns than it was built with.
    fn recorder(&self, ids: Vec<Option<u64>>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let last = self.last_bounds.clone();
        let autofill = self.autofill.clone();
        let view_id = self.view_id;
        move |bounds, window, _| {
            let mut last = last.borrow_mut();
            let mut fills = autofill.borrow_mut();
            let mut changed = false;
            for (id, b) in ids.iter().zip(bounds) {
                let Some(id) = id else { continue };
                last.insert(*id, b);
                if let Some(fill) = fills.get_mut(id) {
                    let cols = autofill_columns(f32::from(b.size.width) - fill.inset_px, fill.min_px, fill.gap_px);
                    if cols != fill.used {
                        fill.used = cols;
                        changed = true;
                    }
                }
            }
            if changed {
                // Mid-draw, `notify` only marks the view dirty and schedules no frame; the
                // next-frame callback does both.
                window.on_next_frame(move |_, cx| cx.notify(view_id));
            }
        }
    }

    /// The visible children of `id` as `(node id, element)`. Fixed children are left for the
    /// overlay. `pad` is the horizontal padding of the ancestors, for the first-frame grid width.
    /// With `wrap_runs`, each run of inline children (text, span, label, button, img, svg, input
    /// with no `display`) goes into an anonymous row, as CSS's inline flow would line them up.
    fn children(&mut self, id: u64, pad: f32, wrap_runs: Option<Option<AlignContent>>) -> Vec<(Option<u64>, AnyElement)> {
        let tree = self.tree;
        let mut out = Vec::new();
        let mut run: Vec<(Option<u64>, AnyElement)> = Vec::new();
        for &child in tree.children(id) {
            let flow = self.flow(child);
            let Some(el) = self.node(child, pad, false) else { continue };
            match (wrap_runs, flow) {
                (Some(_), Flow::Inline) => run.push((Some(child), el)),
                (Some(justify), _) => {
                    self.flush_run(&mut run, justify, &mut out);
                    out.push((Some(child), el));
                }
                (None, _) => out.push((Some(child), el)),
            }
        }
        if let Some(justify) = wrap_runs {
            self.flush_run(&mut run, justify, &mut out);
        }
        out
    }

    fn flush_run(&self, run: &mut Vec<(Option<u64>, AnyElement)>, justify: Option<AlignContent>, out: &mut Vec<(Option<u64>, AnyElement)>) {
        if run.is_empty() {
            return;
        }
        let mut row = Self::inline_row(justify);
        row = row.on_children_prepainted(self.recorder(run.iter().map(|(id, _)| *id).collect()));
        out.push((None, row.children(run.drain(..).map(|(_, e)| e)).into_any_element()));
    }

    /// Mouse listeners for node `id`: `mousedown` (and `contextmenu` on a right button) and
    /// `mouseup` go to the topmost node under the pointer, whatever its handlers, since
    /// `document` listeners may want them. `click` only comes from nodes with an `onClick`.
    fn pointer_listeners(
        &self,
        mut el: gpui::Stateful<gpui::Div>,
        id: u64,
        region: Option<AppRegion>,
        click: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let (sink, down) = (self.sink.clone(), self.shared.down.clone());
        el = el.on_any_mouse_down(move |ev, _, _| {
            if !down.claim(region) {
                return;
            }
            sink(events::mouse_json("mousedown", id, ev.position, ev.button, &ev.modifiers));
            if ev.button == MouseButton::Right {
                sink(events::mouse_json("contextmenu", id, ev.position, ev.button, &ev.modifiers));
            }
        });
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let (sink, up) = (self.sink.clone(), self.shared.up.clone());
            el = el.on_mouse_up(button, move |ev, _, _| {
                if up.claim(region) {
                    sink(events::mouse_json("mouseup", id, ev.position, ev.button, &ev.modifiers));
                }
            });
        }
        if click {
            let (sink, claims) = (self.sink.clone(), self.shared.click.clone());
            el = el.on_click(move |ev, _, _| {
                if claims.claim(region) {
                    sink(events::mouse_json("click", id, ev.position(), MouseButton::Left, &ev.modifiers()));
                }
            });
        }
        el
    }

    /// The `TextInput` of `<input>` node `id`, made on first sight and kept in step with the
    /// node's props.
    fn input_entity(&mut self, id: u64, props: &karui_tree::Props, hint: Option<Hsla>) -> Entity<TextInput> {
        self.seen_inputs.insert(id);
        let placeholder = props.placeholder.clone().unwrap_or_default();
        if !self.interact.inputs.contains_key(&id) {
            let value = props.value.clone().unwrap_or_default();
            let entity = self.cx.new(|cx| {
                let mut input = TextInput::new(placeholder.clone(), cx);
                input.apply_value(&value, cx);
                input
            });
            let changed = self.cx.subscribe(&entity, move |this, input, _: &InputEvent, cx| {
                let text = input.read(cx).text().to_owned();
                if let Some(state) = this.interact.inputs.get_mut(&id) {
                    state.in_flight.push(text.clone());
                    if state.in_flight.len() > 64 {
                        state.in_flight.remove(0);
                    }
                }
                (this.sink)(events::input_json(id, &text));
            });
            let handle = entity.read(self.cx).focus_handle(self.cx);
            let focus = focus_listeners(id, &handle, self.window, self.cx);
            self.interact.inputs.insert(
                id,
                InputState { entity, in_flight: Vec::new(), prop: props.value.clone(), _changed: changed, _focus: focus },
            );
        }
        let state = self.interact.inputs.get_mut(&id).expect("just inserted");
        let entity = state.entity.clone();
        if state.prop != props.value {
            state.prop = props.value.clone();
            if let Some(value) = &props.value {
                match state.in_flight.iter().position(|sent| sent == value) {
                    // The page caught up with what was typed.
                    Some(i) => {
                        state.in_flight.drain(..=i);
                    }
                    None => {
                        state.in_flight.clear();
                        entity.update(self.cx, |input, cx| input.apply_value(value, cx));
                    }
                }
            }
        }
        entity.update(self.cx, |input, cx| input.set_placeholder(placeholder, hint, cx));
        entity
    }

    /// The focus handle `track_focus` should use for element `id` (an input's own, or one made
    /// for a node that styles, reports or asks for focus); `None` for a node nothing focuses.
    fn focus_handle(&mut self, id: u64, wanted: bool) -> Option<FocusHandle> {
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

    /// One node as an element, or `None` when it draws nothing here (hidden, missing, or fixed
    /// and so drawn by the overlay).
    fn node(&mut self, id: u64, pad: f32, in_overlay: bool) -> Option<AnyElement> {
        let tree = self.tree;
        let Node { kind, .. } = tree.node(id)?;
        let (tag, props) = match kind {
            NodeKind::Text(text) => return Some(SharedString::from(text.clone()).into_any_element()),
            NodeKind::Element { tag, props } => (tag, props),
        };
        if props.hidden {
            return None;
        }
        let resolved: Option<Arc<ResolvedStyle>> = props.class_name.as_deref().map(|c| self.styles.resolve(c));
        let disabled = props.disabled;
        let mut decl = resolved.as_ref().map(|r| r.base.clone()).unwrap_or_default();
        if disabled && let Some(d) = resolved.as_ref().and_then(|r| r.disabled.as_ref()) {
            decl.merge_from(d);
        }
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        if decl.position == Some(Position::Fixed) && !in_overlay {
            self.fixed.push((id, decl.z_index.unwrap_or(0), self.inherited()));
            return None;
        }
        if let Tag::Unknown(name) = tag {
            warn_once(format!("tag {name}"), format!("karui: unknown tag {name}"));
        }

        let inset = |l: &Option<karui_tree::Len>| px_of(*l).unwrap_or(0.0);
        let own_pad = inset(&decl.padding_left) + inset(&decl.padding_right);
        let own_inset = own_pad
            + decl.border_left_width.unwrap_or(0.0)
            + decl.border_right_width.unwrap_or(0.0);
        let mut ctx_cols = None;
        if decl.display == Some(Display::Grid)
            && let Some(GridCols::AutoFill { min_px }) = decl.grid_cols
        {
            let gap_px = px_of(decl.column_gap).unwrap_or(0.0);
            let width = match self.last_bounds.borrow().get(&id) {
                Some(b) => f32::from(b.size.width) - own_inset,
                None => self.viewport_width - pad - own_inset,
            };
            let cols = autofill_columns(width, min_px, gap_px);
            self.seen_autofill.insert(id);
            self.autofill
                .borrow_mut()
                .insert(id, AutoFillUse { min_px, gap_px, inset_px: own_inset, used: cols });
            ctx_cols = Some(cols);
        }

        // What the children inherit from this node.
        let saved = self.inherited();
        let nearest_group = saved.groups.last().cloned();
        let own_group = resolved.as_ref().filter(|r| r.is_group).map(|_| SharedString::from(format!("karui-group-{id}")));
        let pointer_none = decl.pointer_events_none.unwrap_or(self.pointer_none);
        let parent_region = self.region;
        let region = decl.app_region.or(parent_region);
        self.pointer_none = pointer_none;
        self.region = region;
        if let Some(group) = &own_group {
            self.groups.push(group.clone());
        }

        // Children: a text field for a text input, nothing for a replaced element (Task 13
        // draws those).
        let mut input_child: Option<AnyElement> = None;
        let text_input = matches!(tag, Tag::Input)
            && matches!(props.input_type.as_deref(), None | Some("" | "text" | "search"));
        // Without a `display`, a CSS element is a block. GPUI has no inline flow, so a block
        // whose children are all inline-level becomes a baseline row (and shrink-wraps them),
        // and in a mixed block each run of inline children gets an anonymous row.
        let justify = match decl.text_align {
            Some(karui_tree::TextAlign::Center) => Some(AlignContent::Center),
            Some(karui_tree::TextAlign::Right) => Some(AlignContent::FlexEnd),
            _ => None,
        };
        let (mut as_row, mut wrap) = (false, None);
        if decl.display.is_none() {
            let flows: Vec<Flow> = tree.children(id).iter().map(|&c| self.flow(c)).collect();
            let inline = flows.iter().filter(|f| **f == Flow::Inline).count();
            let block = flows.iter().filter(|f| **f == Flow::Block).count();
            let element_child = tree.children(id).iter().zip(&flows).any(|(c, f)| {
                *f == Flow::Inline && matches!(tree.node(*c).map(|n| &n.kind), Some(NodeKind::Element { .. }))
            });
            as_row = block == 0 && inline > 0 && (inline > 1 || element_child);
            if block > 0 && inline > 0 {
                wrap = Some(justify);
            }
        }
        let kids: Vec<(Option<u64>, AnyElement)> = match tag {
            Tag::Img | Tag::Svg | Tag::Path | Tag::Rect | Tag::Circle => Vec::new(),
            Tag::Input if text_input => {
                let hint = resolved.as_ref().and_then(|r| r.placeholder.as_ref()).and_then(|d| d.color).map(color);
                input_child = Some(self.input_entity(id, props, hint).into_any_element());
                Vec::new()
            }
            Tag::Input => {
                let shown = props.value.as_deref().filter(|v| !v.is_empty());
                let text = SharedString::from(shown.or(props.placeholder.as_deref()).unwrap_or("").to_owned());
                input_child = Some(text.into_any_element());
                Vec::new()
            }
            _ => self.children(id, pad + own_pad, wrap),
        };
        self.inherit(saved);

        let saved_cols = self.ctx.autofill_cols;
        self.ctx.autofill_cols = ctx_cols.unwrap_or(saved_cols);
        let mut style = base_refinement(&decl, &self.ctx);
        self.ctx.autofill_cols = saved_cols;
        if style.display.is_none() {
            if text_input {
                // The text sits in the middle of the box, as in a browser's input.
                style.display = Some(gpui::Display::Flex);
                style.align_items = Some(gpui::AlignItems::Center);
                if style.overflow.x.is_none() {
                    style.overflow.x = Some(gpui::Overflow::Hidden);
                }
            } else if as_row {
                style.display = Some(gpui::Display::Flex);
                style.flex_wrap = Some(gpui::FlexWrap::Wrap);
                style.align_items = Some(gpui::AlignItems::Baseline);
                style.justify_content = justify;
            } else {
                style.display = Some(gpui::Display::Block);
            }
        }
        let (scroll_x, scroll_y) = (
            style.overflow.x == Some(gpui::Overflow::Scroll),
            style.overflow.y == Some(gpui::Overflow::Scroll),
        );

        let mut el = self.element(id, &kids);
        *el.style() = style;
        // Overflow last: `overflow_*_scroll` writes the same base style.
        if scroll_x {
            el = el.overflow_x_scroll();
        }
        if scroll_y {
            el = el.overflow_y_scroll();
        }

        // Interaction states. The refinements hold only what the variant sets; GPUI lays them
        // over the base style while the state is on.
        if let Some(r) = resolved.as_ref().filter(|_| !pointer_none) {
            let hover = if disabled { r.disabled_hover.as_ref() } else { r.hover.as_ref() };
            if let Some(hover) = hover {
                let refinement = base_refinement(hover, &self.ctx);
                self.shared.hover_built.borrow_mut().insert(id, refinement.clone());
                let hovered = self.shared.hovered.clone();
                el = el
                    .hover(move |_| refinement)
                    .on_hover(move |on, _, _| {
                        if *on {
                            hovered.borrow_mut().insert(id);
                        } else {
                            hovered.borrow_mut().remove(&id);
                        }
                    });
            }
            if !disabled && let Some(active) = &r.active {
                let refinement = base_refinement(active, &self.ctx);
                el = el.active(move |_| refinement);
            }
            if let (Some(group_hover), Some(group)) = (&r.group_hover, nearest_group) {
                let refinement = base_refinement(group_hover, &self.ctx);
                el = el.group_hover(group, move |_| refinement);
            }
        }
        if let Some(group) = own_group {
            el = el.group(group);
        }
        let wants_focus = resolved.as_ref().is_some_and(|r| r.focus.is_some() || r.focus_visible.is_some())
            || props.events.contains(EventMask::FOCUS)
            || props.events.contains(EventMask::BLUR)
            || props.auto_focus;
        if !pointer_none && let Some(handle) = self.focus_handle(id, wants_focus) {
            el = el.track_focus(&handle);
            if let Some(r) = &resolved {
                if let Some(focus) = &r.focus {
                    let refinement = base_refinement(focus, &self.ctx);
                    el = el.focus(move |_| refinement);
                }
                if let Some(focus) = &r.focus_visible {
                    let refinement = base_refinement(focus, &self.ctx);
                    el = el.focus_visible(move |_| refinement);
                }
            }
            if props.auto_focus && self.interact.auto_focused.insert(id) {
                self.window.defer(self.cx, move |window, cx| window.focus(&handle, cx));
            }
        }
        // App regions: a drag node moves the window (natively on Windows and macOS); a no-drag
        // node inside one must not be part of it, so it takes the pointer away from it.
        match decl.app_region {
            Some(AppRegion::Drag) => el = el.window_control_area(WindowControlArea::Drag),
            Some(AppRegion::NoDrag) if parent_region == Some(AppRegion::Drag) => el = el.occlude(),
            _ => {}
        }
        if !pointer_none && !disabled {
            el = self.pointer_listeners(el, id, region, props.events.contains(EventMask::CLICK));
        }
        // A fixed node covers what is behind it, as in a browser.
        if decl.position == Some(Position::Fixed) && !pointer_none {
            el = el.occlude();
        }
        Some(el.children(kids.into_iter().map(|(_, e)| e)).children(input_child).into_any_element())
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
