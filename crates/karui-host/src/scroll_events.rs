//! `scroll` and `wheel` events.
//!
//! A scroll container's offset changes under the wheel (GPUI scrolls it), under `scrollTop = n`
//! from the page, or when its content shrinks. Each frame, once the layout is published to the
//! page's store (so `scrollTop` read in the handler is already the new value), [`ScrollWatch`]
//! sends one `scroll` event for every container whose offset moved since the last frame: that is
//! "at most once per frame per node" without any timer. A container's first sight is a baseline,
//! not a scroll.
//!
//! `wheel` goes to the topmost node under the pointer, as `mousemove` does; the page bubbles it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{ScrollHandle, ScrollEvent, Window, px};
use karui_tree::EventMask;
use serde_json::json;

use crate::view::{Builder, EventSink};

/// The DOM size of one wheel "line" step, for devices that scroll by lines.
const LINE_PX: f32 = 16.0;

/// `(scrollTop, scrollHeight, clientHeight)` of a scroll container, in CSS px.
pub(crate) fn metrics(handle: &ScrollHandle) -> (f32, f32, f32) {
    let client = f32::from(handle.bounds().size.height - handle.gutters().height);
    (-f32::from(handle.offset().y), client + f32::from(handle.max_offset().y), client)
}

/// Which scroll containers the page wants `scroll` events from.
#[derive(Default)]
pub(crate) struct ScrollWants {
    /// A `window` or `document` capture listener: every container's scroll is wanted.
    pub(crate) all: bool,
    /// Containers with their own `onScroll`.
    pub(crate) nodes: HashSet<u64>,
}

/// The `scrollTop` each container had when the last frame was laid out.
#[derive(Default)]
pub(crate) struct ScrollWatch {
    last: RefCell<HashMap<u64, f32>>,
}

impl ScrollWatch {
    /// Sends a `scroll` event for each wanted container in `handles` (that was drawn) whose
    /// offset moved since the last call.
    pub(crate) fn check(
        &self,
        handles: &HashMap<u64, ScrollHandle>,
        drawn: &HashSet<u64>,
        wants: &ScrollWants,
        sink: &EventSink,
    ) {
        let mut last = self.last.borrow_mut();
        last.retain(|id, _| handles.contains_key(id));
        let mut moved: Vec<(u64, (f32, f32, f32))> = Vec::new();
        for (&id, handle) in handles {
            if !drawn.contains(&id) {
                continue;
            }
            let m = metrics(handle);
            match last.insert(id, m.0) {
                Some(before) if (before - m.0).abs() > 0.01 => moved.push((id, m)),
                _ => {}
            }
        }
        drop(last);
        moved.sort_by_key(|(id, _)| *id);
        for (id, (top, height, client)) in moved {
            if wants.all || wants.nodes.contains(&id) {
                sink(scroll_json(id, top, height, client));
            }
        }
    }
}

pub(crate) fn scroll_json(target: u64, top: f32, height: f32, client: f32) -> String {
    json!({"type": "scroll", "target": target, "scrollTop": top, "scrollHeight": height, "clientHeight": client})
        .to_string()
}

pub(crate) fn wheel_json(target: u64, dx: f32, dy: f32) -> String {
    json!({"type": "wheel", "target": target, "deltaX": dx, "deltaY": dy}).to_string()
}

impl Builder<'_, '_> {
    /// `wheel` for node `id`: the topmost node under the pointer claims it; it is sent when that
    /// node or an ancestor has `onWheel`, or the page listens for `wheel`. Only built when some
    /// node or the page wants wheels at all.
    pub(crate) fn wheel_listener(&self, el: gpui::Stateful<gpui::Div>, id: u64, relevant: bool) -> gpui::Stateful<gpui::Div> {
        if !self.shared.mask.get().contains(EventMask::WHEEL) {
            return el;
        }
        let (sink, wheeled) = (self.sink.clone(), self.shared.wheeled.clone());
        el.on_scroll(move |ev: &ScrollEvent, _, _| {
            if wheeled.claim(None, id) && relevant {
                // GPUI's delta moves content (down is negative); the DOM's moves the view.
                let d = ev.delta.pixel_delta(px(LINE_PX));
                // `+ 0.0` turns -0 into 0.
                sink(wheel_json(id, -f32::from(d.x) + 0.0, -f32::from(d.y) + 0.0));
            }
        })
    }
}

/// The capture-phase reset that makes "the first node to claim" a wheel mean "the topmost".
pub(crate) fn paint_listeners(wheeled: std::rc::Rc<crate::events::Pointer>, window: &mut Window) {
    window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
        if phase.capture() {
            wheeled.reset();
        }
    });
}
