//! The Tailwind style table: candidate class -> (variant, order, decl), and per-string resolution.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;

use crate::{Decl, TreeError};

/// A variant the GPUI element state drives (`hover:`, `focus:` ...) or a [`VariantKey`] the host
/// works out from the tree, the window and the page.
#[derive(Debug, Clone, PartialEq)]
enum Variant {
    Base,
    Hover,
    GroupHover,
    Focus,
    FocusVisible,
    Active,
    DisabledHover,
    Placeholder,
    State(VariantKey),
}

/// A variant applied from a node's [`NodeState`] and the [`PageState`], not GPUI element state.
#[derive(Debug, Clone, PartialEq)]
pub enum VariantKey {
    /// `disabled:`: the node has the `disabled` prop.
    Disabled,
    /// `[&[open]]:` / `open:`: the node has the `open` prop.
    Open,
    /// `[[open]>&]:`: the node's parent has the `open` prop.
    ParentOpen,
    /// `last:`: the last element child of its parent.
    Last,
    /// `not-last:`.
    NotLast,
    /// `group-focus-within:`: an ancestor `group` is or contains the focused node.
    GroupFocusWithin,
    /// `group-focus-visible:`: an ancestor `group` is focused from the keyboard.
    GroupFocusVisible,
    /// `peer-checked:`: the nearest previous sibling with class `peer` is checked.
    PeerChecked,
    /// `has-[:checked]:`: some descendant is checked.
    HasChecked,
    /// `has-[:disabled]:`: some descendant is disabled.
    HasDisabled,
    /// `has-[:focus-visible]:`: some descendant is focused from the keyboard.
    HasFocusVisible,
    /// `max-[Npx]:`: the window is narrower than N px.
    MaxWidth(f32),
    /// `min-[Npx]:`, `sm:` ... `2xl:`: the window is at least N px wide.
    MinWidth(f32),
    /// `[:root[data-x]_&]:`: the document root has attribute `data-x` (any value).
    RootAttr(Arc<str>),
}

impl VariantKey {
    /// Whether the variant applies to a node in state `node` on a page in state `page`.
    pub fn matches(&self, node: NodeState, page: &PageState) -> bool {
        match self {
            VariantKey::Disabled => node.contains(NodeState::DISABLED),
            VariantKey::Open => node.contains(NodeState::OPEN),
            VariantKey::ParentOpen => node.contains(NodeState::PARENT_OPEN),
            VariantKey::Last => node.contains(NodeState::LAST),
            VariantKey::NotLast => !node.contains(NodeState::LAST),
            VariantKey::GroupFocusWithin => node.contains(NodeState::GROUP_FOCUS_WITHIN),
            VariantKey::GroupFocusVisible => node.contains(NodeState::GROUP_FOCUS_VISIBLE),
            VariantKey::PeerChecked => node.contains(NodeState::PEER_CHECKED),
            VariantKey::HasChecked => node.contains(NodeState::HAS_CHECKED),
            VariantKey::HasDisabled => node.contains(NodeState::HAS_DISABLED),
            VariantKey::HasFocusVisible => node.contains(NodeState::HAS_FOCUS_VISIBLE),
            VariantKey::MaxWidth(px) => page.width < *px,
            VariantKey::MinWidth(px) => page.width >= *px,
            VariantKey::RootAttr(name) => page.root_attrs.contains_key(&**name),
        }
    }
}

impl TryFrom<String> for Variant {
    type Error = String;

