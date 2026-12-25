//! OS file drags: `dragenter`, `dragover`, `dragleave` and `drop` with the dragged paths.
//!
//! GPUI turns a file drag into a stream of mouse moves with an active drag holding the
//! `ExternalPaths`, and the drop into a mouse up. The topmost node under the pointer takes each
//! move (its listener runs first, claims it and stops it, so no `mousemove` or hover reaches the
//! page during a file drag) and each drop. A page that listens for no drag event at all never sees
//! the drag: the window swallows the moves and the drop.
//!
//! Browser order is kept: a new target gets `dragenter` before the old one gets `dragleave`;
//! `dragover` goes out at most once a frame; a drop is not preceded by `dragleave`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{ExternalPaths, FileDropEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window};
use karui_tree::{EventMask, ROOT};
use serde_json::{Value, json};

use crate::interact::Shared;
use crate::view::{Builder, EventSink};
use crate::window_events::MoveThrottle;

/// The node and its relevant drag events (its own and its ancestors', and the page's) that
/// last had the file drag over it.
type Current = (u64, EventMask);

#[derive(Default)]
pub(crate) struct DragState {
    /// The dragged files, as of the last move.
    paths: RefCell<Vec<String>>,
    /// The node the drag is over, once it has entered one.
    current: Cell<Option<Current>>,
    /// The last pointer position over the window.
    at: Cell<Point<Pixels>>,
    throttle: Rc<MoveThrottle>,
}

/// A drag event on node `target`.
pub(crate) fn drag_json(kind: &str, target: Option<u64>, paths: &[String], at: Point<Pixels>) -> String {
    let paths: Vec<Value> = paths.iter().map(|p| Value::String(p.clone())).collect();
    json!({"type": kind, "target": target, "paths": paths, "x": f32::from(at.x), "y": f32::from(at.y)}).to_string()
}

fn path_strings(paths: &ExternalPaths) -> Vec<String> {
    paths.paths().iter().map(|p: &PathBuf| p.to_string_lossy().into_owned()).collect()
}

impl DragState {
    /// The file drag is over node `id` at `at`.
    fn over(&self, id: u64, rel: EventMask, at: Point<Pixels>, sink: &EventSink, window: &mut Window) {
        self.at.set(at);
        let paths = self.paths.borrow().clone();
        let prev = self.current.get();
        if prev.map(|(p, _)| p) != Some(id) {
            self.current.set(Some((id, rel)));
            if rel.contains(EventMask::DRAG_ENTER) {
                sink(drag_json("dragenter", Some(id), &paths, at));
            }
            if let Some((old, old_rel)) = prev
                && old_rel.contains(EventMask::DRAG_LEAVE)
            {
                sink(drag_json("dragleave", Some(old), &paths, at));
            }
        }
        if rel.contains(EventMask::DRAG_OVER) {
            self.throttle.send(drag_json("dragover", Some(id), &paths, at), sink, window);
        }
    }

    /// The files were dropped on node `id`.
    fn dropped(&self, id: u64, rel: EventMask, paths: &ExternalPaths, at: Point<Pixels>, sink: &EventSink) {
        self.throttle.cancel();
        self.current.set(None);
        self.paths.borrow_mut().clear();
        if rel.contains(EventMask::DROP) {
            // The page always hears a `dragover` for the node it is dropped on (a browser keeps
            // sending them): the throttled one may have been held back, and it is what tells the
            // page the node takes the drop.
            let paths = path_strings(paths);
            sink(drag_json("dragover", Some(id), &paths, at));
            sink(drag_json("drop", Some(id), &paths, at));
        }
    }

    /// The pointer left the window with the files.
    fn exited(&self, sink: &EventSink) {
        self.throttle.cancel();
        if let Some((id, rel)) = self.current.take()
            && rel.contains(EventMask::DRAG_LEAVE)
        {
            let paths = std::mem::take(&mut *self.paths.borrow_mut());
            sink(drag_json("dragleave", Some(id), &paths, self.at.get()));
        }
        self.paths.borrow_mut().clear();
    }
}

impl Builder<'_, '_> {
    /// The file-drag listeners of node `id`, built only when some node or the page wants a drag
    /// event. `relevant` is the drag events its own handlers, its ancestors' and the page's cover.
    pub(crate) fn drag_listeners(&self, el: gpui::Stateful<gpui::Div>, id: u64, relevant: EventMask) -> gpui::Stateful<gpui::Div> {
        if !self.shared.mask.get().intersects(EventMask::DRAG) {
            return el;
        }
        let (state, sink) = (self.shared.drag.clone(), self.sink.clone());
        let mut el = el.on_mouse_move({
            let (state, sink) = (state.clone(), sink.clone());
            move |ev: &MouseMoveEvent, window, cx| {
                if cx.has_active_drag() {
                    state.over(id, relevant, ev.position, &sink, window);
                    cx.stop_propagation();
                }
            }
        });
        if id == ROOT {
            // Capture phase, before any node's listener: what is being dragged.
            let state = state.clone();
            el = el.on_drag_move::<ExternalPaths>(move |ev, _, cx| {
                *state.paths.borrow_mut() = path_strings(ev.drag(cx));
            });
        }
        el.on_drop::<ExternalPaths>(move |paths, window, _| {
            state.dropped(id, relevant, paths, window.mouse_position(), &sink);
        })
    }
}

/// The window-level listeners: the file drag leaving the window, and the swallowing of a drag no
/// node or page listener wants (it must not reach the page as moves, hover or a `mouseup`).
pub(crate) fn paint_listeners(shared: &Shared, sink: EventSink, window: &mut Window) {
    let state = shared.drag.clone();
    window.on_mouse_event(move |ev: &FileDropEvent, phase, _, _| {
        if phase.capture() && matches!(ev, FileDropEvent::Exited) {
            state.exited(&sink);
        }
    });
    let mask = shared.mask.clone();
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
        if phase.capture() && cx.has_active_drag() && !mask.get().intersects(EventMask::DRAG) {
            cx.stop_propagation();
        }
    });
    let mask = shared.mask.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase.capture() && cx.has_active_drag() && !mask.get().intersects(EventMask::DRAG) {
            cx.stop_propagation();
        }
    });
}
