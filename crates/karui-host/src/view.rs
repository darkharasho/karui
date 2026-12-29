//! The GPUI view of a window's node tree: elements, styles and the fixed-position overlay.
//! Rendering reads the tree out of [`HostCore`]; it never writes to it.
//!
//! Interaction: `hover`, `active`, `focus` and `group-hover` variants go through GPUI's state
//! APIs; `disabled`, open, last, peer, has-*, group-focus-*, width and root-attribute variants
//! come from a per-frame state pass (see [`crate::variants`]); pointer and key events go to the
//! page as JSON (see [`crate::events`]);
//! a text-like `<input>` or a `<textarea>` is a [`TextInput`] entity; checkbox, radio and range
//! inputs and labels are in [`crate::controls`]; `-webkit-app-region` drags the window.
//!
//! Images and inline SVG: see [`crate::images`] and [`crate::svg`]. An `<img>` is its box until its
//! decoded picture is ready.
//!
//! Transitions and animations: see [`crate::animate`]; the view asks for the next frame only
//! while one runs.
//!
//! Text selection in `select-text` blocks, copy and `selectionchange`: see [`crate::selection`].
//!
//! `karui-markdown` (a README drawn natively): see [`crate::markdown`].
//!
//! Gaps (not drawn): `backdrop-blur`, `letter-spacing`; an SVG's colour does not follow
//! `hover:`/`group-hover:` text colours.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AlignContent, AnyElement, App, Bounds, Context, ElementId, EntityId, Fill, Hsla,
    MouseDownEvent, MouseUpEvent, Pixels, ScrollHandle, SharedString, Subscription, Window,
    WindowControlArea, canvas, div, point, px,
};
use karui_tree::{
    AppRegion, BODY, Decl, Display, EventMask, Node, NodeKind, NodeState, Position, Props, ROOT, StyleTable,
    Tag, Tree,
};

use crate::interact::RECORD_DIAGNOSTICS;
use crate::commands::{HostCore, NodeFocus};
use crate::images::{FrameImages, ImageState, ImageStatus};
use crate::piece::{Mode, PieceBuild, PieceInput, Pieces};
use crate::stacking::{HitNode, HitSlot, Layer};
use crate::interact::{Interact, Shared};
use crate::events;
use crate::frame_profile::{BuildCounters, DrivePhase, FrameProfile, Profiles, Walk};
use crate::publish::{Publish, Published};
use crate::scroll_events::ScrollWants;
use crate::window_events::paint_listeners;
use crate::style_map::{StyleCtx, base_refinement, paint, px_of, state_refinement};
use crate::text_flow::{DISC_MARKER, Divide, Styled as NodeStyle, TextFlow, fit_content, shape_text};

static WARNED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Prints `message` to stderr and records it, once per `key` for the whole process.
pub(crate) fn warn_once(key: String, message: String) {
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


type SharedBounds = Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>;

/// Everything the whole-tree passes at the start of a frame read besides the style table (which
/// lives as long as the page, and so as long as its tree). While these are the same as last frame,
/// so is what the passes would produce, and the frame reuses it: a frame that only scrolls, hovers
/// or animates walks no tree. Hover, active and animation states are not here: GPUI applies them
/// while the elements are built, every frame. Width variants and window size reach the styles,
/// which are resolved every frame too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameInputs {
    /// The tree's nodes, props, listeners, root attributes and variables ([`Tree::generation`]).
    pub(crate) tree_generation: u64,
    /// The focused node (`group-focus-*`, `has-focus-visible`).
    pub(crate) focused: Option<u64>,
    /// The last input was the keyboard (GPUI drops hover styles then).
    pub(crate) keyboard: bool,
    /// `:focus-visible` applies (`Window::karui_focus_visible`).
    pub(crate) focus_visible: bool,
    /// The checked state the controls show, ahead of their props.
    pub(crate) shown_checked_gen: u64,
    /// The open state the details and dialogs show, ahead of their props.
    pub(crate) shown_open_gen: u64,
    pub(crate) viewport: (f32, f32),
}

/// What the whole-tree passes produced for [`FrameInputs`]. Shared pieces are `Rc`s, so a frame
/// that reuses them copies nothing.
#[derive(Default)]
pub(crate) struct FrameCache {
    pub(crate) inputs: Option<FrameInputs>,
    /// The element nodes reachable from the containers (see `element_ids`).
    pub(crate) elements: Rc<Vec<u64>>,
    /// The open state each details and dialog shows.
    pub(crate) shown_open: HashMap<u64, bool>,
    pub(crate) wants: Rc<ScrollWants>,
    /// Each element's state, for the state variants.
    pub(crate) states: Rc<HashMap<u64, NodeState>>,
}
pub(crate) type ScrollHandles = Rc<RefCell<HashMap<u64, ScrollHandle>>>;

/// Sends a host event (JSON) to the page.
pub type EventSink = Rc<dyn Fn(String)>;

pub struct WindowView {
    pub(crate) core: Rc<RefCell<HostCore>>,
    pub(crate) wc: u32,
    pub(crate) last_bounds: SharedBounds,
    /// The nodes laid out in the frame being drawn (their bounds in `last_bounds` are current).
    pub(crate) drawn: Rc<RefCell<HashSet<u64>>>,
    /// The page install the view's per-page state is about (see `enter_page`).
    entered_page: Option<u64>,
    /// Scroll containers' handles, by node: their offsets, for the layout store and `scrollTop`.
    pub(crate) scroll: ScrollHandles,
    /// The text system's family names, read once.
    pub(crate) fonts: Option<Vec<String>>,
    /// The `backgroundColor` window option: painted behind the page.
    pub(crate) background: Option<Hsla>,
    pub(crate) sink: EventSink,
    pub(crate) shared: Shared,
    pub(crate) interact: Interact,
    pub(crate) images: ImageState,
    pub(crate) animator: crate::animate::Animator,
    /// The element nodes of the last frame built (and where its pieces go), for
    /// [`WindowView::topmost_at`].
    pub(crate) hits: Vec<HitSlot>,
    /// Page subtrees drawn as cached views (see [`crate::piece`]).
    pub(crate) pieces: Pieces,
    /// The frame's resolved styles, shared by the root's builder and the pieces rendered in the
    /// same draw (see [`StyleMemo`]).
    pub(crate) memo: StyleMemo,
    /// File-drag listeners the last frame put up (see [`crate::drag`]).
    drag_listeners: usize,
    /// The last frames' profiles (see [`crate::frame_profile`]).
    pub(crate) profiles: Profiles,
    /// The whole-tree passes' results, for as long as their inputs stay the same.
    pub(crate) frame_cache: FrameCache,
    /// What the last frame published to the layout store (see [`crate::publish`]).
    pub(crate) published: Rc<RefCell<Published>>,
    /// Window-level listeners (keys, bounds, activation), kept for as long as the view lives.
    pub(crate) _subs: Vec<Subscription>,
}

