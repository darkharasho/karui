//! z-index stacking. GPUI paints in tree order; CSS paints a positioned box with a z-index
//! (and every `position: fixed` box) in its stacking context's z order, above the in-flow
//! content after it. Such a box is drawn with GPUI's deferred drawing, at a priority that
//! encodes its stacking path: the z-index of each stacking context from the page down, 16 bits a
//! level. A nested context's key extends its parent's, so it sorts just above it, and below a
//! sibling context with a higher z-index.
//!
//! Hit tests follow the paint order (vendored GPUI, `docs/notes/vendor-gpui.md`): a raised box
//! covers (occludes) what is behind it, so the pointer goes to it and not to the page under it,
//! and one nested in another stays under a higher box outside it.
//!
//! A positioned box that is not raised (`position: absolute` with no z-index, or `z-0`) and a
//! positioned icon cover what is behind them too, but not the boxes around them: a badge takes
//! the pointer from the button under it, and the card around both stays hovered.
//!
//! Gaps: negative z-indexes and `z-0` are not raised (they paint in tree order); a raised box
//! loses its ancestors' opacity; a raised box takes the pointer from the boxes around it too
//! (they lose `hover` while it is pointed at, where CSS keeps them hovered); a positioned box
//! with no z-index (an icon aside) is painted and hit under the in-flow content after it, where
//! CSS paints it above. Deeper than four levels, the innermost levels share the fourth.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels,
    Point, Window,
};

/// Where a node is in the stacking contexts: its context's key and how deep that is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stack {
    key: u64,
    depth: u8,
}

const LEVELS: u8 = 4;
const LEVEL_BITS: u32 = 16;

impl Stack {
    /// The stacking context a box with z-index `z` opens inside this one.
    pub(crate) fn child(self, z: i32) -> Stack {
        let level = self.depth.min(LEVELS - 1);
        let shift = LEVEL_BITS * u32::from(LEVELS - 1 - level);
        // +1: a level that is present sorts above one that is not (z 0 above the parent itself).
        let z = u64::from(z.clamp(0, (1 << LEVEL_BITS) - 2) as u32 + 1);
        // The levels above this one (none above the first).
        let mask = u64::MAX.checked_shl(shift + LEVEL_BITS).unwrap_or(0);
        let key = (self.key & mask) | (z << shift);
        Stack { key: key.max(self.key + 1), depth: (self.depth + 1).min(LEVELS) }
    }

    /// The deferred-draw priority of this context's box.
    pub(crate) fn priority(self) -> usize {
        self.key as usize
    }

    /// Just above this context's own box and below any context it opens: for the positioned
    /// icons drawn over a field (z-index auto).
    pub(crate) fn above_flow(self) -> usize {
        self.key as usize + 1
    }
}

/// What [`topmost`] needs to know of one element node built this frame, in paint order.
#[derive(Clone)]
pub(crate) struct HitNode {
    pub(crate) id: u64,
    pub(crate) layer: Layer,
    /// The element around it (`None` for a `position: fixed` box, which its DOM ancestors do not
    /// clip).
    pub(crate) parent: Option<u64>,
    /// Takes the pointer: not `pointer-events: none` and not invisible.
    pub(crate) takes: bool,
    /// Not seen: invisible, or `display: none` (its own or an ancestor's). Tab skips it.
    pub(crate) unseen: bool,
    /// Clips what is inside it (any `overflow` but visible).
    pub(crate) clips: bool,
}

/// When a node is drawn: GPUI paints raised boxes after the whole tree, all of them by priority,
/// one nested in another after its equals. The tree's own nodes are priority 0, not raised.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Layer {
    pub(crate) priority: usize,
    pub(crate) raised: u8,
}

/// One entry of a render's hit list: a node it built, or the place of a cached piece (whose own
/// list, kept from the render that last built it, goes there; see `piece`).
#[derive(Clone)]
pub(crate) enum HitSlot {
    Node(HitNode),
    Piece(u64),
}

/// `slots` with each piece's list in its place, recursively (`piece` gives a piece's list).
pub(crate) fn flatten(slots: &[HitSlot], piece: &dyn Fn(u64) -> Option<Vec<HitSlot>>, out: &mut Vec<HitNode>) {
    for slot in slots {
        match slot {
            HitSlot::Node(node) => out.push(node.clone()),
            HitSlot::Piece(root) => {
                if let Some(inner) = piece(*root) {
                    flatten(&inner, piece, out);
                }
            }
        }
    }
}

/// The node a click at `at` would hit: of those that take the pointer, contain `at` and are not
/// clipped away there, the one drawn last. `bounds` gives a node's bounds if it was drawn.
pub(crate) fn topmost(nodes: &[HitNode], at: Point<Pixels>, bounds: impl Fn(u64) -> Option<Bounds<Pixels>>) -> Option<u64> {
    let contains = |id| bounds(id).is_some_and(|b| b.contains(&at));
    let by_id: std::collections::HashMap<u64, &HitNode> = nodes.iter().map(|n| (n.id, n)).collect();
    let shown = |node: &HitNode| {
        let mut above = node.parent;
        while let Some(parent) = above.and_then(|id| by_id.get(&id)) {
            if parent.clips && !contains(parent.id) {
                return false;
            }
            above = parent.parent;
        }
        true
    };
    nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.takes && contains(n.id) && shown(n))
        .max_by_key(|(order, n)| (n.layer, *order))
        .map(|(_, n)| n.id)
}

/// `child`, drawn after the page at `priority` (see the module docs), clipped as it would be in
/// place (a raised box inside a scroller stays inside it).
pub(crate) fn raise(child: AnyElement, priority: usize) -> AnyElement {
    Raised { child: Some(child), priority, anchored: false }.into_any_element()
}

/// [`raise`] for a box that only covers what is not around it (a positioned icon): the boxes
/// around its place in the tree keep the pointer.
pub(crate) fn raise_in_place(child: AnyElement, priority: usize) -> AnyElement {
    Raised { child: Some(child), priority, anchored: true }.into_any_element()
}

struct Raised {
    child: Option<AnyElement>,
    priority: usize,
    anchored: bool,
}

impl Element for Raised {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.as_mut().expect("laid out once").request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let child = self.child.take().expect("prepainted once");
        let (offset, mask) = (window.element_offset(), window.content_mask());
        window.defer_draw(child, offset, self.priority, Some(mask));
        if self.anchored {
            window.karui_anchor_deferred();
        }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), _: &mut Window, _: &mut App) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_context_sorts_between_parent_and_higher_sibling() {
        let root = Stack::default();
        let bar = root.child(60);
        let menu = bar.child(20);
        let modal = root.child(55);
        let toast = root.child(0);
        assert!(menu.priority() > bar.priority());
        assert!(bar.priority() > modal.priority());
        assert!(modal.priority() > toast.priority());
        assert!(toast.priority() > root.above_flow());
        // A menu inside the modal stays under the bar.
        assert!(modal.child(9999).priority() < bar.priority());
        // A field's icon in the bar is above the bar and under its menu.
        assert!(bar.above_flow() > bar.priority() && bar.above_flow() < menu.priority());
    }

    #[test]
    fn deep_nesting_still_sorts_above_the_parent() {
        let mut s = Stack::default();
        for _ in 0..8 {
            let next = s.child(0);
            assert!(next.priority() > s.priority());
            s = next;
        }
    }
}
