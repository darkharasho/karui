//! A page's layout as its window last drew it, for the renderer to read synchronously
//! (`karuiLayout`: `getBoundingClientRect`, `offsetWidth`, `scrollTop`, ...).
//!
//! The view publishes every element node after each frame's prepaint, stamped with the page's
//! generation (the number of batches `HostCore` had applied when the frame was built). A read on
//! the renderer thread waits for the generation of the page's last commit, so it sees what that
//! commit drew, but never longer than its timeout. Only the renderer ever waits here: the UI thread
//! takes the lock briefly to publish and never blocks on JS. A generation that timed out is not
//! waited for again, so a page blocks at most once per commit while its window does not draw.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub use karui_renderer::NodeLayout;
use karui_renderer::LayoutSource;

#[derive(Default)]
struct State {
    nodes: HashMap<u64, NodeLayout>,
    /// The newest generation published.
    published: u64,
    /// The newest generation a read gave up waiting for: later reads up to it do not wait again,
    /// so a window that is not drawing costs a page one timeout per commit, not one per read.
    timed_out: u64,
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

    /// A frame of generation `generation` was laid out: `nodes` replaces what the store held, and
    /// readers waiting for this generation (or an older one) wake. A frame older than the newest
    /// published one leaves the generation where it is.
    pub fn publish(&self, generation: u64, nodes: impl Iterator<Item = (u64, NodeLayout)>) {
        let mut state = self.0.state.lock().unwrap();
        state.nodes.clear();
        state.nodes.extend(nodes);
        state.published = state.published.max(generation);
        drop(state);
        self.0.drawn.notify_all();
    }

    /// Marks `generation` as drawn without new layout (a batch that changed nothing: the host
    /// rejected it).
    pub fn advance(&self, generation: u64) {
        let mut state = self.0.state.lock().unwrap();
        state.published = state.published.max(generation);
        drop(state);
        self.0.drawn.notify_all();
    }

    /// Node `id`'s layout once generation `want_generation` is published. After `timeout` it
    /// answers with what it has (the last frame's layout, or `None`), and so does every later read
    /// for that generation or an older one, at once.
    pub fn read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout> {
        let deadline = Instant::now() + timeout;
        let mut state = self.0.state.lock().unwrap();
        while state.published < want_generation && state.timed_out < want_generation {
            let now = Instant::now();
            if now >= deadline {
                state.timed_out = want_generation;
                break;
            }
            state = self.0.drawn.wait_timeout(state, deadline - now).unwrap().0;
        }
        state.nodes.get(&id).copied()
    }

    /// Node `id` is gone (its batch removed it): reads answer `None` from now on.
    pub fn forget(&self, id: u64) {
        self.0.state.lock().unwrap().nodes.remove(&id);
    }
}

impl LayoutSource for LayoutStore {
    fn read(&self, id: u64, want_generation: u64, timeout: Duration) -> Option<NodeLayout> {
        LayoutStore::read(self, id, want_generation, timeout)
    }
}
