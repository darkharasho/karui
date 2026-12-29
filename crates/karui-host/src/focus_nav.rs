//! Tab and Shift+Tab: which node has focus next. The page reports an unprevented Tab
//! (`__focusNext`); the host, which knows what is drawn, picks the node.

use std::collections::{HashMap, HashSet};

use gpui::{Context, Pixels, Window, point, px};
use karui_tree::{BODY, Node, NodeKind, NodeState, Props, ROOT, Tag, Tree};

use crate::controls::radio_key;
use crate::stacking::{HitNode, flatten};
use crate::view::WindowView;

/// Whether `id` is the first `<summary>` of a `<details>`: the one a browser focuses.
fn first_summary(tree: &Tree, id: u64) -> bool {
    let tag = |id: u64| match tree.node(id) {
        Some(Node { kind: NodeKind::Element { tag, .. }, .. }) => Some(tag),
        _ => None,
    };
    tree.parent(id).is_some_and(|details| {
        tag(details) == Some(&Tag::Details) && tree.children(details).iter().find(|&&c| tag(c) == Some(&Tag::Summary)) == Some(&id)
    })
}

/// Whether Tab can stop at element `id`, its `tabIndex` aside.
fn focusable(tree: &Tree, id: u64, tag: &Tag, props: &Props) -> bool {
    if *tag == Tag::Input && props.input_type.as_deref() == Some("hidden") {
        return false;
    }
    match tag {
        Tag::Input | Tag::Textarea | Tag::Select | Tag::Button => true,
        Tag::Summary => props.tab_index.is_some() || first_summary(tree, id),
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
            focusable(tree, *id, tag, props)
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

/// Leaves one stop of each named radio group in `order`: `current` when it is in the group, else
/// the checked radio, else the first one going `direction`. From a radio that is no stop itself,
/// its group has none.
fn collapse_radio_groups(tree: &Tree, order: &mut Vec<u64>, shown_checked: &HashMap<u64, bool>, current: Option<u64>, direction: i8) {
    let rank = |id: u64| {
        let prop = || matches!(tree.node(id), Some(Node { kind: NodeKind::Element { props, .. }, .. }) if props.checked);
        match current == Some(id) {
            true => 2,
            false => u8::from(shown_checked.get(&id).copied().unwrap_or_else(prop)),
        }
    };
    let mut members = order.clone();
    if direction < 0 {
        members.reverse();
    }
    let mut stops: HashMap<(Option<u64>, &str), u64> = HashMap::new();
    for id in members {
        if let Some(group) = radio_key(tree, id) {
            let stop = stops.entry(group).or_insert(id);
            if rank(id) > rank(*stop) {
                *stop = id;
            }
        }
    }
    let left = current.filter(|id| !order.contains(id)).and_then(|id| radio_key(tree, id));
    order.retain(|&id| radio_key(tree, id).is_none_or(|group| Some(group) != left && stops[&group] == id));
}

/// How far a scroll container moves along one axis to show a node at `start`, `size` long, in a
/// port at `port`, `port_size` long (Chromium's `CenterIfNeeded`): not at all when the node shows
/// whole or fills the port, to the closest edge when part of it shows, else to the middle.
fn reveal(start: f32, size: f32, port: f32, port_size: f32) -> f32 {
    let (end, port_end) = (start + size, port + port_size);
    // Layout snaps to device pixels; a half pixel is not "outside".
    let whole = start >= port - 0.5 && end <= port_end + 0.5;
    let fills = start <= port + 0.5 && end >= port_end - 0.5;
    if whole || fills {
        0.0
    } else if end.min(port_end) <= start.max(port) {
        start + size / 2.0 - (port + port_size / 2.0)
    } else if (end > port_end && size < port_size) || (end < port_end && size > port_size) {
        end - port_end
    } else {
        start - port
    }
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
    // Back past the first of the `tabIndex` 0 nodes come the positive ones, the highest last.
    let positive = || order.iter().rev().copied().find(|&id| !forward && tab_index(tree, id) > 0);
    near.or_else(positive).or(end)
}

impl WindowView {
    /// Scrolls the containers around `id`, innermost first, as a browser does for a node that
    /// takes focus (see [`reveal`]). Each one's port is its box inside the borders and the scrollbars.
    fn scroll_to_focused(&mut self, id: u64) {
        let Some(mut target) = self.bounds_of(id) else { return };
        let core = self.core.clone();
        let Ok(core) = core.try_borrow() else { return };
        let Some(tree) = core.tree(self.wc) else { return };
        let scroll = self.scroll.borrow();
        let mut moved = Vec::new();
        let mut at = tree.parent(id);
        while let Some(parent) = at {
            if let Some(handle) = scroll.get(&parent) {
                let mut port = handle.bounds();
                port.size = port.size - handle.gutters();
                if let Some(border) = self.interact.scroll_borders.get(&parent) {
                    port.origin += point(border.left, border.top);
                    port.size.width -= border.left + border.right;
                    port.size.height -= border.top + border.bottom;
                }
                let (offset, max) = (handle.offset(), handle.max_offset());
                let along = |offset: Pixels, max: Pixels, delta: f32| px((-f32::from(offset) + delta).clamp(0.0, f32::from(max)));
                let x = reveal(target.origin.x.into(), target.size.width.into(), port.origin.x.into(), port.size.width.into());
                let y = reveal(target.origin.y.into(), target.size.height.into(), port.origin.y.into(), port.size.height.into());
                let new = point(-along(offset.x, max.x, x), -along(offset.y, max.y, y));
                if new != offset {
                    handle.set_offset(new);
                    moved.push(parent);
                    target.origin += new - offset;
                }
                // The containers further out bring in what shows of it here.
                if target.intersects(&port) {
                    target = target.intersect(&port);
                }
            }
            at = tree.parent(parent);
        }
        drop(scroll);
        drop(core);
        self.pieces.mark_nodes(&moved);
    }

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
            let mut order = tab_order(tree, &self.frame_cache.states, &drawn);
            collapse_radio_groups(tree, &mut order, &self.shown_checked(), current, direction);
            neighbour(tree, &order, current, direction)
        };
        if let Some(id) = next
            && let Some(handle) = self.handle_for(id, window, cx)
        {
            window.focus(&handle, cx);
            self.scroll_to_focused(id);
            cx.notify();
        }
        true
    }
}
