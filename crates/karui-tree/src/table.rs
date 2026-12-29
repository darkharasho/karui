//! The Tailwind style table: candidate class -> (variant, order, decl), and per-string resolution.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;

use crate::{Background, Decl, Keyframe, Rgba, TreeError};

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

/// The look of the scrollbars the host draws: the stylesheet's `::-webkit-scrollbar` rules.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollbarStyle {
    pub width: f32,
    pub height: f32,
    pub thumb: Decl,
    /// The clear space around the thumb (its transparent border in CSS).
    pub thumb_inset: f32,
}

impl Default for ScrollbarStyle {
    fn default() -> ScrollbarStyle {
        let grey = Rgba([128.0 / 255.0; 4]);
        let thumb = Decl { background: Some(Background::Color(grey.into())), radius: Some(999.0), ..Decl::default() };
        ScrollbarStyle { width: 10.0, height: 10.0, thumb, thumb_inset: 3.0 }
    }
}

/// The table's `scrollbar`: what a rule leaves out is the default's (a narrow bar's default inset
/// is smaller, to keep a thumb).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScrollbarJson {
    width: Option<f32>,
    height: Option<f32>,
    thumb: Option<ThumbJson>,
    thumb_inset: Option<f32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ThumbJson {
    background: Option<Background>,
    border_radius: Option<f32>,
}

