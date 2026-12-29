//! The scrollbars KarUI draws, and their use with the mouse.
//!
//! A bar is drawn over what it scrolls (`scroll_overlay` in the vendored GPUI), in the space the
//! layout keeps for it. It has the stylesheet's `::-webkit-scrollbar` look ([`ScrollbarStyle`]).
//! The thumb is dragged; a press beside it moves a page towards the pointer, and again while it is
//! held. The page hears a press as one on the box itself, but there is no click and the focus and the
//! selection stay. The left button holds the bar: until its release the pointer hits only the bar and
//! the boxes around it, so nothing else is hovered and the `mouseup` is the box's. The rest the page
//! hears are the `scroll` events that follow from the new offset, as for the wheel (`scroll_events`).
//!
//! What is held is in an [`Interaction`], one for each thing that scrolls. The listeners are the
//! window's, put up by each frame that draws the bars: a box that goes takes them, its
//! [`Interaction`] and the timer in it along.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Along, AnyElement, App, Axis, Bounds, CursorStyle, EntityId, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, ScrollHandle, Task, Window, canvas, fill, point, px, size,
};
use karui_tree::{Background, ScrollbarStyle};

use crate::interact::RECORD_DIAGNOSTICS;
use crate::style_map::{StyleCtx, paint};

/// The shortest a thumb gets, with the space around it.
const MIN_THUMB: f32 = 20.0;
/// How long a press in the track waits before it repeats, and how long between two repeats.
const REPEAT_AFTER: Duration = Duration::from_millis(250);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

/// Where a thumb is in its track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thumb {
    pub start: f32,
    pub len: f32,
}

/// The thumb of a `track` px long bar over `content` px that show in `client` px, scrolled by
/// `offset`. None when the content fits.
pub(crate) fn thumb(track: f32, client: f32, content: f32, offset: f32) -> Option<Thumb> {
    let max = content - client;
    if max <= 0.0 || track <= 0.0 {
        return None;
    }
    let len = (track * client / content).max(MIN_THUMB).min(track);
    Some(Thumb { start: (offset / max).clamp(0.0, 1.0) * (track - len), len })
}

/// The offset that puts the thumb at `thumb_start` (or as near as it goes): undoes [`thumb`].
pub(crate) fn offset_at(track: f32, client: f32, content: f32, thumb_start: f32) -> f32 {
    let room = thumb(track, client, content, 0.0).map_or(0.0, |t| track - t.len);
    if room <= 0.0 {
        return 0.0;
    }
    (thumb_start / room).clamp(0.0, 1.0) * (content - client)
}

/// What a scrollbar shows of one axis, in px.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Extent {
    /// How much of the content shows.
    pub client: f32,
    pub content: f32,
    /// How far it is scrolled.
    pub offset: f32,
    /// How thick the bar is: the space it has in the layout, 0 when there is none.
    pub gutter: f32,
}

/// What a scrollbar moves: a box's ScrollHandle, a textarea or a select's list.
pub(crate) trait Scrolls {
    fn extent(&self, axis: Axis) -> Extent;
    fn scroll_to(&self, axis: Axis, offset: f32);
}

impl Scrolls for ScrollHandle {
    fn extent(&self, axis: Axis) -> Extent {
        let (gutters, client) = (self.gutters(), f32::from(self.viewport().size.along(axis)));
        Extent {
            client,
            content: client + f32::from(self.max_offset().along(axis)),
            offset: -f32::from(self.offset().along(axis)),
            gutter: f32::from(gutters.along(axis.invert())),
        }
    }

    fn scroll_to(&self, axis: Axis, offset: f32) {
        self.set_offset(self.offset().apply_along(axis, |_| px(-offset)));
    }
}

/// Where a thumb was painted, and its colour.
type PaintedThumb = (Bounds<Pixels>, Hsla);

/// What the mouse does with the bars of one box, between frames.
#[derive(Default)]
pub(crate) struct Interaction {
    held: Cell<Option<Held>>,
    /// The held bar's track, as last drawn.
    track: Cell<Bounds<Pixels>>,
    /// Repeats a press in the track. Only while it is held.
    repeat: RefCell<Option<Task<()>>>,
    /// Whether `repeat` is still going: it ends when the thumb gets to the pointer.
    repeating: Cell<bool>,
    /// The thumbs as last painted, vertical and horizontal (tests).
    painted: Cell<[Option<PaintedThumb>; 2]>,
}

