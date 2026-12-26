//! State variants: before styling, one pass over the tree works out each element's
//! [`NodeState`] (disabled, open, parent open, last child, group focus, peer checked, has-*), and
//! the builder lays the matching variants of its style over the base (see
//! `StyleTable::computed`, used by `text_flow`'s `styled_decl`). Width and root-attribute
//! variants read the `PageState`. The pass runs only in frames whose `FrameInputs` changed (the
//! tree, focus, keyboard, the controls' and disclosures' shown state, the window size); other
//! frames reuse its result.

use std::collections::{HashMap, HashSet};

use gpui::{App, Focusable as _, Window};
use karui_tree::{BODY, Node, NodeKind, NodeState, ROOT, StyleTable, Tree};

use crate::interact::Interact;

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

/// The nodes whose state differs between two passes (in either, or only one): what they draw
/// changed, so the pieces that built them render again.
pub(crate) fn state_changes(old: &HashMap<u64, NodeState>, new: &HashMap<u64, NodeState>) -> Vec<u64> {
    new.iter()
        .filter(|(id, s)| old.get(id) != Some(s))
        .map(|(id, _)| *id)
        .chain(old.keys().filter(|id| !new.contains_key(id)).copied())
        .collect()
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
    /// The checked state the view shows for its controls (ahead of the props while the page catches up).
    shown_checked: &'a HashMap<u64, bool>,
    /// The open state the view shows for its details and dialogs (ahead of the `open` prop).
    shown_open: &'a HashMap<u64, bool>,
}

/// Every element's state this frame (elements in the default state are left out). `focused` is
/// the focused node; `keyboard` says the last input came from the keyboard (`:focus-visible`);
/// `shown_checked` overrides the `checked` prop of the controls it has, `shown_open` the `open`
/// prop of the details and dialogs.
pub(crate) fn node_states(
    tree: &Tree,
    styles: &mut StyleTable,
    focused: Option<u64>,
    keyboard: bool,
    shown_checked: &HashMap<u64, bool>,
    shown_open: &HashMap<u64, bool>,
) -> HashMap<u64, NodeState> {
    let mut focus_path = HashSet::new();
    let mut at = focused;
    while let Some(id) = at {
        focus_path.insert(id);
        at = tree.parent(id);
    }
    let mut pass = Pass { tree, styles, focus_path, visible: focused.filter(|_| keyboard), out: HashMap::new(), shown_checked, shown_open };
    for container in [ROOT, BODY] {
        pass.children(container, false, false, false, false);
    }
    pass.out
}

impl Pass<'_> {
    /// Visits `parent`'s element children. `parent_open`: the parent has `open`; `gfw` / `gfv`:
    /// an ancestor group is focus-within / focus-visible.
    /// `fieldset_off`: an ancestor `fieldset` is disabled (so the controls here are too).
    fn children(&mut self, parent: u64, parent_open: bool, gfw: bool, gfv: bool, fieldset_off: bool) -> Holds {
        let tree = self.tree;
        let element = |id: u64| match tree.node(id) {
            Some(Node { kind: NodeKind::Element { props, .. }, .. }) => Some(props),
            _ => None,
        };
        let tag_of = |id: u64| match tree.node(id) {
            Some(Node { kind: NodeKind::Element { tag, .. }, .. }) => Some(tag),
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
            let tag = tag_of(child);
            let checked = self.shown_checked.get(&child).copied().unwrap_or(props.checked);
            // A control in a disabled fieldset is disabled as if it had the prop.
            let disabled = props.disabled || (fieldset_off && tag.is_some_and(crate::tags::is_control));
            let open = self.shown_open.get(&child).copied().unwrap_or(props.open);
            let sub = self.children(
                child,
                open,
                gfw || (is_group && self.focus_path.contains(&child)),
                gfv || (is_group && focused_visible),
                fieldset_off || (props.disabled && tag == Some(&karui_tree::Tag::Fieldset)),
            );
            let mut state = NodeState::default();
            state.set(NodeState::DISABLED, disabled);
            state.set(NodeState::OPEN, open);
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
            holds.checked |= checked || sub.checked;
            holds.disabled |= disabled || sub.disabled;
            holds.focus_visible |= focused_visible || sub.focus_visible;
            if is_peer {
                peer_checked = checked;
            }
        }
        holds
    }
}