    fn try_from(s: String) -> Result<Variant, String> {
        let px = |v: &str| v.parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        Ok(match s.as_str() {
            "base" => Variant::Base,
            "hover" => Variant::Hover,
            "group-hover" => Variant::GroupHover,
            "focus" => Variant::Focus,
            "focus-visible" => Variant::FocusVisible,
            "active" => Variant::Active,
            "disabled-hover" => Variant::DisabledHover,
            "placeholder" => Variant::Placeholder,
            "disabled" => Variant::State(VariantKey::Disabled),
            "open" => Variant::State(VariantKey::Open),
            "parent-open" => Variant::State(VariantKey::ParentOpen),
            "last" => Variant::State(VariantKey::Last),
            "not-last" => Variant::State(VariantKey::NotLast),
            "group-focus-within" => Variant::State(VariantKey::GroupFocusWithin),
            "group-focus-visible" => Variant::State(VariantKey::GroupFocusVisible),
            "peer-checked" => Variant::State(VariantKey::PeerChecked),
            "has-checked" => Variant::State(VariantKey::HasChecked),
            "has-disabled" => Variant::State(VariantKey::HasDisabled),
            "has-focus-visible" => Variant::State(VariantKey::HasFocusVisible),
            other => {
                if let Some(n) = other.strip_prefix("max-w:").and_then(px) {
                    Variant::State(VariantKey::MaxWidth(n))
                } else if let Some(n) = other.strip_prefix("min-w:").and_then(px) {
                    Variant::State(VariantKey::MinWidth(n))
                } else if let Some(name) = other.strip_prefix("root-attr:").filter(|n| n.starts_with("data-")) {
                    Variant::State(VariantKey::RootAttr(Arc::from(name)))
                } else {
                    return Err(format!("unknown variant `{other}`"));
                }
            }
        })
    }
}

impl<'de> Deserialize<'de> for Variant {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Variant, D::Error> {
        Variant::try_from(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// The per-node states [`VariantKey`]s test, as a compact bit set (one frame's, see karui-host's
/// `variants` pass). `NotLast` is `!LAST`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct NodeState(u16);

impl NodeState {
    pub const DISABLED: NodeState = NodeState(1 << 0);
    pub const OPEN: NodeState = NodeState(1 << 1);
    pub const PARENT_OPEN: NodeState = NodeState(1 << 2);
    pub const LAST: NodeState = NodeState(1 << 3);
    pub const GROUP_FOCUS_WITHIN: NodeState = NodeState(1 << 4);
    pub const GROUP_FOCUS_VISIBLE: NodeState = NodeState(1 << 5);
    pub const PEER_CHECKED: NodeState = NodeState(1 << 6);
    pub const HAS_CHECKED: NodeState = NodeState(1 << 7);
    pub const HAS_DISABLED: NodeState = NodeState(1 << 8);
    pub const HAS_FOCUS_VISIBLE: NodeState = NodeState(1 << 9);

    pub fn bits(self) -> u16 {
        self.0
    }

    pub fn contains(self, other: NodeState) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: NodeState) -> NodeState {
        NodeState(self.0 | other.0)
    }

    pub fn set(&mut self, other: NodeState, on: bool) {
        if on { self.0 |= other.0 } else { self.0 &= !other.0 }
    }
}

/// The page-wide inputs of the variants: the window's inner width (CSS px) and the document
/// root's attributes (`rattr` ops).
#[derive(Debug, Clone, Copy)]
pub struct PageState<'a> {
    pub width: f32,
    pub root_attrs: &'a BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct Entry {
    variant: Variant,
    order: u32,
    decl: Decl,
    #[serde(default)]
    group: bool,
    #[serde(default)]
    peer: bool,
}

#[derive(Debug, Deserialize)]
struct TableJson {
    classes: HashMap<String, Entry>,
    #[serde(default)]
    root: Decl,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedStyle {
    pub base: Decl,
    pub hover: Option<Decl>,
    pub group_hover: Option<Decl>,
    pub focus: Option<Decl>,
    pub focus_visible: Option<Decl>,
    pub active: Option<Decl>,
    pub disabled_hover: Option<Decl>,
    pub placeholder: Option<Decl>,
    /// The state and width variants in table order (a run of one key is merged into one entry);
    /// later entries win, as later rules do in CSS.
    pub variants: Vec<(VariantKey, Decl)>,
    pub is_group: bool,
    pub is_peer: bool,
}

impl ResolvedStyle {
    fn slot(&mut self, v: &Variant) -> &mut Decl {
        let opt = match v {
            Variant::Base => return &mut self.base,
            Variant::Hover => &mut self.hover,
            Variant::GroupHover => &mut self.group_hover,
            Variant::Focus => &mut self.focus,
            Variant::FocusVisible => &mut self.focus_visible,
            Variant::Active => &mut self.active,
            Variant::DisabledHover => &mut self.disabled_hover,
            Variant::Placeholder => &mut self.placeholder,
            Variant::State(key) => {
                if self.variants.last().is_none_or(|(k, _)| k != key) {
                    self.variants.push((key.clone(), Decl::default()));
                }
                return &mut self.variants.last_mut().expect("pushed").1;
            }
        };
        opt.get_or_insert_with(Decl::default)
    }

