//! `<details>` / `<summary>` and `<dialog>`: which of them are open.
//!
//! The state a window shows for each is the last of: the `open` prop changing (React), a write
//! from the page (`el.open = x`, `show()`, `close()`, as the `__open` pseudo-prop), and the user
//! clicking a summary. React DOM does not put `open` back when the prop did not change, and this
//! does not either: a toggle the page ignored stays.
//!
//! A closed `details` draws only its `summary`; a `dialog` is drawn only while open (as a
//! non-modal one: no backdrop, no focus trap, and Escape does not close it). A click on a
//! summary sends `{"type":"toggle","target":detailsId,"open":bool}`; a script write that changes
//! a `details` sends the same (as a browser does); `dialog.close()` of an open dialog sends
//! `{"type":"close","target":dialogId}`.

use std::collections::{HashMap, HashSet};

use gpui::{ClickEvent, Context, Window};
use karui_tree::{Node, NodeKind, Tag, Tree};
use serde_json::json;

use crate::view::{Builder, WindowView};

struct Entry {
    shown: bool,
    /// The `open` prop as last seen.
    prop: bool,
    /// A `details` (else a `dialog`).
    details: bool,
}

/// The open state of every details and dialog.
#[derive(Default)]
pub(crate) struct Disclosures {
    entries: HashMap<u64, Entry>,
    /// Events (JSON) waiting for the frame that draws the new state: the page reads layout in
    /// its handler (`offsetWidth` of a menu's body), and a browser fires `toggle` after layout.
    queued: Vec<String>,
    /// Bumped whenever a summary click or a script write changes what is shown (see
    /// `FrameInputs`). A changed `open` prop is a tree change, so `sync` needs no bump.
    shown_gen: u64,
}

impl Disclosures {
    /// Start of a frame: follows the `open` props of `elements`' details and dialogs (a changed
    /// prop replaces what is shown), forgets the ones that are gone, and returns the shown state
    /// of each.
    pub(crate) fn sync(&mut self, tree: &Tree, elements: &[u64]) -> HashMap<u64, bool> {
        let mut seen = HashSet::new();
        for &id in elements {
            let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(id) else { continue };
            if !matches!(tag, Tag::Details | Tag::Dialog) {
                continue;
            }
            let entry = self.entries.entry(id).or_insert(Entry { shown: props.open, prop: props.open, details: *tag == Tag::Details });
            if entry.prop != props.open {
                entry.prop = props.open;
                entry.shown = props.open;
            }
            seen.insert(id);
        }
        self.entries.retain(|id, _| seen.contains(id));
        self.shown()
    }

    /// The shown state of every details and dialog, as `sync` last returned it plus any change
    /// since (not a tree walk).
    pub(crate) fn shown(&self) -> HashMap<u64, bool> {
        self.entries.iter().map(|(id, e)| (*id, e.shown)).collect()
    }

    /// Changes whenever a shown state changed other than through the tree.
    pub(crate) fn shown_gen(&self) -> u64 {
        self.shown_gen
    }

    /// The events to send once the frame being built is laid out and published.
    pub(crate) fn take_queued(&mut self) -> Vec<String> {
        std::mem::take(&mut self.queued)
    }

    pub(crate) fn is_open(&self, id: u64) -> bool {
        self.entries.get(&id).is_some_and(|e| e.shown)
    }
}

/// `{"type":"toggle","target":id,"open":bool}`.
pub(crate) fn toggle_json(target: u64, open: bool) -> String {
    json!({"type": "toggle", "target": target, "open": open}).to_string()
}

impl Builder<'_, '_> {
    /// The children of `id` that are drawn: all of them, except that a closed `details` keeps
    /// only its `summary`.
    pub(crate) fn drawn_children(&self, id: u64) -> Vec<u64> {
        let tree = self.tree;
        let kids = tree.children(id);
        let closed = matches!(tree.node(id), Some(Node { kind: NodeKind::Element { tag: Tag::Details, .. }, .. }))
            && !self.interact.disclosure.is_open(id);
        if !closed {
            return kids.to_vec();
        }
        kids.iter()
            .copied()
            .filter(|&k| matches!(tree.node(k), Some(Node { kind: NodeKind::Element { tag: Tag::Summary, .. }, .. })))
            .collect()
    }

    /// Whether `dialog` `id` is closed (and so draws nothing).
    pub(crate) fn dialog_closed(&self, tag: &Tag, id: u64) -> bool {
        *tag == Tag::Dialog && !self.interact.disclosure.is_open(id)
    }

    /// A click on a summary opens or closes its details.
    pub(crate) fn summary_listener(&mut self, el: gpui::Stateful<gpui::Div>, id: u64, tag: &Tag, blocked: bool) -> gpui::Stateful<gpui::Div> {
        use gpui::prelude::*;
        if *tag != Tag::Summary || blocked {
            return el;
        }
        let claim = self.shared.toggle.clone();
        el.on_click(self.cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
            // A control inside the summary (a checkbox, a label) takes its own click.
            if claim.claim(None, id) {
                this.summary_click(id, cx);
            }
        }))
    }
}

impl WindowView {
    /// The open state details or dialog `id` shows (`None` for another node).
    pub fn disclosure_open(&self, id: u64) -> Option<bool> {
        self.interact.disclosure.entries.get(&id).map(|e| e.shown)
    }

    fn summary_click(&mut self, summary: u64, cx: &mut Context<Self>) {
        let details = {
            let Ok(core) = self.core.try_borrow() else { return };
            let Some(tree) = core.tree(self.wc) else { return };
            let parent = tree.parent(summary);
            match parent.and_then(|p| tree.node(p)) {
                Some(Node { kind: NodeKind::Element { tag: Tag::Details, .. }, .. }) if !crate::tags::blocked(tree, summary) => parent,
                _ => None,
            }
        };
        let Some(entry) = details.and_then(|id| self.interact.disclosure.entries.get_mut(&id).map(|e| (id, e))) else { return };
        entry.1.shown = !entry.1.shown;
        let event = toggle_json(entry.0, entry.1.shown);
        let entry_id = entry.0;
        self.interact.disclosure.queued.push(event);
        self.interact.disclosure.shown_gen += 1;
        self.pieces.mark_nodes(&[entry_id]);
        cx.notify();
    }

    /// The page wrote `open` of `id` (`close`: by `dialog.close()`). False when `id` has no state
    /// yet (it was made in the batch that wrote it): the caller tries again after the next frame.
    pub(crate) fn set_open(&mut self, id: u64, open: bool, close: bool, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.interact.disclosure.entries.get_mut(&id) else { return false };
        let was = std::mem::replace(&mut entry.shown, open);
        if was != open {
            let event = if entry.details {
                Some(toggle_json(id, open))
            } else {
                close.then(|| crate::events::node_json("close", id))
            };
            self.interact.disclosure.queued.extend(event);
            self.interact.disclosure.shown_gen += 1;
            self.pieces.mark_nodes(&[id]);
            cx.notify();
        }
        true
    }
}
