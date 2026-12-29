//! What a frame publishes once it is laid out, its raised boxes too (`view::LaidOut`): every
//! element's layout to the page's layout store, then the events that wait for that layout
//! (`toggle`, `scroll`).
//!
//! The first frame for a store publishes every element ([`LayoutStore::publish`]). After that the
//! view keeps a copy of what the store holds ([`Published`]) and sends only the differences
//! ([`LayoutStore::publish_delta`]). While the tree has not changed, only the nodes drawn in this
//! frame and the ones visible in the last can have a different layout, so only those are measured
//! again; a tree change measures every element and drops the ones that are gone.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{Bounds, Pixels, ScrollHandle, Size};

use crate::layout_store::{LayoutStore, NodeLayout};
use crate::scroll_events::{ScrollWants, ScrollWatch};
use crate::view::EventSink;

/// What the view last published to its page's layout store.
#[derive(Default)]
pub(crate) struct Published {
    /// The store it went to (a new page brings a new store, which gets everything again).
    store: Option<LayoutStore>,
    /// The element list it covered (the view reuses the same list while the tree is unchanged).
    elements: Option<Rc<Vec<u64>>>,
    /// What the store holds: every element's layout.
    layouts: HashMap<u64, NodeLayout>,
    /// The elements whose published layout is visible.
    visible: HashSet<u64>,
}

impl Published {
    fn record(&mut self, id: u64, layout: NodeLayout) {
        self.layouts.insert(id, layout);
        if layout.visible {
            self.visible.insert(id);
        } else {
            self.visible.remove(&id);
        }
    }
}

/// What a frame publishes to the page's layout store once it is laid out.
pub(crate) struct Publish {
    pub(crate) store: Option<LayoutStore>,
    /// The page's generation when the frame was built.
    pub(crate) generation: u64,
    pub(crate) elements: Rc<Vec<u64>>,
    pub(crate) bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    pub(crate) drawn: Rc<RefCell<HashSet<u64>>>,
    pub(crate) scroll: Rc<RefCell<HashMap<u64, ScrollHandle>>>,
    /// See [`crate::interact::Interact::borders`].
    pub(crate) borders: Rc<RefCell<HashMap<u64, Size<Pixels>>>>,
    pub(crate) watch: Rc<ScrollWatch>,
    pub(crate) wants: Rc<ScrollWants>,
    pub(crate) sink: EventSink,
    /// Events that wait for this frame's layout (see `disclosure`).
    pub(crate) after: Vec<String>,
    pub(crate) last: Rc<RefCell<Published>>,
}

impl Publish {
    /// Every element: where it was drawn, or not visible (hidden, or under a hidden ancestor).
    /// Then the containers that scrolled since the last frame are reported, so a handler reads
    /// the new `scrollTop` from the store it was just published to.
    pub(crate) fn run(&self) {
        self.publish();
        for event in &self.after {
            (self.sink)(event.clone());
        }
        self.watch.check(&self.scroll.borrow(), &self.drawn.borrow(), &self.wants, &self.sink);
    }

    fn publish(&self) {
        let Some(store) = &self.store else { return };
        let (bounds, drawn, scroll, borders) = (self.bounds.borrow(), self.drawn.borrow(), self.scroll.borrow(), self.borders.borrow());
        let layout = |id: u64| {
            let Some(b) = bounds.get(&id).filter(|_| drawn.contains(&id)) else {
                return NodeLayout::default();
            };
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            // As in the DOM, the client size leaves out the borders and the scrollbars.
            let (client_width, (scroll_top, scroll_height, client_height)) = match scroll.get(&id) {
                Some(handle) => (f32::from(handle.viewport().size.width), crate::scroll_events::metrics(handle)),
                None => {
                    let border = borders.get(&id).copied().unwrap_or_default();
                    let client = (b.size - border).max(&Size::default());
                    (f32::from(client.width), (0.0, f32::from(client.height), f32::from(client.height)))
                }
            };
            NodeLayout {
                x: f32::from(b.origin.x),
                y: f32::from(b.origin.y),
                w,
                h,
                scroll_top,
                scroll_height,
                client_width,
                client_height,
                visible: true,
            }
        };
        let mut last = self.last.borrow_mut();
        let last = &mut *last;
        if !last.store.as_ref().is_some_and(|s| s.same(store)) {
            // A store this view has not published to: all of it.
            *last = Published { store: Some(store.clone()), elements: Some(self.elements.clone()), ..Published::default() };
            for &id in self.elements.iter() {
                last.record(id, layout(id));
            }
            store.publish(self.generation, last.layouts.iter().map(|(id, l)| (*id, *l)));
            return;
        }
        // Nodes the store dropped (their batch removed them) are sent in full should they be back.
        let forgotten = store.take_forgotten();
        for id in &forgotten {
            last.layouts.remove(id);
            last.visible.remove(id);
        }
        let same_elements = last.elements.as_ref().is_some_and(|e| Rc::ptr_eq(e, &self.elements));
        let mut changed: Vec<(u64, NodeLayout)> = Vec::new();
        let mut gone: Vec<u64> = Vec::new();
        if same_elements && forgotten.is_empty() {
            // Only what was drawn now or visible before can have moved.
            let candidates = drawn
                .iter()
                .filter(|id| last.layouts.contains_key(id))
                .chain(last.visible.iter().filter(|id| !drawn.contains(id)));
            for &id in candidates {
                let now = layout(id);
                if last.layouts.get(&id) != Some(&now) {
                    changed.push((id, now));
                }
            }
        } else {
            let current: HashSet<u64> = self.elements.iter().copied().collect();
            for &id in self.elements.iter() {
                let now = layout(id);
                if last.layouts.get(&id) != Some(&now) {
                    changed.push((id, now));
                }
            }
            gone.extend(last.layouts.keys().copied().filter(|id| !current.contains(id)));
            last.elements = Some(self.elements.clone());
        }
        for id in &gone {
            last.layouts.remove(id);
            last.visible.remove(id);
        }
        for &(id, l) in &changed {
            last.record(id, l);
        }
        store.publish_delta(self.generation, changed.into_iter(), gone.into_iter());
    }
}
