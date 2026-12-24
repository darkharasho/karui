//! State variants: once a frame, before styling, one pass over the tree works out each element's
//! [`NodeState`] (disabled, open, parent open, last child, group focus, peer checked, has-*), and
//! the builder lays the matching variants of its style over the base (see
//! [`ResolvedStyle::decl_for`]). Width and root-attribute variants read the [`PageState`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{App, Focusable as _, Window};
use karui_tree::{BODY, Decl, Node, NodeKind, NodeState, PageState, Props, ROOT, ResolvedStyle, StyleTable, Tree};

use crate::interact::Interact;
use crate::view::Builder;

/// The node whose focus handle has focus, if any.
pub(crate) fn focused_node(interact: &Interact, window: &Window, cx: &App) -> Option<u64> {
    interact
        .focus
        .iter()
        .find(|(_, entry)| entry.handle.is_focused(window))
        .map(|(id, _)| *id)
        .or_else(|| {
            interact
                .inputs
                .iter()
                .find(|(_, input)| input.entity.read(cx).focus_handle(cx).is_focused(window))
                .map(|(id, _)| *id)
        })
}

/// What a subtree holds, for the `has-*` variants of its ancestors.
#[derive(Default, Clone, Copy)]
struct Holds {
    checked: bool,
    disabled: bool,
    focus_visible: bool,
}

struct Pass<'a> {
    tree: &'a Tree,
    styles: &'a mut StyleTable,
    /// The focused node and its ancestors.
    focus_path: HashSet<u64>,
    /// The focused node, when it was focused from the keyboard.
    visible: Option<u64>,
    out: HashMap<u64, NodeState>,
}

/// Every element's state this frame (elements in the default state are left out). `focused` is
/// the focused node; `keyboard` says the last input came from the keyboard (`:focus-visible`).
pub(crate) fn node_states(tree: &Tree, styles: &mut StyleTable, focused: Option<u64>, keyboard: bool) -> HashMap<u64, NodeState> {
    let mut focus_path = HashSet::new();
    let mut at = focused;
    while let Some(id) = at {
        focus_path.insert(id);
        at = tree.parent(id);
    }
    let mut pass = Pass { tree, styles, focus_path, visible: focused.filter(|_| keyboard), out: HashMap::new() };
    for container in [ROOT, BODY] {
        pass.children(container, false, false, false);
    }
    pass.out
}

impl Pass<'_> {
    /// Visits `parent`'s element children. `parent_open`: the parent has `open`; `gfw` / `gfv`:
    /// an ancestor group is focus-within / focus-visible.
    fn children(&mut self, parent: u64, parent_open: bool, gfw: bool, gfv: bool) -> Holds {
        let tree = self.tree;
        let element = |id: u64| match tree.node(id) {
            Some(Node { kind: NodeKind::Element { props, .. }, .. }) => Some(props),
            _ => None,
        };
        let kids = tree.children(parent);
        let last = kids.iter().rev().copied().find(|&c| element(c).is_some());
        let mut holds = Holds::default();
        // The checked state of the nearest previous sibling with class `peer`.
        let mut peer_checked = false;
        for &child in kids {
            let Some(props) = element(child) else { continue };
            let (is_group, is_peer) = match props.class_name.as_deref() {
                Some(c) => {
                    let r = self.styles.resolve(c);
                    (r.is_group, r.is_peer)
                }
                None => (false, false),
            };
            let focused_visible = self.visible == Some(child);
            let sub = self.children(
                child,
                props.open,
                gfw || (is_group && self.focus_path.contains(&child)),
                gfv || (is_group && focused_visible),
            );
            let mut state = NodeState::default();
            state.set(NodeState::DISABLED, props.disabled);
            state.set(NodeState::OPEN, props.open);
            state.set(NodeState::PARENT_OPEN, parent_open);
            state.set(NodeState::LAST, last == Some(child));
            state.set(NodeState::GROUP_FOCUS_WITHIN, gfw);
            state.set(NodeState::GROUP_FOCUS_VISIBLE, gfv);
            state.set(NodeState::PEER_CHECKED, peer_checked);
            state.set(NodeState::HAS_CHECKED, sub.checked);
            state.set(NodeState::HAS_DISABLED, sub.disabled);
            state.set(NodeState::HAS_FOCUS_VISIBLE, sub.focus_visible);
            if state != NodeState::default() {
                self.out.insert(child, state);
            }
            holds.checked |= props.checked || sub.checked;
            holds.disabled |= props.disabled || sub.disabled;
            holds.focus_visible |= focused_visible || sub.focus_visible;
            if is_peer {
                peer_checked = props.checked;
            }
        }
        holds
    }
}

impl Builder<'_, '_> {
    /// Node `id`'s resolved classes and its decl: the base, the state and width variants that
    /// apply now, then the inline style.
    pub(crate) fn styled_decl(&mut self, id: u64, props: &Props) -> (Option<Arc<ResolvedStyle>>, Decl) {
        let resolved = props.class_name.as_deref().map(|c| self.styles.resolve(c));
        let mut decl = match &resolved {
            Some(r) if r.variants.is_empty() => r.base.clone(),
            Some(r) => {
                let node = self.states.get(&id).copied().unwrap_or_default();
                r.decl_for(node, &PageState { width: self.viewport_width, root_attrs: self.tree.root_attrs() })
            }
            None => Decl::default(),
        };
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        (resolved, decl)
    }
}