/// What a press on a drag region asked the window to do (Linux; Windows and macOS do it
/// natively). Recorded for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowGesture {
    Move,
    Zoom,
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
            drawn: Rc::default(),
            entered_page: None,
            scroll: Rc::default(),
            fonts: None,
            background: None,
            sink,
            shared: Shared::default(),
            interact: Interact::default(),
            images: ImageState::default(),
            animator: Default::default(),
            hits: Vec::new(),
            pieces: Pieces::new(crate::piece::PiecePolicy::initial()),
            memo: StyleMemo::default(),
            drag_listeners: 0,
            profiles: Profiles::default(),
            frame_cache: FrameCache::default(),
            published: Rc::default(),
            _subs: Vec::new(),
        }
    }

    pub fn with_background(mut self, background: Option<Hsla>) -> WindowView {
        self.background = background;
        self
    }

    /// Tests: drain finished images at each render instead of being woken by the image workers.
    pub fn with_polled_images(mut self) -> WindowView {
        self.images.polled = true;
        self
    }

    /// Replaces where events go (tests read them; the default sends them to the page).
    pub fn with_sink(mut self, sink: EventSink) -> WindowView {
        self.sink = sink;
        self
    }

    /// The node that has keyboard focus (an element or a text field), if any.
    pub fn focused(&self, window: &Window, cx: &App) -> Option<u64> {
        crate::variants::focused_node(&self.interact, window, cx)
    }

    /// Where node `id` was laid out in the last frame, in window coordinates.
    pub fn bounds_of(&self, id: u64) -> Option<Bounds<Pixels>> {
        self.last_bounds.borrow().get(&id).copied()
    }

    /// The element node drawn on top at `at` (window coordinates) in the last frame: the one a
    /// click there would hit. `None` over the bare page.
    pub fn topmost_at(&self, at: gpui::Point<Pixels>) -> Option<u64> {
        let (bounds, drawn) = (self.last_bounds.borrow(), self.drawn.borrow());
        let mut hits = Vec::new();
        crate::stacking::flatten(&self.hits, &|root| self.pieces.hits(root), &mut hits);
        crate::stacking::topmost(&hits, at, |id| drawn.contains(&id).then(|| bounds.get(&id).copied()).flatten())
    }

    /// The `-webkit-app-region` of the node that took the last mouse press (tests).
    #[doc(hidden)]
    pub fn last_press_region(&self) -> Option<AppRegion> {
        self.shared.down.region()
    }

    /// The window moves and zooms that presses on drag regions asked for, in order (tests).
    #[doc(hidden)]
    pub fn window_gestures(&self) -> Vec<WindowGesture> {
        self.shared.gestures.borrow().clone()
    }

    /// How many file-drag listeners the last frame put up (tests).
    #[doc(hidden)]
    pub fn drag_listener_count(&self) -> usize {
        self.drag_listeners
    }

    /// The nodes with a `hover:` style that the pointer is over (for tests).
    pub fn hovered_nodes(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.shared.hovered.borrow().iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Where image node `id` is in loading its picture.
    pub fn image_status(&self, id: u64) -> ImageStatus {
        self.images.status(id)
    }

    /// How many image fetches this window started.
    pub fn image_request_count(&self) -> usize {
        self.images.loader.as_ref().map_or(0, |l| l.request_count())
    }

    /// How many decoded images this window holds, and their pixel bytes.
    pub fn decoded_images(&self) -> (usize, usize) {
        self.images.cached()
    }

    /// The nodes whose title tooltip GPUI built (it builds one when the hover delay passes), in order.
    pub fn tooltips_shown(&self) -> Vec<u64> {
        self.shared.tooltips.borrow().iter().map(|(id, _)| *id).collect()
    }

    /// The font size (px) the last tooltip built for node `id` was drawn in.
    pub fn tooltip_font_size(&self, id: u64) -> Option<f32> {
        self.shared.tooltips.borrow().iter().rev().find(|(n, _)| *n == id).map(|(_, size)| *size)
    }

    /// Whether the pointer is over node `id` (known for nodes with a `hover:` style).
    pub fn is_hovered(&self, id: u64) -> bool {
        self.shared.hovered.borrow().contains(&id)
    }

    /// The gradient bands node `id`'s overlay painted in the last frame (empty when it has none:
    /// no gradient, or one GPUI draws as the node's own background).
    pub fn painted_gradients(&self, id: u64) -> Vec<crate::gradient::PaintedBand> {
        self.shared.gradients.borrow().get(&id).cloned().unwrap_or_default()
    }

    /// The background of the `node`'s own style last built (its GPUI background), for tests.
    pub fn background_of(&self, id: u64) -> Option<Fill> {
        self.shared.built_background.borrow().get(&id).cloned()
    }

    /// Node `id`'s own (backdrop blur, layer blur) sigmas in px as last built.
    pub fn blur_of(&self, id: u64) -> (Option<f32>, Option<f32>) {
        self.shared.built_blur.borrow().get(&id).copied().unwrap_or_default()
    }

    /// Node `id`'s own opacity in the last frame, when it has one (an animation's included).
    pub fn opacity_of(&self, id: u64) -> Option<f32> {
        self.shared.built_opacity.borrow().get(&id).copied()
    }

    /// How far (degrees) SVG node `id`'s animation turned it in the last frame.
    pub fn rotation_of(&self, id: u64) -> Option<f32> {
        self.shared.rotations.borrow().get(&id).copied()
    }

    /// The text colour element `id` was last built with: its own, else what it inherits (tests;
    /// recorded only while pieces are in use).
    #[doc(hidden)]
    pub fn text_color_of(&self, id: u64) -> Option<Hsla> {
        self.shared.built_text_color.borrow().get(&id).copied()
    }

    /// Element `id`'s (font size, line height) in px as last built, its own or inherited: what
    /// CSS computes, before the line is snapped to device pixels (tests; recorded only while
    /// pieces are in use).
    #[doc(hidden)]
    pub fn text_metrics_of(&self, id: u64, window: &Window) -> Option<(f32, f32)> {
        let own = self.shared.built_text_style.borrow().get(&id).cloned()?;
        let mut text = gpui::TextStyle::default();
        text.refine(&*self.shared.root_text.borrow());
        text.refine(&own);
        let font_size = text.font_size.to_pixels(window.rem_size());
        let line_height = text.line_height.to_pixels(font_size.into(), window.rem_size());
        Some((f32::from(font_size), f32::from(line_height)))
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

    /// The text of `<input>` node `id` as drawn (a password's mask).
    pub fn input_display(&self, id: u64, cx: &App) -> Option<String> {
        Some(self.interact.inputs.get(&id)?.entity.read(cx).display_text().to_string())
    }

    /// The text field of `<input>` node `id` (tests drive its IME methods).
    #[doc(hidden)]
    pub fn input_field(&self, id: u64) -> Option<gpui::Entity<crate::text_input::TextInput>> {
        Some(self.interact.inputs.get(&id)?.entity.clone())
    }

    /// Highlighted selection rows painted in the last frame (tests: only rows in view are).
    #[doc(hidden)]
    pub fn selection_rows_painted(&self) -> usize {
        self.shared.selection.borrow().painted_rows()
    }

    /// Where the caret of `<input>` node `id` is (a byte offset into its text).
    pub fn input_caret(&self, id: u64, cx: &App) -> Option<usize> {
        Some(self.interact.inputs.get(&id)?.entity.read(cx).caret())
    }

    /// The thumb of node `id`'s scrollbar along `axis` as painted in the last frame, and its colour
    /// (tests; an open select's is its list's).
    #[doc(hidden)]
    pub fn scrollbar_thumb(&self, id: u64, axis: gpui::Axis) -> Option<(Bounds<Pixels>, Hsla)> {
        self.interact.scrollbars.get(&id)?.painted(axis)
    }

    /// Hooks the view to its window: key events, window size and focus changes. Call once, when
    /// the window opens.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sink, focused, select_open) = (self.sink.clone(), self.shared.focused.clone(), self.shared.select_open.clone());
        let this_window = window.window_handle().window_id();
        // An interceptor, not `on_key_down`: it sees every key, including those a binding
        // (Backspace in a text field) consumes.
        self._subs.push(cx.intercept_keystrokes(move |event, window, _| {
            // An open select's popup takes these keys: the page must not see them (Escape would
            // close a dialog around the select too).
            let taken = select_open.get().is_some()
                && matches!(event.keystroke.key.as_str(), "escape" | "up" | "down" | "home" | "end" | "enter" | "space");
            if window.window_handle().window_id() == this_window && !taken && !events::is_modifier_key(&event.keystroke) {
                sink(events::key_json(focused.get(), &event.keystroke));
            }
        }));
        self._subs.push(cx.observe_window_bounds(window, |this, window, _| this.sync_window(window)));
        self._subs.push(cx.observe_window_activation(window, |this, window, _| this.sync_window(window)));
        self.attach_window_events(window, cx);
        self.attach_selection_keys(window, cx);
    }

    /// End of a frame's images: releases what nothing shows, starts the fetches the frame asked
    /// for (the core is free again here) and sends the `load` and `error` events.
    fn finish_images(&mut self, frame: FrameImages, kept: &HashSet<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let FrameImages { seen_images, seen_svgs, wanted, events } = frame;
        self.images.prune(&seen_images, &seen_svgs, kept, window);
        self.start_images(wanted, events, window, cx);
    }

    /// Starts the fetches a build asked for and sends its `load` and `error` events.
    pub(crate) fn start_images(&mut self, mut wanted: Vec<(crate::images::ImageKey, f32)>, events: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !wanted.is_empty() {
            if self.images.loader.is_none() && !self.start_image_loader(window, cx) {
                // The core was busy: forget the requests and try again next frame.
                for (key, _) in &wanted {
                    self.images.unrequest(key);
                }
                wanted.clear();
                let view_id = cx.entity_id();
                window.on_next_frame(move |_, cx| cx.notify(view_id));
            }
            if let Some(loader) = self.images.loader.clone() {
                // The nearest is requested last, so a worker takes it first.
                wanted.sort_by(|a, b| b.1.total_cmp(&a.1));
                loader.set_wanted(self.images.wanted_keys());
                for (key, _) in wanted {
                    loader.request(key, None);
                }
            }
        }
        for json in events {
            (self.sink)(json);
        }
    }

    /// Creates the window's image loader and connects it to the host core. False when the core
    /// is borrowed right now.
    fn start_image_loader(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Ok(mut core) = self.core.try_borrow_mut() else { return false };
        let (done, finished) = async_channel::unbounded();
        self.images.pump_tx = Some(done.clone());
        let loader = Arc::new(crate::images::ImageLoader::with_port(
            self.images.schemes.clone(),
            done,
            Some(core.protocol_port()),
        ));
        core.attach_image_loader(&loader);
        drop(core);
        self.images.loader = Some(loader);
        if self.images.polled {
            self.images.finished = Some(finished);
        } else {
            // A finished decode is drawn by the next frame, which the view is notified at the
            // start of (as `on_next_frame` callbacks run before the frame checks for changes): the
            // window does not sit dirty between frames, so a key arriving meanwhile is not held
            // behind a draw (GPUI draws a dirty window before it routes a key).
            self.images.pump = Some(cx.spawn_in(window, async move |this, cx| {
                while let Ok(done) = finished.recv().await {
                    let alive = this.update_in(cx, |this, window, cx| {
                        let affected = this.images.apply(done);
                        this.pieces.mark_nodes(&affected);
                        let view_id = cx.entity_id();
                        window.on_next_frame(move |_, cx| cx.notify(view_id));
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        }
        true
    }

    /// Tests: sends `done` to the view's pump as a worker would (unpolled images only). False
    /// before the loader exists.
    #[doc(hidden)]
    pub fn send_image_done(&self, done: crate::images::ImageDone) -> bool {
        self.images.pump_tx.as_ref().is_some_and(|tx| tx.try_send(done).is_ok())
    }

    /// Tests: pretends the image workers reported `done`.
    #[doc(hidden)]
    pub fn feed_image_done(&mut self, done: crate::images::ImageDone) {
        let affected = self.images.apply(done);
        self.pieces.mark_nodes(&affected);
    }

    /// The decode image node `id` wants now (tests).
    #[doc(hidden)]
    pub fn image_wanted_key(&self, id: u64) -> Option<crate::images::ImageKey> {
        self.images.wanted_key(id)
    }

    /// Scrolls container `id` to `top` (CSS px from its top; the next frame clamps it). False when
    /// `id` is not a scroll container that has been drawn.
    pub(crate) fn scroll_to(&mut self, id: u64, top: f32, cx: &mut Context<Self>) -> bool {
        let Some(handle) = self.scroll.borrow().get(&id).cloned() else { return false };
        let offset = handle.offset();
        handle.set_offset(point(offset.x, px(-top.max(0.0))));
        // A scroller in a cached piece is moved by the piece's prepaint.
        self.pieces.mark_nodes(&[id]);
        cx.notify();
        true
    }

    /// Scrolls every scroll container around `id` so that its top shows (as `scrollIntoView()`,
    /// block `start`). False when `id` was not laid out in the last frame.
    pub(crate) fn scroll_into_view(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.bounds_of(id) else { return false };
        let core = self.core.clone();
        let Ok(core) = core.try_borrow() else { return false };
        let Some(tree) = core.tree(self.wc) else { return false };
        let scroll = self.scroll.borrow();
        let mut moved = Vec::new();
        let mut top = f32::from(target.top());
        let mut at = tree.parent(id);
        while let Some(parent) = at {
            if let Some(handle) = scroll.get(&parent) {
                let (offset, max) = (handle.offset(), f32::from(handle.max_offset().y));
                let old = -f32::from(offset.y);
                let new = (old + top - f32::from(handle.bounds().top())).clamp(0.0, max);
                handle.set_offset(point(offset.x, px(-new)));
                moved.push(parent);
                top -= new - old;
            }
            at = tree.parent(parent);
        }
        drop(scroll);
        drop(core);
        self.pieces.mark_nodes(&moved);
        cx.notify();
        true
    }

    /// The profile of the last frame built (GPUI's phases in it are zero until the next frame, or
    /// [`WindowView::close_frame_profile`], attaches them).
    pub fn last_frame_profile(&self) -> Option<FrameProfile> {
        self.profiles.last()
    }

    /// The profiles of the frames built since the last call (at most the last 600), oldest first.
    pub fn take_frame_profiles(&mut self) -> Vec<FrameProfile> {
        self.profiles.take()
    }

    /// Attaches GPUI's phases for the last frame built, as the next frame would. Call it outside
    /// a draw, after the frame was presented (a next-frame callback, say).
    pub fn close_frame_profile(&mut self, window: &Window) {
        self.profiles.close(window.last_frame_timing(), self.pieces.fixup_time.take());
    }

    /// Stamps the frames built from now on with the bench drive's phase.
    pub fn set_profile_phase(&mut self, phase: Option<DrivePhase>) {
        self.profiles.phase = phase;
    }

    /// A builder for this frame, of the whole page (`piece` none) or of one piece.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn builder<'a, 'c>(
        &'a mut self,
        tree: &'a Tree,
        styles: &'a mut StyleTable,
        fonts: Vec<String>,
        window: &'a mut Window,
        cx: &'a mut Context<'c, WindowView>,
        hits: &'a mut Vec<HitSlot>,
        piece: Option<PieceBuild>,
    ) -> Builder<'a, 'c> {
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let view_id = cx.entity_id();
        let marker = piece.map(|p| (p.root, self.pieces.marker()));
        // The root's builder starts the frame's styles; a piece's, rendered later in the same
        // draw, reads and adds to them.
        let mut memo = std::mem::take(&mut self.memo);
        if piece.is_none() || memo.frame != self.pieces.frame {
            memo.styled.clear();
            memo.divides.clear();
            memo.frame = self.pieces.frame;
        }
        Builder {
            tree,
            styles,
            ctx: StyleCtx {
                rem_px: 16.0,
                font_fallback: fonts,
                viewport: (viewport_width, f32::from(viewport.height)),
                viewport_read: std::cell::Cell::new(false),
                parent_size: None,
                vars: tree.vars().clone(),
            },
            last_bounds: self.last_bounds.clone(),
            drawn: self.drawn.clone(),
            scroll: self.scroll.clone(),
            seen_scroll: HashSet::new(),
            viewport_width,
            states: self.frame_cache.states.clone(),
            view_id,
            fixed: Vec::new(),
            window,
            cx,
            interact: &mut self.interact,
            shared: &self.shared,
            sink: &self.sink,
            seen_inputs: HashSet::new(),
            seen_focus: HashSet::new(),
            kept: Default::default(),
            pointer_none: false,
            inert: false,
            region: None,
            groups: Vec::new(),
            text_style: Rc::default(),
            group_uses: HashSet::new(),
            page: tree.listeners(),
            move_handler: false,
            wheel_handler: false,
            layer: Default::default(),
            hit_parent: None,
            invisible: false,
            display_none: false,
            hits,
            images: &mut self.images,
            animator: &mut self.animator,
            frame_images: FrameImages::default(),
            text: TextFlow::default(),
            pending_marker: false,
            parent_flex: None,
            select: None,
            stack: Default::default(),
            styled: memo.styled,
            divides: memo.divides,
            counters: BuildCounters::default(),
            pieces: &mut self.pieces,
            piece,
            marker,
            built: Vec::new(),
            placed: Vec::new(),
            live: Vec::new(),
            root_style: None,
            root_fixed: false,
            volatile: false,
        }
    }

    /// Calls [`WindowView::enter_page`] for the page the core shows now. What the backend
    /// delivers calls this before it applies anything, so that a new page's first requests are
    /// not taken for the old page's and dropped.
    pub(crate) fn enter_current_page(&mut self) {
        let Ok(core) = self.core.try_borrow() else { return };
        let install = core.page_install(self.wc);
        drop(core);
        self.enter_page(install);
    }

    /// Starts on the page of `install`, if the view is not on it yet. A reloaded page numbers
    /// its nodes from the start again, so what the view keeps by node id belongs to the old page
    /// even where an id is reused: it starts again, as in a browser. (The first page keeps what
    /// was asked before it.)
    fn enter_page(&mut self, install: Option<u64>) {
        if install.is_none() || self.entered_page == install {
            return;
        }
        if self.entered_page.is_some() {
            self.interact = Interact::default();
            self.scroll.borrow_mut().clear();
            self.frame_cache.inputs = None;
            // Where the old page's nodes were: `scrollIntoView()` must wait for the new ones.
            self.last_bounds.borrow_mut().clear();
            self.drawn.borrow_mut().clear();
            self.animator = Default::default();
            *self.shared.selection.borrow_mut() = Default::default();
            self.shared.scroll_watch = Default::default();
            self.shared.dragging.set(None);
            self.shared.focused.set(None);
            self.shared.select_open.set(None);
        }
        self.entered_page = install;
        // A new page starts with nothing entered (see `reconcile_entered` for the rest).
        self.shared.entered.borrow_mut().clear();
        self.shared.left_unsent.borrow_mut().clear();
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

}

impl Render for WindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_start = Instant::now();
        // The root is drawn as a cached view: a frame whose only change is how an animated piece
        // paints draws that piece alone (Task 13, docs/notes/vendor-gpui.md).
        window.karui_cache_root(true);
        // GPUI's numbers for the frame before are complete now.
        self.profiles.close(window.last_frame_timing(), self.pieces.fixup_time.take());
        let fonts = self
            .fonts
            .take()
            .unwrap_or_else(|| window.text_system().all_font_names());
        let finished = self.images.drain();
        self.pieces.mark_nodes(&finished);
        let core_rc = self.core.clone();
        let mut core = core_rc.borrow_mut();
        if self.images.loader.is_none() {
            self.images.schemes = core.image_schemes();
        }
        self.images.app_dir = core.page_dir(self.wc);
        let core_layout_store = core.layout_store(self.wc);
        let core_generation = core.layout_generation(self.wc).unwrap_or(0);
        let page_key = core.page_key(self.wc);
        let page_install = core.page_install(self.wc);
        let Some((tree, styles)) = core.page_mut(self.wc) else {
            self.fonts = Some(fonts);
            return div().id(ElementId::Name("karui-window".into())).size_full().into_any_element();
        };
        // From here on the frame is published: a layout read that wants it waits, however slow it is.
        if let Some(store) = &core_layout_store {
            store.begin_frame();
        }
        let view_id = cx.entity_id();
        // Usually done already, when the new page's first batch reached the view.
        self.enter_page(page_install);
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        if self.frame_cache.inputs.is_none_or(|l| l.tree_generation != tree.generation()) {
            self.interact.controls.sync_props(tree);
        }
        let inputs = FrameInputs {
            tree_generation: tree.generation(),
            focused: crate::variants::focused_node(&self.interact, window, cx),
            keyboard: window.last_input_was_keyboard(),
            focus_visible: window.karui_focus_visible(),
            shown_checked_gen: self.interact.controls.checked_gen(),
            shown_open_gen: self.interact.disclosure.shown_gen(),
            viewport: (viewport_width, f32::from(viewport.height)),
        };
        let last_inputs = self.frame_cache.inputs.replace(inputs);
        let tree_changed = last_inputs.is_none_or(|l| l.tree_generation != inputs.tree_generation);
        let pieces = self.pieces.active();
        let mut begin_time = Duration::ZERO;
        if pieces {
            // Before `drawn` is cleared: the pieces read what they drew last frame.
            let band = styles.width_band(viewport_width);
            let start = Instant::now();
            // Focus and the input modality reach a piece's drawing through GPUI's state styles,
            // which a cached piece replays as drawn: `focus:` and `focus-visible:` on the focused
            // node, and hover styles under the pointer, which GPUI drops under keyboard input.
            // The pieces that hold those nodes are drawn again (with the pieces around them),
            // not every piece (the node states' diff covers `group-`/`has-` focus variants).
            let mut restyled = Vec::new();
            if let Some(last) = last_inputs {
                if last.focused != inputs.focused {
                    restyled.extend(last.focused.into_iter().chain(inputs.focused));
                }
                if last.focus_visible != inputs.focus_visible {
                    restyled.extend(inputs.focused);
                }
                if last.keyboard != inputs.keyboard {
                    let mut at = self.topmost_at(window.mouse_position());
                    while let Some(id) = at {
                        restyled.push(id);
                        at = tree.parent(id);
                    }
                }
            }
            self.pieces.begin_frame(page_key, tree, inputs.viewport, band, &restyled, &self.last_bounds, &self.scroll, &self.drawn);
            begin_time = start.elapsed();
        }
        if tree_changed {
            // Forget what is kept about nodes that are gone.
            self.last_bounds.borrow_mut().retain(|id, _| crate::markdown::is_image_id(*id) || tree.node(*id).is_some());
            self.interact.borders.borrow_mut().retain(|id, _| tree.node(*id).is_some());
            self.shared.hovered.borrow_mut().retain(|id| tree.node(*id).is_some());
            self.shared.entered.borrow_mut().retain(|id| tree.node(*id).is_some());
            self.shared.left_unsent.borrow_mut().retain(|id| tree.node(*id).is_some());
            self.shared.hover_built.borrow_mut().retain(|id, _| tree.node(*id).is_some());
        }
        self.interact.markdown.begin_frame();
        self.drawn.borrow_mut().clear();
        if pieces {
            // A reused piece keeps what it built.
            let owned = |id: &u64| self.pieces.owns(*id);
            self.shared.gradients.borrow_mut().retain(|id, _| owned(id));
            self.shared.built_background.borrow_mut().retain(|id, _| owned(id));
            self.shared.built_text_color.borrow_mut().retain(|id, _| owned(id));
            self.shared.built_text_style.borrow_mut().retain(|id, _| owned(id));
            self.shared.built_opacity.borrow_mut().retain(|id, _| owned(id));
            self.shared.built_blur.borrow_mut().retain(|id, _| owned(id));
            self.shared.rotations.borrow_mut().retain(|id, _| owned(id));
        } else {
            self.shared.gradients.borrow_mut().clear();
            self.shared.built_background.borrow_mut().clear();
            self.shared.built_text_color.borrow_mut().clear();
            self.shared.built_text_style.borrow_mut().clear();
            self.shared.built_opacity.borrow_mut().clear();
            self.shared.built_blur.borrow_mut().clear();
            self.shared.rotations.borrow_mut().clear();
        }
        self.shared.selection.borrow_mut().begin_frame();
        self.animator.begin(cx.background_executor().now());
        // The whole-tree passes, each walking every element (see `frame_profile`), run only when
        // what they read changed (see `FrameInputs`).
        let mut walk = Walk::default();
        let shown_checked = (last_inputs != Some(inputs)).then(|| self.shown_checked());
        let cache = &mut self.frame_cache;
        if tree_changed {
            cache.elements = Rc::new(walk.pass(|| element_ids(tree)));
            cache.shown_open = walk.pass(|| self.interact.disclosure.sync(tree, &cache.elements));
            let page = tree.listeners();
            cache.wants = Rc::new(walk.pass(|| ScrollWants {
                all: page.contains(EventMask::SCROLL),
                nodes: cache
                    .elements
                    .iter()
                    .copied()
                    .filter(|id| matches!(tree.node(*id), Some(Node { kind: NodeKind::Element { props, .. }, .. }) if props.events.contains(EventMask::SCROLL)))
                    .collect(),
            }));
        } else if last_inputs.is_some_and(|l| l.shown_open_gen != inputs.shown_open_gen) {
            cache.shown_open = self.interact.disclosure.shown();
        }
        if let Some(shown_checked) = shown_checked {
            let states = Rc::new(walk.pass(|| {
                crate::variants::node_states(tree, styles, inputs.focused, inputs.focus_visible, &shown_checked, &cache.shown_open)
            }));
            if pieces {
                // A node whose state changed draws differently: its piece renders again.
                self.pieces.mark_nodes(&crate::variants::state_changes(&cache.states, &states));
            }
            cache.states = states;
        }
        let element_count = cache.elements.len();
        self.shared.mask.set(tree.mask_union());
        let publish = Publish {
            store: core_layout_store,
            generation: core_generation,
            elements: cache.elements.clone(),
            bounds: self.last_bounds.clone(),
            drawn: self.drawn.clone(),
            scroll: self.scroll.clone(),
            borders: self.interact.borders.clone(),
            watch: self.shared.scroll_watch.clone(),
            wants: cache.wants.clone(),
            sink: self.sink.clone(),
            after: self.interact.disclosure.take_queued(),
            last: self.published.clone(),
        };
        let entered = EnteredCheck {
            entered: self.shared.entered.clone(),
            left_unsent: self.shared.left_unsent.clone(),
            bounds: self.last_bounds.clone(),
            drawn: self.drawn.clone(),
        };
        let mut hits = Vec::with_capacity(self.hits.len());
        let mut builder = self.builder(tree, styles, fonts, window, cx, &mut hits, None);
        builder.styled.reserve(element_count);

        let root_decl = builder.styles.root().clone();
        builder.text = TextFlow::default().child(&root_decl);
        let root_style = base_refinement(&root_decl, &builder.ctx);
        if RECORD_DIAGNOSTICS {
            *builder.shared.root_text.borrow_mut() = root_style.text.clone();
        }

        let page = builder.container(ROOT, &root_decl);
        let body = builder.container(BODY, &root_decl);
        if pieces {
            let start = Instant::now();
            builder.keep_pieces();
            builder.counters.pieces += start.elapsed();
        }
        let overlay = builder.overlay();
        // An open select's list is over everything, raised boxes too.
        let select_popup = builder.select_popup().map(|popup| crate::stacking::raise(popup, usize::MAX));

        for class in builder.styles.take_unknown() {
            warn_once(format!("class {class}"), format!("karui: unknown class {class}"));
        }
        let BuildOut { memo, fonts, seen_scroll, seen_inputs, seen_focus, frame_images, mut counters, placed, kept, .. } = builder.finish();
        counters.pieces += begin_time;
        drop(core);
        self.memo = memo;
        self.hits = hits;
        let fixup = pieces.then(|| self.pieces.fixup(placed, self.last_bounds.clone(), self.scroll.clone(), self.drawn.clone(), self.images.watch.clone(), view_id));
        let laid_out = Rc::new(LaidOut { fixup, publish, entered, waits: Cell::new(false) });
        let painted = laid_out.clone();
        self.last_bounds.borrow_mut().retain(|id, _| !crate::markdown::is_image_id(*id) || frame_images.seen_images.contains(id) || kept.contains(id));
        self.interact.markdown.end_frame();
        self.scroll.borrow_mut().retain(|id, _| seen_scroll.contains(id) || kept.contains(id));
        self.finish_images(frame_images, &kept, window, cx);
        self.interact.inputs.retain(|id, _| seen_inputs.contains(id) || kept.contains(id));
        let open_select = self.shared.select_open.get();
        self.interact.scrollbars.retain(|id, _| {
            seen_scroll.contains(id) || seen_inputs.contains(id) || kept.contains(id) || open_select == Some(*id)
        });
        self.interact.controls.prune();
        self.interact.selects.prune(&self.shared);
        self.interact.focus.retain(|id, _| seen_focus.contains(id) || seen_inputs.contains(id) || kept.contains(id));
        self.fonts = Some(fonts);
        self.selection_after_frame(window, cx);
        // A control met its new prop, or one was dropped, while the frame was built (after the
        // node states were worked out from the old state): draw again with the new state.
        if (self.interact.controls.checked_gen(), self.interact.disclosure.shown_gen()) != (inputs.shown_checked_gen, inputs.shown_open_gen) {
            window.on_next_frame(move |_, cx| cx.notify(view_id));
        }
        // Only while a transition or animation runs: an idle window draws nothing.
        if self.animator.finish() {
            window.request_animation_frame();
        }
        if !self.interact.pending.is_empty() {
            // Requests for nodes that had no handle: the frame just built made them.
            cx.defer_in(window, |this, window, cx| {
                for op in std::mem::take(&mut this.interact.pending) {
                    match op {
                        NodeFocus::Focus(id) if this.handle_for(id, window, cx).is_none() => {}
                        NodeFocus::Select(id) if !this.interact.inputs.contains_key(&id) => {}
                        NodeFocus::ScrollTop(id, _) if !this.scroll.borrow().contains_key(&id) => {}
                        NodeFocus::ScrollIntoView(id) if this.bounds_of(id).is_none() => {}
                        NodeFocus::SetOpen(id, ..) if this.disclosure_open(id).is_none() => {}
                        op => this.node_focus(op, window, cx),
                    }
                }
            });
        }

        // Pointer routing: before any node's listener sees a mouse event, forget who claimed
        // the last one; after all of them, start a window drag if the claimer is a drag region.
        let shared = self.shared.clone();
        let view = cx.entity().downgrade();
        let drag_sink = self.sink.clone();
        let router = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                painted.all_prepainted(window);
                paint_listeners(&shared, window);
                crate::drag::paint_listeners(&shared, drag_sink.clone(), view.clone(), window);
                crate::controls::paint_listeners(&shared, view.clone(), window);
                crate::selection::paint_listeners(&shared.selection, view.clone(), window);
                let (down, up, click, toggle) =
                    (shared.down.clone(), shared.up.clone(), shared.click.clone(), shared.toggle.clone());
                let (press, mask, held_view) = (shared.press.clone(), shared.mask.clone(), view.clone());
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    if phase.capture() {
                        down.reset();
                        let Some(press) = press.begin(mask.get().contains(EventMask::MOUSE_DOWN)) else { return };
                        // The press may move focus: once everything it does is done (a text
                        // field's deferred blur too, hence twice deferred), put it back.
                        let (from, view) = (window.focused(cx), held_view.clone());
                        window.defer(cx, move |window, cx| {
                            window.defer(cx, move |window, cx| {
                                view.update(cx, |view, cx| view.hold_focus(press, from, window, cx)).ok();
                            });
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                    if phase.capture() {
                        up.reset();
                        click.reset();
                        toggle.reset();
                    }
                });
                #[cfg(target_os = "linux")]
                {
                    let down = shared.down.clone();
                    let gestures = shared.gestures.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                        if phase.bubble() && event.button == gpui::MouseButton::Left && down.region() == Some(AppRegion::Drag) {
                            if RECORD_DIAGNOSTICS {
                                let gesture = if event.click_count == 2 { WindowGesture::Zoom } else { WindowGesture::Move };
                                gestures.borrow_mut().push(gesture);
                            }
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

        let wants_drag = self.shared.mask.get().intersects(EventMask::DRAG);
        self.drag_listeners = usize::from(wants_drag);
        let mut root = div()
            .on_key_up(cx.listener(Self::key_up))
            .on_key_down(cx.listener(|this, ev, window, cx| this.control_key(ev, window, cx)))
            .on_children_prepainted(move |_, window, _| laid_out.tree_prepainted(window))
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
        if wants_drag {
            root = crate::drag::root_listener(root, cx);
        }
        let root = root.child(router).child(page).child(body).child(overlay).children(select_popup).into_any_element();
        self.profiles.push(render_start.elapsed(), walk.time, walk.passes, element_count, counters, window.karui_draws().0);
        root
    }
}

/// What a frame does once it is laid out. With no raised box on the page that is when the tree is
/// prepainted. GPUI prepaints raised boxes after the tree (see `stacking`), so a frame that has any
/// waits for them: the page gets one layout and one round of events a frame, with everything in it.
struct LaidOut {
    fixup: Option<crate::piece::Fixup>,
    publish: Publish,
    entered: EnteredCheck,
    /// The frame has raised boxes: its layout goes out once they are prepainted.
    waits: Cell<bool>,
}

impl LaidOut {
    /// After the prepaint of all of the root's descendants but the raised boxes.
    fn tree_prepainted(&self, window: &mut Window) {
        // A reused piece's nodes are drawn where its record says, then the frame goes out.
        if let Some(fixup) = &self.fixup {
            fixup.run(window);
        }
        self.waits.set(window.karui_has_deferred_draws());
        if !self.waits.get() {
            self.send(window);
        }
    }

    /// At the start of the paint: every prepaint is done, the raised boxes' too.
    fn all_prepainted(&self, window: &mut Window) {
        if let Some(fixup) = &self.fixup {
            fixup.run_raised(window);
        }
        if self.waits.get() {
            self.send(window);
        }
    }

    fn send(&self, window: &Window) {
        self.publish.run();
        self.entered.run(window.mouse_position());
    }
}

/// Keeps `Shared::entered` to the nodes hovered now, once the frame is laid out: drawn this
/// frame (a reused piece's nodes included, after the fixup) and under the pointer. A node hidden,
/// moved away from the pointer or re-parented is dropped without a `mouseleave`, so its next
/// hover sends `mouseenter` again, even when no other frame comes first. A dropped node GPUI
/// still counts as hovered sends its leave later (`Shared::left_unsent`). Frames that replay the
/// root (Task 13) change no layout, so the last root frame's check still holds for them.
struct EnteredCheck {
    entered: Rc<RefCell<HashSet<u64>>>,
    left_unsent: Rc<RefCell<HashSet<u64>>>,
    bounds: SharedBounds,
    drawn: Rc<RefCell<HashSet<u64>>>,
}

impl EnteredCheck {
    fn run(&self, at: gpui::Point<Pixels>) {
        let (drawn, bounds) = (self.drawn.borrow(), self.bounds.borrow());
        let mut left_unsent = self.left_unsent.borrow_mut();
        self.entered.borrow_mut().retain(|id| {
            let hovered = drawn.contains(id) && bounds.get(id).is_some_and(|b| b.contains(&at));
            if !hovered {
                left_unsent.insert(*id);
            }
            hovered
        });
    }
}

/// The element nodes reachable from the containers (the containers themselves excluded).
fn element_ids(tree: &Tree) -> Vec<u64> {
    let mut out = Vec::with_capacity(tree.element_count());
    let mut stack: Vec<u64> = tree.children(ROOT).iter().chain(tree.children(BODY)).copied().collect();
    while let Some(id) = stack.pop() {
        if let Some(Node { kind: NodeKind::Element { .. }, children, .. }) = tree.node(id) {
            out.push(id);
            stack.extend(children.iter().copied());
        }
    }
    out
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
#[derive(Clone, PartialEq)]
pub(crate) struct Inherited {
    pointer_none: bool,
    inert: bool,
    region: Option<AppRegion>,
    groups: Vec<(u64, SharedString)>,
    move_handler: bool,
    wheel_handler: bool,
    layer: Layer,
    /// The element around it that takes part in hit tests (by node id: stable from frame to frame).
    hit_parent: Option<u64>,
    invisible: bool,
    /// Inside a `display: none` element: nothing animates (Task 13).
    display_none: bool,
    text: TextFlow,
    /// GPUI's text style its ancestors pass on (colour, font, line height ...), tracked while
    /// pieces are in use: a cached piece replays the text style it was drawn with.
    text_style: Rc<gpui::TextStyleRefinement>,
    stack: crate::stacking::Stack,
}

impl Inherited {
    /// Equal in everything but the text style (see [`Inherited::text_style`]).
    pub(crate) fn same_but_text(&self, other: &Inherited) -> bool {
        self.pointer_none == other.pointer_none
            && self.inert == other.inert
            && self.region == other.region
            && self.groups == other.groups
            && self.move_handler == other.move_handler
            && self.wheel_handler == other.wheel_handler
            && self.layer == other.layer
            && self.hit_parent == other.hit_parent
            && self.invisible == other.invisible
            && self.display_none == other.display_none
            && self.text == other.text
            && self.stack == other.stack
    }

    pub(crate) fn text_style(&self) -> &Rc<gpui::TextStyleRefinement> {
        &self.text_style
    }
}

pub(crate) struct Builder<'a, 'c> {
    pub(crate) tree: &'a Tree,
    pub(crate) styles: &'a mut StyleTable,
    pub(crate) ctx: StyleCtx,
    pub(crate) last_bounds: SharedBounds,
    pub(crate) drawn: Rc<RefCell<HashSet<u64>>>,
    pub(crate) scroll: ScrollHandles,
    pub(crate) seen_scroll: HashSet<u64>,
    pub(crate) viewport_width: f32,
    /// Each element's state this frame, for the state variants.
    pub(crate) states: Rc<HashMap<u64, NodeState>>,
    pub(crate) view_id: EntityId,
    /// `position: fixed` nodes met while building, in tree order, with their z-index and what
    /// they inherit (a fixed node sits in the overlay, but inherits from where it is in the tree).
    pub(crate) fixed: Vec<(u64, i32, Inherited)>,
    pub(crate) window: &'a mut Window,
    pub(crate) cx: &'a mut Context<'c, WindowView>,
    pub(crate) interact: &'a mut Interact,
    pub(crate) shared: &'a Shared,
    pub(crate) sink: &'a EventSink,
    pub(crate) seen_inputs: HashSet<u64>,
    pub(crate) seen_focus: HashSet<u64>,
    /// The reused pieces' nodes, which count as built for the prunes (see `keep_pieces`).
    pub(crate) kept: crate::piece::Kept,
    /// `pointer-events: none` is inherited.
    pub(crate) pointer_none: bool,
    /// Inside an `inert` node: no pointer or keyboard input, whatever `pointer-events` says.
    pub(crate) inert: bool,
    /// `-webkit-app-region` is inherited.
    pub(crate) region: Option<AppRegion>,
    /// The `group` ancestors (node and name), nearest last.
    pub(crate) groups: Vec<(u64, SharedString)>,
    /// See [`Inherited::text_style`].
    pub(crate) text_style: Rc<gpui::TextStyleRefinement>,
    /// The `group` nodes whose hover a `group-hover:` style built here follows.
    pub(crate) group_uses: HashSet<u64>,
    /// The events `document` and `window` listen for.
    pub(crate) page: EventMask,
    /// Some ancestor (or this node) has `onMouseMove`.
    pub(crate) move_handler: bool,
    /// Some ancestor (or this node) has `onWheel`.
    pub(crate) wheel_handler: bool,
    /// Where the nodes being built are drawn (see [`Layer`]).
    pub(crate) layer: Layer,
    /// The element around the one being built (see [`HitNode::parent`]).
    pub(crate) hit_parent: Option<u64>,
    /// `visibility: hidden` is inherited.
    pub(crate) invisible: bool,
    /// Inside a `display: none` element (see [`Inherited::display_none`]).
    pub(crate) display_none: bool,
    pub(crate) hits: &'a mut Vec<HitSlot>,
    pub(crate) images: &'a mut ImageState,
    pub(crate) animator: &'a mut crate::animate::Animator,
    pub(crate) frame_images: FrameImages,
    /// The inherited text properties GPUI's text style lacks.
    pub(crate) text: TextFlow,
    /// A `list-disc` item's marker waits for the item's first text.
    pub(crate) pending_marker: bool,
    /// The parent's flex direction (`None` when it is not a flex box), for `fit-content`.
    pub(crate) parent_flex: Option<gpui::FlexDirection>,
    /// The selection block being built (see `selection`).
    pub(crate) select: Option<crate::selection::Cursor>,
    /// The stacking context being built (see `stacking`).
    pub(crate) stack: crate::stacking::Stack,
    /// Each element's style this frame, filled on first use (see `styled_decl`).
    pub(crate) styled: HashMap<u64, Rc<NodeStyle>>,
    /// Each parent's `divide-y` this frame.
    pub(crate) divides: HashMap<u64, Divide>,
    /// What this render built and styled (see `frame_profile`).
    pub(crate) counters: BuildCounters,
    /// The window's cached pieces (see `piece`).
    pub(crate) pieces: &'a mut Pieces,
    /// The piece being built, when this builder builds one.
    pub(crate) piece: Option<PieceBuild>,
    /// Marks that piece dirty (a recorder that finds it stale).
    pub(crate) marker: Option<(u64, crate::piece::Marker)>,
    /// The nodes a piece's builder built.
    pub(crate) built: Vec<u64>,
    /// The pieces this builder placed.
    pub(crate) placed: Vec<u64>,
    /// The pieces `keep_pieces` last found live (placed, or under a placed one).
    pub(crate) live: Vec<u64>,
    /// The piece root's own style, as built.
    pub(crate) root_style: Option<gpui::StyleRefinement>,
    /// The piece root's size does not depend on its parent's (see `piece::fixed_size`).
    pub(crate) root_fixed: bool,
    /// The piece opened a selection block or holds a Markdown document (see `piece`).
    pub(crate) volatile: bool,
}

/// Each node's style and each parent's divider, resolved once per frame: nothing they read (the
/// tree, the node states, the window width) changes between the root's render and the pieces'
/// renders of the same draw (GPUI renders the root on every draw, before any piece).
#[derive(Default)]
pub(crate) struct StyleMemo {
    /// The frame (`Pieces::frame`) they were resolved in.
    pub(crate) frame: u64,
    pub(crate) styled: HashMap<u64, Rc<NodeStyle>>,
    pub(crate) divides: HashMap<u64, Divide>,
}

/// What a builder leaves when it is done.
pub(crate) struct BuildOut {
    pub(crate) memo: StyleMemo,
    pub(crate) fonts: Vec<String>,
    pub(crate) seen_scroll: HashSet<u64>,
    pub(crate) seen_inputs: HashSet<u64>,
    pub(crate) seen_focus: HashSet<u64>,
    /// The reused pieces' nodes, which count as built for the prunes (see `keep_pieces`).
    pub(crate) kept: crate::piece::Kept,
    pub(crate) frame_images: FrameImages,
    pub(crate) counters: BuildCounters,
    pub(crate) fixed: Vec<(u64, i32, Inherited)>,
    pub(crate) built: Vec<u64>,
    pub(crate) placed: Vec<u64>,
    pub(crate) root_style: Option<gpui::StyleRefinement>,
    pub(crate) root_fixed: bool,
    pub(crate) group_uses: HashSet<u64>,
    /// A length read the window size (see [`StyleCtx::viewport_read`]).
    pub(crate) viewport_read: bool,
    pub(crate) volatile: bool,
}

impl Builder<'_, '_> {
    pub(crate) fn finish(self) -> BuildOut {
        BuildOut {
            memo: StyleMemo { frame: self.pieces.frame, styled: self.styled, divides: self.divides },
            fonts: self.ctx.font_fallback,
            seen_scroll: self.seen_scroll,
            seen_inputs: self.seen_inputs,
            seen_focus: self.seen_focus,
            kept: self.kept,
            frame_images: self.frame_images,
            counters: self.counters,
            fixed: self.fixed,
            built: self.built,
            placed: self.placed,
            root_style: self.root_style,
            root_fixed: self.root_fixed,
            group_uses: self.group_uses,
            viewport_read: self.ctx.viewport_read.get(),
            volatile: self.volatile,
        }
    }

    /// After the containers are built: the frame's pieces (placed now, or inside one placed now)
    /// count as built for the per-frame prunes, and their fixed boxes go to the overlay.
    ///
    /// Runs again after the overlay: a fixed box can place pieces too (an animated dialog
    /// panel, say), and their nodes must count as built before the prunes. Only the newly live
    /// pieces' fixed boxes are added.
    fn keep_pieces(&mut self) {
        let live = self.pieces.live(&self.placed);
        let (mut kept, unbuilt) = self.pieces.kept(&live);
        // A piece placed for the first time (a node that started to animate, say) builds its
        // nodes later in this draw: what the view holds for them (focus handles, fields, scroll
        // offsets, images) has to outlive the root's prunes.
        if !unbuilt.is_empty() {
            let mut inside = unbuilt.to_vec();
            let kept = std::rc::Rc::make_mut(&mut kept);
            while let Some(id) = inside.pop() {
                kept.insert(id);
                inside.extend_from_slice(self.tree.children(id));
            }
        }
        let new: Vec<u64> = live.iter().copied().filter(|root| !self.live.contains(root)).collect();
        self.fixed.extend(self.pieces.fixed_of(&new));
        self.live = live;
        self.interact.controls.keep(&kept);
        self.interact.selects.keep(&kept);
        self.interact.markdown.keep(&kept);
        self.animator.keep(&kept);
        // The view's own prunes (inputs, focus handles, scroll handles, images) read it too.
        self.kept = kept;
    }

    /// Whether element `id` roots a piece (see [`crate::piece::is_piece_root`]). Its style is
    /// resolved here once for the frame; the build reads it from the same cache.
    fn piece_root(&mut self, id: u64, props: &Props) -> bool {
        let auto = matches!(self.pieces.policy, crate::piece::PiecePolicy::Auto)
            && self.tree.parent(id).is_some_and(|p| self.tree.children(p).len() >= crate::piece::LIST_MIN)
            && {
                let styled = self.styled_decl(id, props);
                crate::piece::is_piece_root(self.tree, id, styled.decl())
            };
        // A node that animates draws its frames alone (Task 13), unless it can't be a piece or
        // is hidden by `display: none` (then it doesn't animate). It becomes a piece only while
        // no mouse button is down, and goes back inline only once it has been idle for
        // `DEMOTE_AFTER` with the pointer off it and no button down: either change gives its
        // elements new GPUI ids (a press whose element changed identity delivers no click, and a
        // hovered one is hovered again).
        let animated = !auto && !matches!(self.pieces.policy, crate::piece::PiecePolicy::None) && !self.display_none && {
            let styled = self.styled_decl(id, props);
            let decl = styled.decl();
            decl.display != Some(Display::None)
                && (decl.animation.is_some() || decl.transition.is_some())
                && crate::piece::can_root(self.tree, id, decl)
                && {
                    let pressed = self.window.karui_pointer_pressed();
                    let has = self.pieces.has_piece(id);
                    if self.animator.animates(id, decl) {
                        has || !pressed
                    } else {
                        // Undone only once idle for a while, unhovered and unpressed: a hover
                        // back in soon after finds it still a piece.
                        has && (pressed
                            || self.last_bounds.borrow().get(&id).is_some_and(|b| b.contains(&self.window.mouse_position()))
                            || self.animator.ran_within(id, crate::animate::DEMOTE_AFTER))
                    }
                }
        };
        self.pieces.is_root(id, || auto, || animated)
    }

    /// Hands node `id` to its piece (see `piece`): the element that draws it, cached or not.
    fn place_piece(&mut self, id: u64, pad: f32) -> AnyElement {
        let input = PieceInput {
            inherited: self.inherited(),
            vars_gen: self.pieces.vars_gen,
            page_state_gen: self.pieces.page_state_gen,
            pad,
            parent_flex: self.parent_flex,
            divider: self.divider_for(id),
        };
        self.hits.push(HitSlot::Piece(id));
        self.placed.push(id);
        let parent = self.piece.map(|p| p.root);
        let parent_node = self.tree.parent(id);
        let parent_size = parent_node.and_then(|p| crate::piece::inner_size(p, &self.last_bounds.borrow(), &self.scroll.borrow()));
        // A flex row or a grid stretches its children on the cross axis.
        let row = matches!(self.parent_flex, Some(gpui::FlexDirection::Row | gpui::FlexDirection::RowReverse));
        let grid = parent_node.is_some_and(|p| match self.tree.node(p).map(|n| &n.kind) {
            Some(NodeKind::Element { props, .. }) => self.styled_decl(p, props).decl().display == Some(Display::Grid),
            _ => false,
        });
        self.pieces.element(id, input, parent, parent_node, parent_size, row || grid, self.cx)
    }

    fn inherited(&self) -> Inherited {
        Inherited {
            pointer_none: self.pointer_none,
            inert: self.inert,
            region: self.region,
            groups: self.groups.clone(),
            move_handler: self.move_handler,
            wheel_handler: self.wheel_handler,
            layer: self.layer,
            hit_parent: self.hit_parent,
            invisible: self.invisible,
            display_none: self.display_none,
            text: self.text,
            text_style: self.text_style.clone(),
            stack: self.stack,
        }
    }

    pub(crate) fn inherit(&mut self, from: Inherited) {
        self.pointer_none = from.pointer_none;
        self.inert = from.inert;
        self.region = from.region;
        self.groups = from.groups;
        self.move_handler = from.move_handler;
        self.wheel_handler = from.wheel_handler;
        self.layer = from.layer;
        self.hit_parent = from.hit_parent;
        self.invisible = from.invisible;
        self.display_none = from.display_none;
        self.text = from.text;
        self.text_style = from.text_style;
        self.stack = from.stack;
    }

    /// Container 0 (the page) or 1 (the body layer). The page carries the root decl; the body
    /// layer only the inherited text style, and sits over the page without taking space.
    fn container(&mut self, id: u64, root: &Decl) -> AnyElement {
        let kids = self.children(id, 0.0, None);
        let mut el = self.element(id, &kids, None);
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
            el = self.pointer_listeners(el, ROOT, None, self.page.contains(EventMask::CLICK), false);
            el = self.move_listener(el, ROOT, self.page.contains(EventMask::MOUSE_MOVE));
        }
        el.children(kids.into_iter().map(|(_, e)| e)).into_any_element()
    }

    /// The window-sized layer for `position: fixed` nodes, by z-index (stable, so tree order
    /// breaks ties). A fixed node's insets are measured against the window, not its parent.
    fn overlay(&mut self) -> AnyElement {
        let mut built: Vec<(i32, u64, AnyElement)> = Vec::new();
        let mut next = 0;
        let mut placed_kept = self.placed.len();
        loop {
            if next == self.fixed.len() {
                // Pieces the fixed boxes placed count as kept (and may bring fixed boxes).
                if !self.pieces.active() || self.placed.len() == placed_kept {
                    break;
                }
                placed_kept = self.placed.len();
                self.keep_pieces();
                continue;
            }
            let (id, z, inherited) = self.fixed[next].clone();
            next += 1;
            self.inherit(inherited);
            // A fixed box is raised from the window, not from the boxes around it in the DOM.
            self.layer.raised = 0;
            self.hit_parent = None;
            if let Some(el) = self.node(id, 0.0, true) {
                built.push((z, id, el));
            }
        }
        built.sort_by_key(|(z, ..)| *z);
        let ids: Vec<Option<u64>> = built.iter().map(|(_, id, _)| Some(*id)).collect();
        let mut el = div().absolute().top_0().left_0().right_0().bottom_0();
        if !ids.is_empty() {
            el = el.on_children_prepainted(self.recorder(ids, None));
        }
        el.children(built.into_iter().map(|(.., e)| e)).into_any_element()
    }

    /// A bare element with the node's id and (when it has children) the bounds recorder. A scroll
    /// container passes its handle: it tracks the scroll and reports the children's bounds.
    fn element(&self, id: u64, kids: &[(Option<u64>, AnyElement)], scroll: Option<&ScrollHandle>) -> gpui::Stateful<gpui::Div> {
        let mut el = div();
        if !kids.is_empty() {
            el = el.on_children_prepainted(self.recorder(kids.iter().map(|(id, _)| *id).collect(), scroll.cloned()));
        }
        let mut el = el.id(ElementId::Integer(id));
        if let Some(handle) = scroll {
            el = el.track_scroll(handle);
        }
        el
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
        let styled = self.styled_decl(id, props);
        let decl = styled.decl();
        if decl.position == Some(Position::Fixed) {
            return Flow::Skip;
        }
        let inline_tag = matches!(
            tag,
            Tag::Span | Tag::Label | Tag::Button | Tag::Img | Tag::Svg | Tag::Input | Tag::Textarea | Tag::Select | Tag::A | Tag::Code | Tag::Output
        );
        // An absolutely positioned child is out of the flow: it stays a direct child (its
        // insets are against this parent), never in an anonymous row. An inline child sized in
        // percent (`size-full`) resolves them against this block in CSS, not against the line it
        // sits in: it stays a direct child too (in a row its 100% height would be the row's).
        let out_of_flow = decl.position == Some(Position::Absolute) || decl.sr_only == Some(true);
        let pct = |l: Option<karui_tree::Len>| matches!(l, Some(karui_tree::Len::Pct(_)));
        let percent_sized = pct(decl.width) || pct(decl.height);
        if inline_tag && decl.display.is_none() && !out_of_flow && !percent_sized { Flow::Inline } else { Flow::Block }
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

    /// Records the children's bounds, and asks for another frame when an image among them needs
    /// one. The bounds are where the children are drawn: in a scroll container (`scroll`), moved
    /// by its offset.
    pub(crate) fn recorder(&self, ids: Vec<Option<u64>>, scroll: Option<ScrollHandle>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let last = self.last_bounds.clone();
        let drawn = self.drawn.clone();
        let watch = self.images.watch.clone();
        let view_id = self.view_id;
        let marker = self.marker.clone();
        move |bounds, window, _| {
            // GPUI hands a scroll container's children's bounds to its handle instead, unscrolled.
            let bounds = match &scroll {
                Some(handle) => {
                    let offset = handle.offset();
                    (0..handle.children_count())
                        .filter_map(|i| handle.bounds_for_item(i))
                        .map(|b| Bounds { origin: b.origin + offset, size: b.size })
                        .collect()
                }
                None => bounds,
            };
            let mut last = last.borrow_mut();
            let mut drawn = drawn.borrow_mut();
            let watch = watch.borrow();
            let (viewport, scale) = (window.viewport_size(), window.scale_factor());
            let mut changed = false;
            for (id, b) in ids.iter().zip(bounds) {
                let Some(id) = id else { continue };
                last.insert(*id, b);
                drawn.insert(*id);
                // An image that came into range, left it or changed size needs a new frame.
                if watch.get(id).is_some_and(|w| w.changed(b, viewport, scale)) {
                    changed = true;
                }
            }
            if changed {
                // In a piece, the piece is drawn again too (the root alone would reuse it).
                if let Some((root, marker)) = &marker {
                    marker.mark(*root);
                }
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
        let mut out = Vec::new();
        let mut run: Vec<(Option<u64>, AnyElement)> = Vec::new();
        for child in self.drawn_children(id) {
            let flow = self.flow(child);
            // In a selection block, a block-level child's text is a line of its own.
            if flow == Flow::Block {
                self.select_break();
            }
            let built = self.node(child, pad, false);
            if flow == Flow::Block {
                self.select_break();
            }
            let Some(el) = built else { continue };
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
        row = row.on_children_prepainted(self.recorder(run.iter().map(|(id, _)| *id).collect(), None));
        out.push((None, row.children(run.drain(..).map(|(_, e)| e)).into_any_element()));
    }

    /// One node as an element, or `None` when it draws nothing here (hidden, missing, or fixed
    /// and so drawn by the overlay).
    pub(crate) fn node(&mut self, id: u64, pad: f32, in_overlay: bool) -> Option<AnyElement> {
        let tree = self.tree;
        let Node { kind, .. } = tree.node(id)?;
        if !in_overlay
            && let NodeKind::Element { tag, props } = kind
            && self.piece.is_none_or(|p| p.root != id)
            && !self.pending_marker
            && self.select.is_none()
            && self.piece_root(id, props)
            && !self.dialog_closed(tag, id)
            && self.flow(id) != Flow::Skip
        {
            let start = Instant::now();
            let placed = self.place_piece(id, pad);
            self.counters.pieces += start.elapsed();
            return Some(placed);
        }
        let (tag, props) = match kind {
            NodeKind::Text(source) => {
                let shaped = shape_text(source, self.text.white_space, self.text.transform);
                let text = match std::mem::take(&mut self.pending_marker) {
                    true => format!("{DISC_MARKER}{shaped}"),
                    false => shaped.into_owned(),
                };
                self.counters.nodes_built += 1;
                if self.piece.is_some() {
                    self.built.push(id);
                }
                return Some(self.text_element(id, source, SharedString::from(text)));
            }
            NodeKind::Element { tag, props } => (tag, props),
        };
        if props.hidden || self.dialog_closed(tag, id) {
            return None;
        }
        let styled = self.styled_decl(id, props);
        let (decl, computed) = (styled.decl(), &styled.computed);
        // Disabled by its own prop, or as a control in a disabled fieldset (see `variants`).
        let disabled = self.states.get(&id).is_some_and(|s| s.contains(karui_tree::NodeState::DISABLED));
        // Transitions and animations: the decl with this frame's animated values in.
        let hover_decl = if disabled { computed.disabled_hover.as_ref() } else { computed.hover.as_ref() };
        let hovered = self.shared.hovered.borrow().contains(&id);
        let styles = &*self.styles;
        // A node hidden by `display: none` (its own or an ancestor's) is never sampled, so it asks
        // for no frames (Task 13).
        let display_none = self.display_none || decl.display == Some(Display::None);
        let animated = (!display_none)
            .then(|| {
                crate::animate::animate_node(
                    self.animator,
                    id,
                    decl,
                    hover_decl.map(|h| (h, hovered)),
                    |name| styles.keyframes(name).map(<[_]>::to_vec),
                    &self.ctx.vars,
                )
            })
            .flatten();
        let decl = animated.as_ref().map_or(decl, |a| &a.decl);
        let rotate = animated.as_ref().and_then(|a| a.rotate);
        if decl.position == Some(Position::Fixed) && !in_overlay {
            self.fixed.push((id, decl.z_index.unwrap_or(0), self.inherited()));
            return None;
        }
        self.counters.nodes_built += 1;
        if self.piece.is_some() {
            self.built.push(id);
            if *tag == Tag::Markdown {
                self.volatile = true;
            }
        }
        if let Tag::Unknown(name) = tag {
            warn_once(format!("tag {name}"), format!("karui: unknown tag {name}"));
        }

        let inset = |l: &Option<karui_tree::Len>| px_of(*l).unwrap_or(0.0);
        let own_pad = inset(&decl.padding_left) + inset(&decl.padding_right);

        // What the children inherit from this node.
        let saved = self.inherited();
        // A fixed box, or a positioned one with a z-index, opens a stacking context and is drawn
        // in z order above the page's flow (see `stacking`).
        let raised = match (decl.position, decl.z_index) {
            (Some(Position::Fixed), z) => Some(z.unwrap_or(0)),
            (Some(_), Some(z)) if z > 0 => Some(z),
            _ => None,
        }
        .map(|z| saved.stack.child(z));
        if let Some(stack) = raised {
            self.stack = stack;
        }
        let nearest_group = saved.groups.last().cloned();
        if computed.group_hover.is_some()
            && self.piece.is_some()
            && let Some((group, _)) = &nearest_group
        {
            self.group_uses.insert(*group);
        }
        let own_group = computed.resolved.is_group.then(|| SharedString::from(format!("karui-group-{id}")));
        let inert = props.inert || self.inert;
        self.inert = inert;
        let inherited_none = self.pointer_none;
        let pointer_none = inert || decl.pointer_events_none.unwrap_or(inherited_none);
        let parent_region = self.region;
        let region = decl.app_region.or(parent_region);
        self.pointer_none = pointer_none;
        self.region = region;
        self.move_handler |= props.events.contains(EventMask::MOUSE_MOVE);
        let move_relevant = self.move_handler || self.page.contains(EventMask::MOUSE_MOVE);
        self.wheel_handler |= props.events.contains(EventMask::WHEEL);
        let wheel_relevant = self.wheel_handler || self.page.contains(EventMask::WHEEL);
        let positioned_svg = matches!(tag, Tag::Svg) && decl.position == Some(Position::Absolute);
        match raised {
            Some(stack) => self.layer = Layer { raised: self.layer.raised + 1, priority: stack.priority() },
            None if positioned_svg => self.layer = Layer { raised: self.layer.raised + 1, priority: self.stack.above_flow() },
            None => {}
        }
        self.invisible = decl.visibility_hidden.unwrap_or(self.invisible);
        self.display_none = display_none;
        let hit = self.hits.len();
        self.hits.push(HitSlot::Node(HitNode {
            id,
            layer: self.layer,
            parent: self.hit_parent,
            takes: !pointer_none && !self.invisible,
            unseen: self.invisible || display_none,
            clips: false,
        }));
        self.hit_parent = Some(id);
        if let Some(group) = &own_group {
            self.groups.push((id, group.clone()));
        }

        // Children: a text field for a text input, the picture of a replaced element.
        let mut input_child: Option<AnyElement> = None;
        let text_mode = crate::controls::text_mode(tag, props);
        let text_input = text_mode.is_some();
        let control = crate::controls::Kind::of(tag, props);
        // Without a `display`, a CSS element is a block. GPUI has no inline flow, so a block
        // whose children are all inline-level becomes a baseline row (and shrink-wraps them),
        // and in a mixed block each run of inline children gets an anonymous row.
        // `text-align` is inherited: a nested block lines its inline run up the same way.
        let flow = self.text.for_element(tag, decl);
        let justify = flow.justify();
        self.text = flow;
        if self.pieces.active() {
            let own = crate::style_map::text_refinement(decl, &self.ctx);
            if own != gpui::TextStyleRefinement::default() {
                let mut merged = (*self.text_style).clone();
                merged.refine(&own);
                self.text_style = Rc::new(merged);
            }
            if RECORD_DIAGNOSTICS {
                if let Some(color) = self.text_style.color {
                    self.shared.built_text_color.borrow_mut().insert(id, color);
                }
                self.shared.built_text_style.borrow_mut().insert(id, self.text_style.clone());
            }
        }
        let (mut as_row, mut wrap) = (false, None);
        // A button without a `display` lines its content up in the middle, as a browser's does:
        // centred both ways (its own `text-align: center`, unless `text-align` says otherwise).
        // Inline content goes in a centred row; block children stack in a centred column.
        let button_box = *tag == Tag::Button && decl.display.is_none();
        let mut button_blocks = false;
        let justify = if button_box && decl.text_align.is_none() { Some(AlignContent::Center) } else { justify };
        // An explicit `display: block` flows its children as a default block does.
        let block_flow = matches!(decl.display, None | Some(Display::Block));
        if block_flow {
            let drawn = self.drawn_children(id);
            let flows: Vec<Flow> = drawn.iter().map(|&c| self.flow(c)).collect();
            let inline = flows.iter().filter(|f| **f == Flow::Inline).count();
            let block = flows.iter().filter(|f| **f == Flow::Block).count();
            let element_child = drawn.iter().zip(&flows).any(|(c, f)| {
                *f == Flow::Inline && matches!(tree.node(*c).map(|n| &n.kind), Some(NodeKind::Element { .. }))
            });
            as_row = block == 0 && inline > 0 && (inline > 1 || element_child);
            if block > 0 && inline > 0 {
                wrap = Some(justify);
            }
            button_blocks = button_box && block > 0;
            if button_box {
                as_row = !button_blocks;
            }
        }
        // The parent of the children, for their `fit-content` sizes.
        let own_flex = match decl.display {
            Some(Display::Flex) => Some(match decl.flex_direction {
                Some(karui_tree::FlexDirection::Column) => gpui::FlexDirection::Column,
                _ => gpui::FlexDirection::Row,
            }),
            None | Some(Display::Block) if as_row => Some(gpui::FlexDirection::Row),
            None if button_blocks => Some(gpui::FlexDirection::Column),
            _ => None,
        };
        let parent_flex = std::mem::replace(&mut self.parent_flex, own_flex);
        let block = self.open_block(id, tag, decl);
        if self.piece.is_some() && block == crate::selection::BlockScope::Opened {
            self.volatile = true;
        }
        let excluded = matches!(block, crate::selection::BlockScope::Nested { excluded: true, .. });
        let marker = matches!(tag, Tag::Li) && flow.list == Some(karui_tree::ListStyle::Disc);
        if marker {
            self.pending_marker = true;
        }
        let mut kids: Vec<(Option<u64>, AnyElement)> = match tag {
            Tag::Img => {
                input_child = self.image_child(id, props, decl);
                Vec::new()
            }
            Tag::Svg => {
                input_child = Some(self.svg_child(id, decl, rotate));
                Vec::new()
            }
            Tag::Path | Tag::Rect | Tag::Circle => Vec::new(),
            Tag::Input | Tag::Textarea if text_input => {
                let placeholder = computed.placeholder.as_ref();
                let hint = placeholder.and_then(|d| d.color.as_ref()).map(|c| paint(c, &self.ctx));
                let transform = placeholder.and_then(|d| d.text_transform).or(flow.transform);
                let mode = text_mode.unwrap_or_default();
                input_child = Some(self.input_entity(id, props, hint, transform, mode, *tag == Tag::Textarea).into_any_element());
                Vec::new()
            }
            Tag::Select => {
                input_child = Some(self.select_child(id, props, disabled));
                Vec::new()
            }
            Tag::Markdown => {
                input_child = Some(self.markdown_child(id, props, decl));
                Vec::new()
            }
            Tag::Input if control.is_some() => {
                input_child = control.and_then(|kind| self.control(id, kind, props, decl, disabled));
                Vec::new()
            }
            Tag::Input => {
                let shown = props.value.as_deref().filter(|v| !v.is_empty());
                let text = shown.or(props.placeholder.as_deref()).unwrap_or("");
                let text = SharedString::from(shape_text(text, Some(karui_tree::WhiteSpace::Pre), flow.transform).into_owned());
                input_child = Some(text.into_any_element());
                Vec::new()
            }
            _ => self.children(id, pad + own_pad, wrap),
        };
        if marker {
            self.pending_marker = false;
        }
        self.close_block(block);
        self.parent_flex = parent_flex;
        self.inherit(saved);

        self.ctx.parent_size = tree
            .parent(id)
            .and_then(|p| crate::piece::inner_size(p, &self.last_bounds.borrow(), &self.scroll.borrow()))
            .map(|size| (f32::from(size.width), f32::from(size.height)));
        let mut style = base_refinement(decl, &self.ctx);
        fit_content(&mut style, decl, parent_flex);
        if let Some(kind) = control {
            crate::controls::default_size(kind, &mut style);
        }
        if as_row && decl.display == Some(Display::Block) {
            // Drawn as the baseline row below (it still fills its parent's width, as a block).
            style.display = None;
        }
        if style.display.is_none() {
            if text_input {
                // The text sits in the middle of an input's box, as in a browser; a textarea's
                // fills its box (and scrolls inside it).
                let textarea = *tag == Tag::Textarea;
                style.display = Some(gpui::Display::Flex);
                style.align_items = Some(if textarea { gpui::AlignItems::Stretch } else { gpui::AlignItems::Center });
                if style.overflow.x.is_none() {
                    style.overflow.x = Some(gpui::Overflow::Hidden);
                }
                if textarea && style.overflow.y.is_none() {
                    style.overflow.y = Some(gpui::Overflow::Hidden);
                }
            } else if *tag == Tag::Select {
                // The chosen option's text and the chevron, in a row in the middle of the box.
                style.display = Some(gpui::Display::Flex);
                style.align_items = Some(gpui::AlignItems::Center);
                if style.overflow.x.is_none() {
                    style.overflow.x = Some(gpui::Overflow::Hidden);
                }
            } else if button_box && button_blocks {
                style.display = Some(gpui::Display::Flex);
                style.flex_direction = Some(gpui::FlexDirection::Column);
                style.justify_content = Some(AlignContent::Center);
            } else if button_box {
                style.display = Some(gpui::Display::Flex);
                style.flex_wrap = Some(gpui::FlexWrap::Wrap);
                style.align_items = Some(gpui::AlignItems::Center);
                style.align_content = Some(AlignContent::Center);
                style.justify_content = justify;
            } else if as_row {
                style.display = Some(gpui::Display::Flex);
                style.flex_wrap = Some(gpui::FlexWrap::Wrap);
                style.align_items = Some(gpui::AlignItems::Baseline);
                style.justify_content = justify;
            } else {
                style.display = Some(gpui::Display::Block);
            }
        }
        if matches!(tag, Tag::Svg) && let Some((w, h)) = crate::svg::intrinsic_size(tree, id) {
            // An SVG without a CSS size is as big as it says.
            if style.size.width.is_none() {
                style.size.width = Some(px(w).into());
            }
            if style.size.height.is_none() {
                style.size.height = Some(px(h).into());
            }
        }
        // A textarea scrolls inside its box itself, so its scrollbar is not the box's.
        let field = self.interact.inputs.get(&id).map(|state| state.entity.clone()).filter(|_| *tag == Tag::Textarea);
        if let Some(field) = &field {
            let mode = match decl.overflow_y {
                Some(karui_tree::Overflow::Hidden) => gpui::ScrollbarMode::Never,
                Some(karui_tree::Overflow::Scroll) => gpui::ScrollbarMode::Always,
                _ => gpui::ScrollbarMode::Auto,
            };
            let width = px(self.styles.scrollbar().width);
            field.update(self.cx, |field, cx| field.set_scrollbar(mode, width, cx));
            style.overflow = gpui::PointRefinement { x: Some(gpui::Overflow::Hidden), y: Some(gpui::Overflow::Hidden) };
        }
        crate::style_map::scrollbars(&mut style, decl, self.styles.scrollbar());
        let (scroll_x, scroll_y) = (
            style.overflow.x == Some(gpui::Overflow::Scroll),
            style.overflow.y == Some(gpui::Overflow::Scroll),
        );

        if let HitSlot::Node(node) = &mut self.hits[hit] {
            node.clips = [style.overflow.x, style.overflow.y].iter().any(|o| o.is_some_and(|o| o != gpui::Overflow::Visible));
        }

        let (rem, widths) = (self.window.rem_size(), &style.border_widths);
        let both = |a: Option<gpui::AbsoluteLength>, b: Option<gpui::AbsoluteLength>| {
            [a, b].into_iter().flatten().fold(px(0.), |sum, w| sum + w.to_pixels(rem))
        };
        let border = gpui::size(both(widths.left, widths.right), both(widths.top, widths.bottom));
        if border == gpui::Size::default() {
            self.interact.borders.borrow_mut().remove(&id);
        } else {
            self.interact.borders.borrow_mut().insert(id, border);
        }
        let handle = (scroll_x || scroll_y).then(|| {
            self.seen_scroll.insert(id);
            self.scroll.borrow_mut().entry(id).or_default().clone()
        });
        // Gradients GPUI cannot draw as the node's background: painted over it, behind the children.
        let state_sets_background = [&computed.hover, &computed.disabled_hover, &computed.active, &computed.group_hover, &computed.focus, &computed.focus_visible]
            .into_iter()
            .any(|d| d.as_ref().is_some_and(|d| d.background.is_some()));
        if crate::gradient::needs_overlay_with(decl, state_sets_background) {
            if decl.background.is_none() {
                // The gradient is not the node's own background then (a state's colour goes under it).
                style.background = None;
            }
            kids.insert(0, (None, crate::gradient::overlay(id, decl, &self.ctx, &self.shared.gradients)));
        }
        if RECORD_DIAGNOSTICS && let Some(fill) = &style.background {
            self.shared.built_background.borrow_mut().insert(id, fill.clone());
        }
        if RECORD_DIAGNOSTICS {
            // Removed when it has none: a node a piece built (and may have animated) can be
            // built here next, once it stops animating.
            match style.opacity {
                Some(opacity) => self.shared.built_opacity.borrow_mut().insert(id, opacity),
                None => self.shared.built_opacity.borrow_mut().remove(&id),
            };
        }
        if RECORD_DIAGNOSTICS && (style.backdrop_blur.is_some() || style.blur.is_some()) {
            let sigma = |r: Option<Pixels>| r.map(f32::from);
            self.shared.built_blur.borrow_mut().insert(id, (sigma(style.backdrop_blur), sigma(style.blur)));
        }
        let mut tip_probe = None;
        let mut el = self.element(id, &kids, handle.as_ref());
        *el.style() = style;
        if let Some(piece) = self.piece.filter(|p| p.root == id) {
            self.root_style = Some(el.style().clone());
            self.root_fixed = crate::piece::fixed_size(decl, parent_flex);
            if piece.mode == Mode::Cached {
                crate::piece::fill_cached_box(el.style());
            }
        }
        // Overflow last: `overflow_*_scroll` writes the same base style.
        if scroll_x {
            el = el.overflow_x_scroll();
        }
        if scroll_y {
            el = el.overflow_y_scroll();
        }

        let scrolls: Option<Rc<dyn crate::scrollbar::Scrolls>> = match &field {
            Some(field) => {
                // Here and not in the field, for the wheel over the padding and the scrollbar.
                let wheel = field.clone();
                el = el.on_scroll(move |ev, _, cx| wheel.update(cx, |field, cx| field.on_scroll_wheel(ev, cx)));
                field.read(self.cx).text_scroll().map(|scroll| scroll as _)
            }
            None => handle.as_ref().map(|handle| Rc::new(handle.clone()) as _),
        };
        if let Some(scrolls) = scrolls
            && !decl.visibility_hidden.unwrap_or(self.invisible)
        {
            let mouse = (!pointer_none).then(|| crate::scrollbar::Mouse {
                state: self.interact.scrollbars.entry(id).or_default().clone(),
                pressed: Some(Rc::new(self.press_sender(id, region, disabled))),
            });
            el = el.scroll_overlay(crate::scrollbar::scrollbars(scrolls, self.styles.scrollbar(), &self.ctx, mouse));
        }

        // Interaction states. The refinements hold only what the variant sets; GPUI lays them
        // over the base style while the state is on.
        // `mouseenter` / `mouseleave` and the `hover:` style share GPUI's one hover listener.
        let enter = props.events.contains(EventMask::MOUSE_ENTER);
        let leave = props.events.contains(EventMask::MOUSE_LEAVE);
        let mut styled_hover = false;
        // Each refinement already leaves out what a later-sorting state variant sets.
        // A transitioned property is left out of the hover layer: the transition draws it.
        let hover = match &animated {
            Some(a) => a.hover.as_ref(),
            None => hover_decl,
        };
        match hover.filter(|_| !pointer_none) {
            Some(hover) => {
                let refinement = state_refinement(decl, hover, &self.ctx);
                if RECORD_DIAGNOSTICS {
                    self.shared.hover_built.borrow_mut().insert(id, refinement.clone());
                }
                el = el.hover(move |_| refinement);
                styled_hover = true;
            }
            None => {
                if RECORD_DIAGNOSTICS {
                    self.shared.hover_built.borrow_mut().remove(&id);
                }
            }
        }
        if !pointer_none {
            if !disabled && let Some(active) = &computed.active {
                let refinement = state_refinement(decl, active, &self.ctx);
                el = el.active(move |_| refinement);
            }
            if let (Some(group_hover), Some((_, group))) = (&computed.group_hover, nearest_group) {
                let refinement = state_refinement(decl, group_hover, &self.ctx);
                el = el.group_hover(group, move |_| refinement);
            }
        }
        // A cached piece replays the `group-hover:` listener it was drawn with, which follows
        // the group's hitbox of that frame: when the group is outside the piece, its hover
        // change draws the pieces that use it again (see `piece::Marker::mark_group_users`).
        let group_watch = (own_group.is_some() && self.pieces.active()).then(|| (self.pieces.marker(), self.view_id));
        if !pointer_none && (styled_hover || enter || leave || group_watch.is_some()) {
            let (hovered, sink) = (self.shared.hovered.clone(), self.sink.clone());
            let (entered, left_unsent) = (self.shared.entered.clone(), self.shared.left_unsent.clone());
            el = el.on_hover(move |on, window, cx| {
                if let Some((marker, view)) = &group_watch
                    && marker.mark_group_users(id)
                {
                    cx.notify(*view);
                }
                if styled_hover {
                    if *on {
                        hovered.borrow_mut().insert(id);
                    } else {
                        hovered.borrow_mut().remove(&id);
                    }
                }
                // Once per hover, by node: a re-identified element reports it again.
                // A node dropped from `entered` (hidden or moved away) whose element GPUI still
                // counts as hovered sends its `mouseleave` when GPUI reports it.
                let changed = if *on {
                    left_unsent.borrow_mut().remove(&id);
                    entered.borrow_mut().insert(id)
                } else {
                    entered.borrow_mut().remove(&id) || left_unsent.borrow_mut().remove(&id)
                };
                if changed && ((*on && enter) || (!*on && leave)) {
                    let kind = if *on { "mouseenter" } else { "mouseleave" };
                    sink(events::hover_json(kind, id, window.mouse_position(), &window.modifiers()));
                }
            });
        }
        if let Some(group) = own_group {
            el = el.group(group);
        }
        let wants_focus = computed.resolved.focus.is_some()
            || computed.resolved.focus_visible.is_some()
            || props.events.contains(EventMask::FOCUS)
            || props.events.contains(EventMask::BLUR)
            || props.auto_focus
            || control.is_some()
            || *tag == Tag::Select;
        let blocked = disabled || inert;
        self.apply_blocked(id, blocked);
        // `pointer-events: none` takes no pointer, but the keyboard can focus it: once focused,
        // the element tracks its handle.
        if !blocked
            && let Some(handle) = self.focus_handle(id, wants_focus && !pointer_none)
            && (!pointer_none || handle.is_focused(self.window))
        {
            el = el.track_focus(&handle);
            if let Some(focus) = &computed.focus {
                let refinement = state_refinement(decl, focus, &self.ctx);
                el = el.focus(move |_| refinement);
            }
            // With the stylesheet's `:focus-visible` rule under the class's own.
            if let Some(focus) = &computed.focus_visible {
                let refinement = state_refinement(decl, focus, &self.ctx);
                el = el.focus_visible(move |_| refinement);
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
        if !pointer_none {
            // Before the pointer listeners, so the page hears the `mousedown` before the selection
            // change it makes (bubble listeners run last-registered first).
            if block == crate::selection::BlockScope::Opened && !blocked {
                el = self.block_listeners(el, id);
            } else if excluded {
                el = self.excluded_listener(el);
            }
            let click = props.events.contains(EventMask::CLICK) || self.page.contains(EventMask::CLICK) || disabled;
            el = self.pointer_listeners(el, id, region, click, disabled);
            el = self.control_listeners(el, id, tag, control, blocked);
            el = self.summary_listener(el, id, tag, blocked);
            (el, tip_probe) = self.title_tooltip(el, id, props.title.as_deref());
            el = self.move_listener(el, id, move_relevant);
            el = self.wheel_listener(el, id, wheel_relevant);
        }
        // A fixed or raised node covers what is behind it, as in a browser. So does a positioned
        // one over its siblings, but not the boxes around it (see `stacking`), and one that takes
        // the pointer back inside a box that does not (HML's toasts, in their fixed list).
        let positioned = decl.position == Some(Position::Absolute) && decl.z_index.unwrap_or(0) >= 0;
        let covers = raised.is_none() && !pointer_none && !self.invisible && (positioned || inherited_none);
        if raised.is_some() && !pointer_none {
            el = el.occlude();
        } else if covers {
            el = el.karui_cover();
        }
        let built = el.children(kids.into_iter().map(|(_, e)| e)).children(input_child).children(tip_probe).into_any_element();
        // A positioned icon sits over the field next to it (CSS paints positioned boxes above
        // in-flow ones; GPUI paints in tree order).
        if let Some(stack) = raised {
            return Some(crate::stacking::raise(built, stack.priority()));
        }
        if positioned_svg {
            return Some(crate::stacking::raise_in_place(built, self.stack.above_flow()));
        }
        Some(built)
    }
}