#[derive(Clone, Copy)]
struct Held {
    axis: Axis,
    grab: Grab,
}

#[derive(Clone, Copy)]
enum Grab {
    /// The thumb, this far from its start.
    Thumb(f32),
    /// The track after the thumb (`forward`) or before it, with the pointer at `at` in the window.
    Track { forward: bool, at: Pixels },
    /// A track without a thumb.
    Empty,
}

type OnPress = Rc<dyn Fn(&MouseDownEvent, &App)>;

/// What the mouse does with a box's scrollbars.
pub(crate) struct Mouse {
    pub state: Rc<Interaction>,
    /// Tells the page of a press on them.
    pub pressed: Option<OnPress>,
}

impl Interaction {
    pub(crate) fn painted(&self, axis: Axis) -> Option<PaintedThumb> {
        self.painted.get()[axis as usize]
    }

    /// The bar is let go. What is under the pointer is hit again.
    fn release(&self, window: &mut Window) {
        self.repeat.take();
        self.repeating.set(false);
        if self.held.take().is_some() {
            window.karui_hold_pointer(None);
        }
    }

    /// The left button went down on the bar of `axis`, whose track is at `track`.
    #[allow(clippy::too_many_arguments)]
    fn press(self: &Rc<Self>, target: &Rc<dyn Scrolls>, axis: Axis, track: Bounds<Pixels>, at: Pixels, view: EntityId, window: &mut Window, cx: &mut App) {
        let extent = target.extent(axis);
        let in_track = f32::from(at - track.origin.along(axis));
        self.track.set(track);
        let Some(thumb) = thumb(track.size.along(axis).into(), extent.client, extent.content, extent.offset) else {
            self.held.set(Some(Held { axis, grab: Grab::Empty }));
            return;
        };
        if (thumb.start..thumb.start + thumb.len).contains(&in_track) {
            self.held.set(Some(Held { axis, grab: Grab::Thumb(in_track - thumb.start) }));
            return;
        }
        self.held.set(Some(Held { axis, grab: Grab::Track { forward: in_track > thumb.start, at } }));
        self.page(&**target, view, window, cx);
        self.repeat_after(REPEAT_AFTER, target, view, window, cx);
    }

    /// Pages after `wait`, and then on until the thumb is at the pointer.
    fn repeat_after(self: &Rc<Self>, mut wait: Duration, target: &Rc<dyn Scrolls>, view: EntityId, window: &mut Window, cx: &mut App) {
        let (state, target) = (Rc::downgrade(self), target.clone());
        self.repeating.set(true);
        let repeat = window.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(wait).await;
                wait = REPEAT_EVERY;
                let Some(state) = state.upgrade() else { return };
                if !cx.update(|window, cx| state.page(&*target, view, window, cx)).unwrap_or(false) {
                    state.repeating.set(false);
                    return;
                }
            }
        });
        self.repeat.replace(Some(repeat));
    }

    /// Moves by what shows towards the pointer that holds the track. False once the thumb is there.
    fn page(&self, target: &dyn Scrolls, view: EntityId, window: &mut Window, cx: &mut App) -> bool {
        if !window.karui_pointer_pressed() {
            // Released where the box could not see it.
            self.release(window);
            return false;
        }
        let Some((axis, offset)) = self.next_page(target) else { return false };
        move_to(target, axis, offset, view, cx)
    }

    /// The offset a page nearer to the pointer that holds the track. None once the thumb is there.
    fn next_page(&self, target: &dyn Scrolls) -> Option<(Axis, f32)> {
        let Some(Held { axis, grab: Grab::Track { forward, at } }) = self.held.get() else { return None };
        let (track, extent) = (self.track.get(), target.extent(axis));
        let thumb = thumb(track.size.along(axis).into(), extent.client, extent.content, extent.offset)?;
        let at = f32::from(at - track.origin.along(axis));
        let (there, by) = match forward {
            true => (at < thumb.start + thumb.len, extent.client),
            false => (at >= thumb.start, -extent.client),
        };
        let offset = clamped(extent, extent.offset + by);
        (!there && offset != extent.offset).then_some((axis, offset))
    }

    /// The pointer moved to `at` with the button down.
    fn follow(self: &Rc<Self>, held: Held, target: &Rc<dyn Scrolls>, at: Pixels, view: EntityId, window: &mut Window, cx: &mut App) {
        match held.grab {
            Grab::Thumb(grabbed) => {
                let (track, extent) = (self.track.get(), target.extent(held.axis));
                let start = f32::from(at - track.origin.along(held.axis)) - grabbed;
                let offset = offset_at(track.size.along(held.axis).into(), extent.client, extent.content, start);
                move_to(&**target, held.axis, offset, view, cx);
            }
            Grab::Track { forward, .. } => {
                self.held.set(Some(Held { grab: Grab::Track { forward, at }, ..held }));
                // Past the thumb again, on the side it was moving to.
                if !self.repeating.get() && self.next_page(&**target).is_some() {
                    self.repeat_after(REPEAT_EVERY, target, view, window, cx);
                }
            }
            Grab::Empty => {}
        }
    }
}