impl From<ScrollbarJson> for ScrollbarStyle {
    fn from(json: ScrollbarJson) -> ScrollbarStyle {
        let default = ScrollbarStyle::default();
        let width = json.width.unwrap_or(default.width);
        let height = json.height.unwrap_or(default.height);
        let mut thumb = default.thumb;
        if let Some(t) = json.thumb {
            thumb.background = t.background.or(thumb.background);
            thumb.radius = t.border_radius.or(thumb.radius);
        }
        // At least 4 px of thumb, where the bar has them.
        let fitting = ((width.min(height) - 4.0) / 2.0).clamp(0.0, default.thumb_inset);
        ScrollbarStyle { width, height, thumb, thumb_inset: json.thumb_inset.unwrap_or(fitting) }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TableJson {
    classes: HashMap<String, Entry>,
    #[serde(default)]
    root: Decl,
    /// The stylesheet's `:focus-visible` rule (base layer: under every class).
    #[serde(default)]
    focus_visible: Decl,
    #[serde(default)]
    keyframes: HashMap<String, Vec<Keyframe>>,
    #[serde(default)]
    scrollbar: ScrollbarJson,
}

/// The variants GPUI's element state drives, in [`ResolvedStyle::state_entries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateSlot {
    Hover,
    GroupHover,
    Focus,
    FocusVisible,
    Active,
    DisabledHover,
    Placeholder,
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
    /// The table order of each `variants` entry (of its last class).
    variant_orders: Vec<u32>,
    /// Each GPUI-state class, in table order: which slot, its order and decl.
    state_entries: Vec<(StateSlot, u32, Decl)>,
}

/// A class string's style for one node state and page state (see [`StyleTable::computed`]): the
/// decl with the matching state and width variants laid over the base, and the refinements of
/// the GPUI-driven states. A state refinement leaves out what a matching variant that sorts after
/// it sets, as the later CSS rule wins (`hover:bg-raised has-[:checked]:bg-ember/[0.07]` keeps the
/// tint on hover).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComputedStyle {
    pub resolved: Arc<ResolvedStyle>,
    pub decl: Decl,
    pub hover: Option<Decl>,
    pub group_hover: Option<Decl>,
    pub focus: Option<Decl>,
    /// The class's `focus:` and `focus-visible:` styles over the stylesheet's `:focus-visible`
    /// rule (minus what this node's classes set: a utility beats the base layer). GPUI applies it
    /// after `focus`.
    pub focus_visible: Option<Decl>,
    pub active: Option<Decl>,
    pub disabled_hover: Option<Decl>,
    pub placeholder: Option<Decl>,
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
                    self.variant_orders.push(0);
                }
                return &mut self.variants.last_mut().expect("pushed").1;
            }
        };
        opt.get_or_insert_with(Decl::default)
    }

    /// Records entry `e` (classes arrive in table order).
    fn add(&mut self, e: &Entry) {
        self.slot(&e.variant).merge_from(&e.decl);
        let slot = match &e.variant {
            Variant::Base => return,
            Variant::State(_) => {
                *self.variant_orders.last_mut().expect("slot pushed it") = e.order;
                return;
            }
            Variant::Hover => StateSlot::Hover,
            Variant::GroupHover => StateSlot::GroupHover,
            Variant::Focus => StateSlot::Focus,
            Variant::FocusVisible => StateSlot::FocusVisible,
            Variant::Active => StateSlot::Active,
            Variant::DisabledHover => StateSlot::DisabledHover,
            Variant::Placeholder => StateSlot::Placeholder,
        };
        self.state_entries.push((slot, e.order, e.decl.clone()));
    }

    /// Which `variants` apply, one bit each (`None` past 64 variants).
    fn match_mask(&self, node: NodeState, page: &PageState) -> Option<u64> {
        if self.variants.len() > 64 {
            return None;
        }
        let mut mask = 0u64;
        for (i, (key, _)) in self.variants.iter().enumerate() {
            if key.matches(node, page) {
                mask |= 1 << i;
            }
        }
        Some(mask)
    }

    /// `start` with the entries of `slots` laid over it in table order, each field cleared again
    /// by a matching state variant (`matching[i]` for `variants[i]`) that sorts after the entry
    /// that set it.
    fn state_decl(&self, slots: &[StateSlot], matching: &[bool], start: Option<Decl>) -> Option<Decl> {
        let mut out = start;
        let mut variants = self.variant_orders.iter().enumerate().filter(|(i, _)| matching[*i]).peekable();
        for (slot, order, decl) in &self.state_entries {
            if !slots.contains(slot) {
                continue;
            }
            while let Some((i, _)) = variants.next_if(|(_, o)| **o < *order) {
                if let Some(d) = out.as_mut() {
                    d.clear_set_in(&self.variants[i].1);
                }
            }
            out.get_or_insert_with(Decl::default).merge_from(decl);
        }
        if let Some(d) = out.as_mut() {
            for (i, _) in variants {
                d.clear_set_in(&self.variants[i].1);
            }
        }
        out.filter(|d| !d.is_empty())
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

/// One class string's cache entry: its resolved classes and its computed styles by which of its
/// variants match (a bit each; this covers node states, window width and root attributes).
#[derive(Debug)]
struct Cached {
    resolved: Arc<ResolvedStyle>,
    computed: HashMap<u64, Arc<ComputedStyle>>,
}

#[derive(Debug)]
pub struct StyleTable {
    classes: HashMap<String, Entry>,
    root: Decl,
    focus_visible: Decl,
    keyframes: HashMap<String, Vec<Keyframe>>,
    scrollbar: ScrollbarStyle,
    cache: HashMap<String, Cached>,
    seen_unknown: HashSet<String>,
    new_unknown: Vec<String>,
    /// Every width a `max-w:` or `min-w:` variant tests, sorted and deduplicated.
    breakpoints: Vec<f32>,
}

impl StyleTable {
    pub fn from_json(json: &str) -> Result<StyleTable, TreeError> {
        let t: TableJson = serde_json::from_str(json).map_err(|e| TreeError::Table(e.to_string()))?;
        let mut breakpoints: Vec<f32> = t
            .classes
            .values()
            .filter_map(|e| match e.variant {
                Variant::State(VariantKey::MaxWidth(px) | VariantKey::MinWidth(px)) => Some(px),
                _ => None,
            })
            .collect();
        breakpoints.sort_by(f32::total_cmp);
        breakpoints.dedup();
        Ok(StyleTable {
            breakpoints,
            classes: t.classes,
            root: t.root,
            focus_visible: t.focus_visible,
            keyframes: t.keyframes,
            scrollbar: t.scrollbar.into(),
            cache: HashMap::new(),
            seen_unknown: HashSet::new(),
            new_unknown: Vec::new(),
        })
    }

    /// Resolves a whole className string, cached per string. Within each variant, decls merge in
    /// ascending `order` (Tailwind's CSS order), not className order. Unknown classes are skipped.
    pub fn resolve(&mut self, class_name: &str) -> Arc<ResolvedStyle> {
        if let Some(hit) = self.cache.get(class_name) {
            return hit.resolved.clone();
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
            out.add(e);
            out.is_group |= e.group;
            out.is_peer |= e.peer;
        }
        let out = Arc::new(out);
        self.cache.insert(class_name.to_owned(), Cached { resolved: out.clone(), computed: HashMap::new() });
        out
    }

    /// The style of a node with classes `class_name` (`""` for none) in state `node` on a page in
    /// state `page`. Cached per class string and per set of matching variants, so a node drawn
    /// again in the same states costs a lookup; a resize or root-attribute change that flips a
    /// variant computes (and caches) the other set.
    pub fn computed(&mut self, class_name: &str, node: NodeState, page: &PageState) -> Arc<ComputedStyle> {
        let resolved = self.resolve(class_name);
        let Some(mask) = resolved.match_mask(node, page) else {
            return Arc::new(self.compute(resolved, node, page));
        };
        if let Some(hit) = self.cache.get(class_name).and_then(|c| c.computed.get(&mask)) {
            return hit.clone();
        }
        let out = Arc::new(self.compute(resolved, node, page));
        if let Some(c) = self.cache.get_mut(class_name) {
            c.computed.insert(mask, out.clone());
        }
        out
    }

    fn compute(&self, resolved: Arc<ResolvedStyle>, node: NodeState, page: &PageState) -> ComputedStyle {
        let r = &*resolved;
        let matching: Vec<bool> = r.variants.iter().map(|(key, _)| key.matches(node, page)).collect();
        let decl = if r.variants.is_empty() { r.base.clone() } else { r.decl_for(node, page) };
        let has = |slot: StateSlot| r.state_entries.iter().any(|(s, ..)| *s == slot);
        let state = |slots: &[StateSlot]| {
            if slots.iter().any(|s| has(*s)) { r.state_decl(slots, &matching, None) } else { None }
        };
        // The stylesheet's rule is in the base layer: every class that applies beats it.
        let page_rule = (!self.focus_visible.is_empty()).then(|| {
            let mut d = self.focus_visible.clone();
            d.clear_set_in(&decl);
            d
        });
        let focus_visible = if has(StateSlot::Focus) || has(StateSlot::FocusVisible) {
            r.state_decl(&[StateSlot::Focus, StateSlot::FocusVisible], &matching, page_rule)
        } else {
            page_rule.filter(|d| !d.is_empty())
        };
        ComputedStyle {
            hover: state(&[StateSlot::Hover]),
            group_hover: state(&[StateSlot::GroupHover]),
            focus: state(&[StateSlot::Focus]),
            focus_visible,
            active: state(&[StateSlot::Active]),
            disabled_hover: state(&[StateSlot::DisabledHover]),
            placeholder: state(&[StateSlot::Placeholder]),
            decl,
            resolved,
        }
    }

    /// Classes found unknown since the last call; each unknown class is returned once ever.
    pub fn take_unknown(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new_unknown)
    }

    /// The frames of `@keyframes name`, sorted by `at`.
    pub fn keyframes(&self, name: &str) -> Option<&[Keyframe]> {
        self.keyframes.get(name).map(Vec::as_slice)
    }

    /// Which band between the table's width breakpoints `width` falls in: every `max-w:` and
    /// `min-w:` variant matches the same way at two widths with the same band, so a resize that
    /// keeps it restyles nothing.
    pub fn width_band(&self, width: f32) -> usize {
        self.breakpoints.partition_point(|bp| width >= *bp)
    }

    pub fn root(&self) -> &Decl {
        &self.root
    }

    /// The scrollbars' style (the default without `::-webkit-scrollbar` rules).
    pub fn scrollbar(&self) -> &ScrollbarStyle {
        &self.scrollbar
    }
}
