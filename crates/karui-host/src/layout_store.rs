//! A page's layout as its window last drew it, for the renderer to read synchronously
//! (`karuiLayout`: `getBoundingClientRect`, `offsetWidth`, `scrollTop`, ...).
//!
//! The view publishes every element node after a page's first frame, and after each later frame
//! only the nodes whose layout changed and the ones that are gone ([`LayoutStore::publish_delta`]),
//! stamped with the page's
//! generation (the number of batches `HostCore` had applied when the frame was built). A read on
//! the renderer thread waits for the generation of the page's last commit, so it sees what that
//! commit drew. The timeout is for a window that is not drawing. While a frame is being built the
//! read waits for it, however slow (up to [`FRAME_WAIT`] in all): giving up then would answer with
//! the layout before the commit, and `el.scrollTop = el.scrollHeight` would stop short of the end.
//! Only the renderer ever waits here: the UI thread takes the lock briefly to publish and never
//! blocks on JS. A generation that timed out is not waited for again, so a page blocks at most once
//! per commit while its window does not draw.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub use karui_renderer::NodeLayout;
use karui_renderer::LayoutSource;

/// The most a read waits in all, however slowly the window draws.
pub const FRAME_WAIT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    nodes: HashMap<u64, NodeLayout>,
    /// The newest generation published.
    published: u64,
    /// The newest generation a read gave up waiting for: later reads up to it do not wait again,
    /// so a window that is not drawing costs a page one timeout per commit, not one per read.
    timed_out: u64,
    /// A frame is being built: [`LayoutStore::begin_frame`] was called and its publish is to come.
    drawing: bool,
    /// When the last frame was published.
    last_frame: Option<Instant>,
    /// Nodes [`LayoutStore::forget`] dropped since the view last took them (kept only once a frame
    /// was published, so a page nothing draws does not collect them).
    forgotten: Vec<u64>,
    /// A frame was published: the view keeps a copy of what the store holds.
    tracked: bool,
}

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    drawn: Condvar,
}

/// One page's layout store, shared by its window's view, its `HostCore` page and its renderer.
/// Cloning is cheap (an `Arc`).
#[derive(Clone, Default)]
pub struct LayoutStore(Arc<Inner>);

impl LayoutStore {
    pub fn new() -> LayoutStore {
        LayoutStore::default()
    }

    /// The window starts building a frame; its [`LayoutStore::publish`] ends it.
    pub fn begin_frame(&self) {
        self.0.state.lock().unwrap().drawing = true;
    }

    /// A frame of generation `generation` was laid out: `nodes` replaces what the store held, and
    /// readers waiting for this generation (or an older one) wake. A frame older than the newest
    /// published one leaves the generation where it is.
    pub fn publish(&self, generation: u64, nodes: impl Iterator<Item = (u64, NodeLayout)>) {
        let mut state = self.0.state.lock().unwrap();
        state.nodes.clear();
        state.nodes.extend(nodes);
        state.forgotten.clear();
        state.tracked = true;
        Self::published(state, generation);
        self.0.drawn.notify_all();
    }

    /// A frame of generation `generation` was laid out, and differs from the last one published
    /// only in `changed` (new or moved nodes) and `gone` (nodes it no longer has): every other node
    /// keeps its layout. Readers wake as for [`LayoutStore::publish`], even when both are empty.
    pub fn publish_delta(
        &self,
        generation: u64,
        changed: impl Iterator<Item = (u64, NodeLayout)>,
        gone: impl Iterator<Item = u64>,
    ) {
        let mut state = self.0.state.lock().unwrap();
        for id in gone {
            state.nodes.remove(&id);
        }
        state.nodes.extend(changed);
        state.tracked = true;
        Self::published(state, generation);
        self.0.drawn.notify_all();
    }

    fn published(mut state: std::sync::MutexGuard<'_, State>, generation: u64) {
        state.published = state.published.max(generation);
        state.drawing = false;
        state.last_frame = Some(Instant::now());
    }

    /// The nodes [`LayoutStore::forget`] dropped since the last call: a view that publishes deltas
    /// must send them in full again should they come back.
    pub(crate) fn take_forgotten(&self) -> Vec<u64> {
        std::mem::take(&mut self.0.state.lock().unwrap().forgotten)
    }

    /// Whether `self` and `other` are the same store.
    pub(crate) fn same(&self, other: &LayoutStore) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Marks `generation` as drawn without new layout (a batch that changed nothing: the host
    /// rejected it).
    pub fn advance(&self, generation: u64) {
        let mut state = self.0.state.lock().unwrap();
        state.published = state.published.max(generation);
        drop(state);
        self.0.drawn.notify_all();
    }

    /// Node `id`'s layout once generation `want_generation` is published. When the window draws
    /// nothing for `timeout` (or has not drawn that generation within [`FRAME_WAIT`]) it answers
    /// with what it has (the last frame's layout, or `None`), and so does every later read for that
    /// generation or an older one, at once.
    pub fn read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout> {
        let start = Instant::now();
        let cap = start + FRAME_WAIT.max(timeout);
        let mut state = self.0.state.lock().unwrap();
        while state.published < want_generation && state.timed_out < want_generation {
            // A frame under way is waited for; after an older generation's frame, the next one gets
            // the whole timeout to start.
            let deadline = match state.drawing {
                true => cap,
                false => (state.last_frame.map_or(start, |at| at.max(start)) + timeout).min(cap),
            };
            let now = Instant::now();
            if now >= deadline {
                state.timed_out = want_generation;
                // A frame that outlasted the cap may never finish: later commits do not count on it.
                state.drawing = false;
                break;
            }
            state = self.0.drawn.wait_timeout(state, deadline - now).unwrap().0;
        }
        state.nodes.get(&id).copied()
    }

    /// Node `id` is gone (its batch removed it): reads answer `None` from now on.
    pub fn forget(&self, id: u64) {
        let mut state = self.0.state.lock().unwrap();
        if state.nodes.remove(&id).is_some() && state.tracked {
            state.forgotten.push(id);
        }
    }
}

impl LayoutSource for LayoutStore {
    fn read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout> {
        LayoutStore::read(self, id, want_generation, timeout)
    }
}