/// `offset`, or as near as `extent` goes.
fn clamped(extent: Extent, offset: f32) -> f32 {
    offset.min(extent.content - extent.client).max(0.0)
}

/// Scrolls `target` to `offset`, or as far as it goes. False when it is there already.
fn move_to(target: &dyn Scrolls, axis: Axis, offset: f32, view: EntityId, cx: &mut App) -> bool {
    let extent = target.extent(axis);
    let offset = clamped(extent, offset);
    if offset == extent.offset {
        return false;
    }
    target.scroll_to(axis, offset);
    cx.notify(view);
    true
}

/// The track of the bar of `axis` in the box at `bounds`. The corner between two bars is in neither.
fn track(bounds: Bounds<Pixels>, axis: Axis, gutter: Pixels, corner: Pixels) -> Bounds<Pixels> {
    let long = bounds.size.along(axis) - corner;
    let (origin, size) = match axis {
        Axis::Vertical => (point(bounds.right() - gutter, bounds.top()), size(gutter, long)),
        Axis::Horizontal => (point(bounds.left(), bounds.bottom() - gutter), size(long, gutter)),
    };
    Bounds::new(origin, size)
}

/// The scrollbars of `target`, to be laid out over the box inside its borders. Without a `mouse`
/// they are only drawn (`pointer-events: none`).
pub(crate) fn scrollbars(target: Rc<dyn Scrolls>, style: &ScrollbarStyle, ctx: &StyleCtx, mouse: Option<Mouse>) -> AnyElement {
    let color = style.thumb.background.as_ref().map(|Background::Color(c)| paint(c, ctx));
    let (radius, inset) = (style.thumb.radius.unwrap_or(0.0), style.thumb_inset);
    let (measured, pressable) = (target.clone(), mouse.as_ref().map(|mouse| mouse.state.clone()));
    canvas(
        move |bounds, window, _| {
            let (y, x) = (measured.extent(Axis::Vertical), measured.extent(Axis::Horizontal));
            [(Axis::Vertical, y, x.gutter), (Axis::Horizontal, x, y.gutter)].map(|(axis, extent, corner)| {
                let track = track(bounds, axis, px(extent.gutter), px(corner));
                let held = pressable.as_ref().filter(|state| state.held.get().is_some_and(|held| held.axis == axis));
                // A held bar holds the pointer even once the content fits and it has no space.
                let hitbox = pressable.as_ref().filter(|_| held.is_some() || extent.gutter > 0.0).map(|_| window.karui_insert_cover(track));
                if let (Some(state), Some(hitbox)) = (held, &hitbox) {
                    state.track.set(track);
                    window.karui_hold_pointer(Some(hitbox.id));
                }
                (axis, extent, track, hitbox)
            })
        },
        move |_, bars, window, _| {
            let view = window.current_view();
            let mut painted = [None; 2];
            for (axis, extent, track, hitbox) in bars {
                if extent.gutter > 0.0
                    && let Some(color) = color
                    && let Some(thumb) = thumb(track.size.along(axis).into(), extent.client, extent.content, extent.offset)
                {
                    let mut bounds = track;
                    bounds.origin = bounds.origin.apply_along(axis, |start| start + px(thumb.start));
                    bounds.size = bounds.size.apply_along(axis, |_| px(thumb.len));
                    // As a transparent border of `inset` px does with `background-clip: content-box`.
                    let radius = radius.min(thumb.len.min(extent.gutter) / 2.0) - inset;
                    let bounds = bounds.dilate(px(-inset));
                    window.paint_quad(fill(bounds, color).corner_radii(px(radius.max(0.0))));
                    painted[axis as usize] = Some((bounds, color));
                }
                let (Some(mouse), Some(hitbox)) = (&mouse, hitbox) else { continue };
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let (state, pressed, target) = (mouse.state.clone(), mouse.pressed.clone(), target.clone());
                // On the way up, before the listeners of what is under the bar and around it.
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() || !hitbox.is_hovered(window) {
                        return;
                    }
                    cx.stop_propagation();
                    // Focus stays where it is.
                    window.prevent_default();
                    if let Some(pressed) = &pressed {
                        pressed(ev, cx);
                    }
                    if ev.button == MouseButton::Left {
                        let track = window.karui_hitbox_bounds(hitbox.id).unwrap_or(hitbox.bounds);
                        state.press(&target, axis, track, ev.position.along(axis), view, window, cx);
                        window.karui_hold_pointer(Some(hitbox.id));
                    }
                });
            }
            let Some(Mouse { state, .. }) = mouse else { return };
            if RECORD_DIAGNOSTICS {
                state.painted.set(painted);
            }
            held_listeners(state, target, view, window);
        },
    )
    .size_full()
    .into_any_element()
}