    /// The base decl with every state and width variant that applies laid over it, in order.
    pub fn decl_for(&self, node: NodeState, page: &PageState) -> Decl {
        let mut decl = self.base.clone();
        for (key, d) in &self.variants {
            if key.matches(node, page) {
                decl.merge_from(d);
            }
        }
        decl
    }

    /// The per-node states some variant of this style tests (`PageState` ones excluded).
    pub fn node_states(&self) -> NodeState {
        let mut out = NodeState::default();
        for (key, _) in &self.variants {
            let bit = match key {
                VariantKey::Disabled => NodeState::DISABLED,
                VariantKey::Open => NodeState::OPEN,
                VariantKey::ParentOpen => NodeState::PARENT_OPEN,
                VariantKey::Last | VariantKey::NotLast => NodeState::LAST,
                VariantKey::GroupFocusWithin => NodeState::GROUP_FOCUS_WITHIN,
                VariantKey::GroupFocusVisible => NodeState::GROUP_FOCUS_VISIBLE,
                VariantKey::PeerChecked => NodeState::PEER_CHECKED,
                VariantKey::HasChecked => NodeState::HAS_CHECKED,
                VariantKey::HasDisabled => NodeState::HAS_DISABLED,
                VariantKey::HasFocusVisible => NodeState::HAS_FOCUS_VISIBLE,
                VariantKey::MaxWidth(_) | VariantKey::MinWidth(_) | VariantKey::RootAttr(_) => continue,
            };
            out.set(bit, true);
        }
        out
    }
}

#[derive(Debug)]
pub struct StyleTable {
    classes: HashMap<String, Entry>,
    root: Decl,
    cache: HashMap<String, Arc<ResolvedStyle>>,
    seen_unknown: HashSet<String>,
    new_unknown: Vec<String>,
}

impl StyleTable {
    pub fn from_json(json: &str) -> Result<StyleTable, TreeError> {
        let t: TableJson = serde_json::from_str(json).map_err(|e| TreeError::Table(e.to_string()))?;
        Ok(StyleTable {
            classes: t.classes,
            root: t.root,
            cache: HashMap::new(),
            seen_unknown: HashSet::new(),
            new_unknown: Vec::new(),
        })
    }

    /// Resolves a whole className string, cached per string. Within each variant, decls merge in
    /// ascending `order` (Tailwind's CSS order), not className order. Unknown classes are skipped.
    pub fn resolve(&mut self, class_name: &str) -> Arc<ResolvedStyle> {
        if let Some(hit) = self.cache.get(class_name) {
            return hit.clone();
        }
        let mut found: Vec<&Entry> = Vec::new();
        for class in class_name.split_whitespace() {
            match self.classes.get(class) {
                Some(e) => found.push(e),
                None => {
                    if self.seen_unknown.insert(class.to_owned()) {
                        self.new_unknown.push(class.to_owned());
                    }
                }
            }
        }
        found.sort_by_key(|e| e.order); // stable: ties keep className order
        let mut out = ResolvedStyle::default();
        for e in found {
            out.slot(&e.variant).merge_from(&e.decl);
            out.is_group |= e.group;
            out.is_peer |= e.peer;
        }
        let out = Arc::new(out);
        self.cache.insert(class_name.to_owned(), out.clone());
        out
    }

    /// Classes found unknown since the last call; each unknown class is returned once ever.
    pub fn take_unknown(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new_unknown)
    }

    pub fn root(&self) -> &Decl {
        &self.root
    }
}
