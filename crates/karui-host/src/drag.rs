//! OS file drags: `dragenter`, `dragover`, `dragleave` and `drop` with the dragged paths.
//!
//! GPUI turns a file drag into a stream of mouse moves with an active drag holding the
//! `ExternalPaths`, and the drop into a mouse up. No node carries a listener of its own: one on
//! the root container (and the window's mouse up) takes each move and the drop, asks
//! [`WindowView::topmost_at`] which node is under the pointer, and stops the event, so no
//! `mousemove` or hover reaches the page during a file drag. They do not depend on GPUI's hover,
//! so a box over the page (a modal, a toast) hides nothing from `document` listeners. A page that
//! listens for no drag event at all never sees the drag: the window swallows the moves and the
//! drop.
//!
//! Browser order is kept: a new target gets `dragenter` before the old one gets `dragleave`;
//! `dragover` goes out at most once a frame; a drop is not preceded by `dragleave`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, DragMoveEvent, ExternalPaths, FileDropEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, WeakEntity, Window};
use karui_tree::{EventMask, Node, NodeKind, ROOT};
use serde_json::{Value, json};

use crate::interact::Shared;
use crate::view::{EventSink, WindowView};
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
    fn dropped(&self, id: u64, rel: EventMask, at: Point<Pixels>, sink: &EventSink) {
        self.throttle.cancel();
        self.current.set(None);
        let paths = std::mem::take(&mut *self.paths.borrow_mut());
        if rel.contains(EventMask::DROP) {
            // The page always hears a `dragover` for the node it is dropped on (a browser keeps
            // sending them): the throttled one may have been held back, and it is what tells the
            // page the node takes the drop.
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

impl WindowView {
    /// The node a file drag at `at` is over (the bare page is [`ROOT`]) and the drag events its
    /// own handlers, its ancestors' and the page's cover.
    fn drag_target(&self, at: Point<Pixels>) -> (u64, EventMask) {
        let id = self.topmost_at(at).unwrap_or(ROOT);
        let Ok(core) = self.core.try_borrow() else { return (id, EventMask::default()) };
        let Some(tree) = core.tree(self.wc) else { return (id, EventMask::default()) };
        let mut relevant = tree.listeners().intersection(EventMask::DRAG);
        let mut node = Some(id);
        while let Some(n) = node {
            if let Some(Node { kind: NodeKind::Element { props, .. }, .. }) = tree.node(n) {
                relevant.insert(props.events.intersection(EventMask::DRAG));
            }
            node = tree.parent(n);
        }
        (id, relevant)
    }
}

/// The root container's file-drag listener: every move of a file drag, wherever the pointer is.
pub(crate) fn root_listener(root: gpui::Stateful<gpui::Div>, cx: &mut Context<WindowView>) -> gpui::Stateful<gpui::Div> {
    root.on_drag_move::<ExternalPaths>(cx.listener(|view, ev: &DragMoveEvent<ExternalPaths>, window, cx| {
        *view.shared.drag.paths.borrow_mut() = path_strings(ev.drag(cx));
        let at = ev.event.position;
        let (id, relevant) = view.drag_target(at);
        view.shared.drag.over(id, relevant, at, &view.sink, window);
        cx.stop_propagation();
    }))
}

/// The window-level listeners: the file drag leaving the window, the drop, and the swallowing of
/// a drag no node or page listener wants (it must not reach the page as moves, hover or a
/// `mouseup`).
pub(crate) fn paint_listeners(shared: &Shared, sink: EventSink, view: WeakEntity<WindowView>, window: &mut Window) {
    let (state, exit_sink) = (shared.drag.clone(), sink.clone());
    window.on_mouse_event(move |ev: &FileDropEvent, phase, _, _| {
        if phase.capture() && matches!(ev, FileDropEvent::Exited) {
            state.exited(&exit_sink);
        }
    });
    let mask = shared.mask.clone();
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
        if phase.capture() && cx.has_active_drag() && !mask.get().intersects(EventMask::DRAG) {
            cx.stop_propagation();
        }
    });
    let (mask, state) = (shared.mask.clone(), shared.drag.clone());
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
        if !phase.capture() || !cx.has_active_drag() {
            return;
        }
        // A file drag has entered a node (`current`); GPUI ends the drag after this event.
        if mask.get().intersects(EventMask::DRAG) {
            if state.current.get().is_none() {
                return;
            }
            if let Ok((id, relevant)) = view.read_with(cx, |view, _| view.drag_target(ev.position)) {
                state.dropped(id, relevant, ev.position, &sink);
            }
        }
        cx.stop_propagation();
    });
}