/// While a bar is held, the pointer is its own wherever it goes: nothing hears it move.
fn held_listeners(state: Rc<Interaction>, target: Rc<dyn Scrolls>, view: EntityId, window: &mut Window) {
    let pressed = state.clone();
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _| {
        if phase.capture() && ev.button == MouseButton::Left {
            // The release before this press was never seen.
            pressed.release(window);
        }
    });
    let moved = state.clone();
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        let Some(held) = moved.held.get().filter(|_| phase.capture()) else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            // Released where the window could not see it.
            moved.release(window);
            return;
        }
        cx.stop_propagation();
        moved.follow(held, &target, ev.position.along(held.axis), view, window, cx);
    });
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
        if phase.capture() && ev.button == MouseButton::Left && state.held.get().is_some() {
            let state = state.clone();
            // Once the box has heard it. A cached view that has the pointer over it is drawn again
            // too, for its hover styles.
            window.defer(cx, move |window, _| {
                state.release(window);
                window.refresh();
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_shows_how_much_and_where() {
        assert_eq!(thumb(100.0, 100.0, 400.0, 0.0), Some(Thumb { start: 0.0, len: 25.0 }));
        assert_eq!(thumb(100.0, 100.0, 400.0, 300.0), Some(Thumb { start: 75.0, len: 25.0 }));
        assert_eq!(thumb(100.0, 100.0, 100_000.0, 0.0).unwrap().len, 20.0);
        assert_eq!(thumb(100.0, 100.0, 100.0, 0.0), None);
        assert_eq!(thumb(0.0, 0.0, 100.0, 0.0), None);
        // A track shorter than the shortest thumb is full.
        assert_eq!(thumb(12.0, 12.0, 100.0, 50.0), Some(Thumb { start: 0.0, len: 12.0 }));
    }

    #[test]
    fn offset_at_undoes_thumb() {
        for (track, client, content) in [(100.0, 100.0, 400.0), (90.0, 95.0, 5000.0), (300.0, 310.0, 311.0)] {
            let max: f32 = content - client;
            for step in 0..=20 {
                let offset = max * step as f32 / 20.0;
                let start = thumb(track, client, content, offset).unwrap().start;
                assert!((offset_at(track, client, content, start) - offset).abs() < 0.5, "{offset} of {max}");
            }
            assert_eq!(offset_at(track, client, content, -50.0), 0.0);
            assert_eq!(offset_at(track, client, content, 5000.0), max);
        }
        assert_eq!(offset_at(100.0, 100.0, 100.0, 10.0), 0.0);
        assert_eq!(offset_at(12.0, 12.0, 100.0, 5.0), 0.0);
    }
}
