//! Tab and Shift+Tab: which node has focus next. The page reports an unprevented Tab
//! (`__focusNext`); the host, which knows what is drawn, picks the node.

use std::collections::{HashMap, HashSet};

use gpui::{Context, Window};
use karui_tree::{BODY, Node, NodeKind, NodeState, Props, ROOT, Tag, Tree};

use crate::stacking::{HitNode, flatten};
use crate::view::WindowView;

/// Whether Tab can stop at this element, its `tabIndex` aside.
fn focusable(tag: &Tag, props: &Props) -> bool {
    if *tag == Tag::Input && props.input_type.as_deref() == Some("hidden") {
        return false;
    }
    match tag {
        Tag::Input | Tag::Textarea | Tag::Select | Tag::Button | Tag::Summary => true,
        Tag::A => props.href.is_some() || props.tab_index.is_some(),
        _ => props.tab_index.is_some(),
    }
}

/// The elements outside `inert` subtrees, in document order: the page, then the body layer.
fn document_order(tree: &Tree) -> Vec<u64> {
    let mut out = Vec::with_capacity(tree.element_count());
    let mut stack: Vec<u64> =
        tree.children(ROOT).iter().chain(tree.children(BODY)).rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(Node { kind: NodeKind::Element { props, .. }, children, .. }) = tree.node(id) else { continue };
        if !props.inert {
            out.push(id);
            stack.extend(children.iter().rev().copied());
        }
    }
    out
}

fn tab_index(tree: &Tree, id: u64) -> i32 {
    match tree.node(id) {
        Some(Node { kind: NodeKind::Element { props, .. }, .. }) => props.tab_index.unwrap_or(0),
        _ => 0,
    }
}

/// The nodes Tab stops at, in order: positive `tabIndex` ascending (ties in document order), then
/// the rest in document order. Left out: disabled nodes, `inert` subtrees, nodes not in `drawn`
/// and negative `tabIndex`.
pub(crate) fn tab_order(tree: &Tree, states: &HashMap<u64, NodeState>, drawn: &HashSet<u64>) -> Vec<u64> {
    let mut order: Vec<u64> = document_order(tree)
        .into_iter()
        .filter(|id| {
            let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(*id) else { return false };
            focusable(tag, props)
                && props.tab_index.is_none_or(|i| i >= 0)
                && !states.get(id).is_some_and(|s| s.contains(NodeState::DISABLED))
                && drawn.contains(id)
        })
        .collect();
    // Stable, so ties stay in document order; 0 sorts last.
    order.sort_by_key(|id| match tab_index(tree, *id) {
        0 => i32::MAX,
        i => i - 1,
    });
    order
}

/// The node `direction` (1 or -1) from `current` in `order`, wrapping. From a node Tab does not
/// stop at, the nearest one that way in the document; from nothing, the first (or last).
fn neighbour(tree: &Tree, order: &[u64], current: Option<u64>, direction: i8) -> Option<u64> {
    let forward = direction > 0;
    let end = if forward { order.first() } else { order.last() }.copied();
    let Some(current) = current else { return end };
    if let Some(at) = order.iter().position(|&id| id == current) {
        let step = if forward { 1 } else { order.len() - 1 };
        return Some(order[(at + step) % order.len()]);
    }
    let document = document_order(tree);
    let Some(at) = document.iter().position(|&id| id == current) else { return end };
    let (before, after) = document.split_at(at);
    let stop = |id: &u64| tab_index(tree, *id) == 0 && order.contains(id);
    let near = if forward { after.iter().copied().find(stop) } else { before.iter().rev().copied().find(stop) };
    near.or(end)
}

impl WindowView {
    /// Moves focus along the Tab order and scrolls the node into view. False while the last
    /// frame is older than the tree (what the handler of this Tab mounted is not drawn yet).
    pub(crate) fn focus_next(&mut self, direction: i8, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let current = self.focused(window, cx);
        let next = {
            let core = self.core.borrow();
            let Some(tree) = core.tree(self.wc) else { return true };
            if self.frame_cache.inputs.is_none_or(|i| i.tree_generation != tree.generation()) {
                return false;
            }
            let mut hits: Vec<HitNode> = Vec::new();
            flatten(&self.hits, &|root| self.pieces.hits(root), &mut hits);
            let mut drawn = self.drawn.borrow().clone();
            for hit in hits.iter().filter(|h| h.unseen) {
                drawn.remove(&hit.id);
            }
            let order = tab_order(tree, &self.frame_cache.states, &drawn);
            neighbour(tree, &order, current, direction)
        };
        if let Some(id) = next
            && let Some(handle) = self.handle_for(id, window, cx)
        {
            window.focus(&handle, cx);
            self.scroll_to_show(id, true, cx);
            cx.notify();
        }
        true
    }
}
