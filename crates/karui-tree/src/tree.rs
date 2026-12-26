//! The node tree and atomic batch application (spec §5.3).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{EventMask, Op, Props, TreeError, Vars, parse_css_color};

/// Container ids: the window root and the body layer.
pub const ROOT: u64 = 0;
pub const BODY: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag {
    Div,
    Span,
    P,
    H1,
    H2,
    H3,
    Header,
    Main,
    Section,
    Ul,
    Li,
    Label,
    Button,
    Input,
    Img,
    Svg,
    Path,
    Rect,
    Circle,
    Dialog,
    H4,
    H5,
    H6,
    Ol,
    A,
    Form,
    Aside,
    Fieldset,
    Legend,
    Output,
    Pre,
    Code,
    Textarea,
    Select,
    Option,
    Details,
    Summary,
    /// `karui-markdown`: a Markdown document (its `source` prop), drawn by the host.
    Markdown,
    Unknown(String),
}

impl Tag {
    pub fn parse(s: &str) -> Tag {
        match s {
            "div" => Tag::Div,
            "span" => Tag::Span,
            "p" => Tag::P,
            "h1" => Tag::H1,
            "h2" => Tag::H2,
            "h3" => Tag::H3,
            "header" => Tag::Header,
            "main" => Tag::Main,
            "section" => Tag::Section,
            "ul" => Tag::Ul,
            "li" => Tag::Li,
            "label" => Tag::Label,
            "button" => Tag::Button,
            "input" => Tag::Input,
            "img" => Tag::Img,
            "svg" => Tag::Svg,
            "path" => Tag::Path,
            "rect" => Tag::Rect,
            "circle" => Tag::Circle,
            "dialog" => Tag::Dialog,
            "h4" => Tag::H4,
            "h5" => Tag::H5,
            "h6" => Tag::H6,
            "ol" => Tag::Ol,
            "a" => Tag::A,
            "form" => Tag::Form,
            "aside" => Tag::Aside,
            "fieldset" => Tag::Fieldset,
            "legend" => Tag::Legend,
            "output" => Tag::Output,
            "pre" => Tag::Pre,
            "code" => Tag::Code,
            "textarea" => Tag::Textarea,
            "select" => Tag::Select,
            "option" => Tag::Option,
            "details" => Tag::Details,
            "summary" => Tag::Summary,
            "karui-markdown" => Tag::Markdown,
            other => Tag::Unknown(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Element { tag: Tag, props: Props },
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<u64>,
    pub children: Vec<u64>,
}

/// What a batch asked of the view, besides the tree edits themselves.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Applied {
    /// From the `__focus` / `__blur` / `__select` pseudo-props (never stored); the last one wins.
    pub focus: Option<u64>,
    pub blur: Option<u64>,
    pub select: Option<u64>,
    /// From `__restoreValue`: the page wants input `id` to show this value again (a controlled
    /// input whose handler kept the old value).
    pub restore: Vec<(u64, String)>,
    /// From `__answer` (the number of an `input` event), in batch order, as (id, number, value):
    /// what the page made of the text the event carried. The value is the op's `__restoreValue`
    /// (the page kept the old one), else its `value`.
    pub answers: Vec<(u64, u64, String)>,
    /// From `__restoreChecked`: the page wants checkbox or radio `id` to show this state again.
    pub restore_checked: Vec<(u64, bool)>,
    /// From `__scrollTop` (CSS px), in batch order.
    pub scroll_top: Vec<(u64, f32)>,
    /// From `__scrollIntoView`, in batch order.
    pub scroll_into_view: Vec<u64>,
    /// From `__open` (`el.open = x`, `show()`, `close()`), in batch order, as (id, open, close):
    /// a `<details>` or `<dialog>` shows this state; `close` is set by `dialog.close()`, which
    /// also dispatches a `close` event. Never stored in the props: the `open` prop is React's.
    pub open: Vec<(u64, bool, bool)>,
    /// From `__refocus`: a prevented `mousedown` asks to put focus back on this node (`0`: on no
    /// node, i.e. blur). The last one wins.
    pub refocus: Option<u64>,
    /// From `__focusNext` (an unprevented Tab): focus moves this way in the Tab order, `1` forward
    /// or `-1` back. The last one wins.
    pub focus_next: Option<i8>,
    /// Every node id freed by the batch (whole subtrees, parents first).
    pub removed: Vec<u64>,
    /// Every node the batch changed that is still there, sorted: props or text set, children
    /// added, removed or moved (so the parents of inserted and removed nodes), a new parent (a
    /// moved node), or new. The view repaints what draws these.
    pub touched: Vec<u64>,
    /// The page-wide inputs the batch changed, which every node may read.
    pub cascade: Cascade,
    /// `v` ops whose value is not a colour the styles can use, as (name, value): the styles keep
    /// their fallback, and the host warns.
    pub bad_vars: Vec<(String, String)>,
}

/// Page-wide inputs a batch changed (see [`Applied::cascade`]): any node may draw differently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cascade(u8);

impl Cascade {
    /// The CSS variables (`v` ops).
    pub const VARS: Cascade = Cascade(1 << 0);
    /// The document root's attributes (`rattr` ops).
    pub const ROOT_ATTRS: Cascade = Cascade(1 << 1);
    /// The page-wide listeners (`l` ops).
    pub const LISTENERS: Cascade = Cascade(1 << 2);

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, other: Cascade) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Cascade) {
        self.0 |= other.0;
    }
}

impl std::ops::BitOr for Cascade {
    type Output = Cascade;

    fn bitor(self, other: Cascade) -> Cascade {
        Cascade(self.0 | other.0)
    }
}

/// Generations come from one counter for every tree, so two trees (a page and the page that
/// replaced it) never share one.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// How many reachable elements have each [`EventMask`] bit, and how many there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    bits: [u32; 32],
    elements: usize,
}

impl Counts {
    fn add(&mut self, events: EventMask, sign: i32) {
        let raw = events.bits();
        for (bit, count) in self.bits.iter_mut().enumerate() {
            if raw & (1 << bit) != 0 {
                *count = count.checked_add_signed(sign).expect("event counts stay in step with the tree");
            }
        }
    }

    fn mask(&self) -> EventMask {
        let mut raw = 0u32;
        for (bit, count) in self.bits.iter().enumerate() {
            if *count > 0 {
                raw |= 1 << bit;
            }
        }
        EventMask::from_bits(raw)
    }
}

#[derive(Debug)]
pub struct Tree {
    nodes: HashMap<u64, Node>,
    /// The page-wide listener mask (`l` ops): event types that `document` and `window` listen
    /// for, which the host sends for any node, whatever its own handlers.
    listeners: EventMask,
    /// The document root's attributes (`rattr` ops), for `[:root[data-x]_&]:` variants.
    root_attrs: BTreeMap<String, String>,
    /// The document root's CSS variables that hold a colour (`v` ops), for the styles' var and
    /// mix colours. Shared with each frame's styling.
    vars: Arc<Vars>,
    /// Bumped by every batch that changed something (see [`Tree::generation`]).
    generation: u64,
    /// The reachable elements' event bits and count, kept as the tree changes.
    counts: Counts,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

/// Before-images of every node a batch touched (`None` = did not exist), to undo a failed batch.
type Journal = HashMap<u64, Option<Node>>;

fn container() -> Node {
    Node {
        kind: NodeKind::Element { tag: Tag::Div, props: Props::default() },
        parent: None,
        children: Vec::new(),
    }
}

impl Tree {
    pub fn new() -> Tree {
        let mut nodes = HashMap::new();
        nodes.insert(ROOT, container());
        nodes.insert(BODY, container());
        Tree {
            nodes,
            listeners: EventMask::default(),
            root_attrs: BTreeMap::new(),
            vars: Arc::default(),
            generation: next_generation(),
            counts: Counts::default(),
        }
    }

    /// Changes whenever a batch changes the tree (nodes, props, listeners, root attributes or
    /// variables), and only then: an empty or failed batch leaves it. Unique across trees.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The page listeners plus the events of every element reachable from the containers: the
    /// event types the host must send at all. Kept as the tree changes, so reading it is cheap.
    pub fn mask_union(&self) -> EventMask {
        self.counts.mask().union(self.listeners)
    }

    /// How many elements are reachable from the containers (the containers excluded).
    pub fn element_count(&self) -> usize {
        self.counts.elements
    }

    /// Whether `id` hangs from a container (or is one).
    fn reachable(&self, id: u64) -> bool {
        let mut at = id;
        loop {
            if at == ROOT || at == BODY {
                return true;
            }
            match self.nodes.get(&at).and_then(|n| n.parent) {
                Some(parent) => at = parent,
                None => return false,
            }
        }
    }

    /// Adds (`sign` 1) or takes away (-1) the elements of `id`'s subtree from the counts.
    fn count_subtree(&mut self, id: u64, sign: i32) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(Node { kind: NodeKind::Element { props, .. }, children, .. }) = self.nodes.get(&n) {
                self.counts.add(props.events, sign);
                self.counts.elements = self.counts.elements.checked_add_signed(sign as isize).expect("element count in step");
                stack.extend(children.iter().copied());
            }
        }
    }

    /// The events the page listens for on `document` and `window`.
    pub fn listeners(&self) -> EventMask {
        self.listeners
    }

    /// The document root's attributes, by name.
    pub fn root_attrs(&self) -> &BTreeMap<String, String> {
        &self.root_attrs
    }

    /// The page's CSS variables that hold a colour, by name. A variable set to something that
    /// is not a colour (see [`parse_css_color`]) is not in the map: styles use their fallback.
    pub fn vars(&self) -> &Arc<Vars> {
        &self.vars
    }

    pub fn node(&self, id: u64) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub fn children(&self, id: u64) -> &[u64] {
        self.nodes.get(&id).map_or(&[], |n| n.children.as_slice())
    }

    pub fn parent(&self, id: u64) -> Option<u64> {
        self.nodes.get(&id).and_then(|n| n.parent)
    }

    /// Elements with `tag` reachable from the containers (the containers themselves excluded).
    pub fn count_reachable(&self, tag: Tag) -> usize {
        let mut count = 0;
        let mut stack: Vec<u64> = vec![ROOT, BODY];
        while let Some(id) = stack.pop() {
            let Some(n) = self.nodes.get(&id) else { continue };
            if id > BODY && matches!(&n.kind, NodeKind::Element { tag: t, .. } if *t == tag) {
                count += 1;
            }
            stack.extend(n.children.iter().copied());
        }
        count
    }

    /// The first reachable element whose `data-bench` is `name` (what the bench scripts drive).
    pub fn find_bench(&self, name: &str) -> Option<u64> {
        let mut stack: Vec<u64> = vec![BODY, ROOT];
        while let Some(id) = stack.pop() {
            let Some(n) = self.nodes.get(&id) else { continue };
            if let NodeKind::Element { props, .. } = &n.kind
                && props.bench.as_deref() == Some(name)
            {
                return Some(id);
            }
            stack.extend(n.children.iter().rev().copied());
        }
        None
    }

    /// Applies a batch atomically: on `Err` the tree is exactly as it was before the call.
    pub fn apply(&mut self, ops: Vec<Op>) -> Result<Applied, TreeError> {
        let mut journal = Journal::new();
        let mut applied = Applied::default();
        let listeners = self.listeners;
        let mut root_attrs = None;
        let vars = self.vars.clone();
        let counts = self.counts;
        for (index, op) in ops.into_iter().enumerate() {
            if matches!(op, Op::RootAttr { .. }) && root_attrs.is_none() {
                root_attrs = Some(self.root_attrs.clone());
            }
            if let Err(e) = self.apply_op(index, op, &mut journal, &mut applied) {
                self.listeners = listeners;
                self.vars = vars;
                self.counts = counts;
                if let Some(attrs) = root_attrs {
                    self.root_attrs = attrs;
                }
                for (id, before) in journal {
                    match before {
                        Some(n) => {
                            self.nodes.insert(id, n);
                        }
                        None => {
                            self.nodes.remove(&id);
                        }
                    }
                }
                return Err(e);
            }
        }
        if self.listeners != listeners {
            applied.cascade.insert(Cascade::LISTENERS);
        }
        if !Arc::ptr_eq(&self.vars, &vars) {
            applied.cascade.insert(Cascade::VARS);
        }
        if root_attrs.is_some_and(|before| before != self.root_attrs) {
            applied.cascade.insert(Cascade::ROOT_ATTRS);
        }
        applied.touched = journal.keys().copied().filter(|id| self.nodes.contains_key(id)).collect();
        applied.touched.sort_unstable();
        let changed = !journal.is_empty() || !applied.cascade.is_empty();
        if changed {
            self.generation = next_generation();
        }
        Ok(applied)
    }

    fn touch(&self, id: u64, journal: &mut Journal) {
        journal.entry(id).or_insert_with(|| self.nodes.get(&id).cloned());
    }

    fn invalid(index: usize, reason: impl Into<String>) -> TreeError {
        TreeError::Invalid { index, reason: reason.into() }
    }

    fn require(&self, index: usize, id: u64) -> Result<&Node, TreeError> {
        self.nodes.get(&id).ok_or(TreeError::UnknownNode { index, id })
    }

    fn require_parent(&self, index: usize, id: u64) -> Result<(), TreeError> {
        match self.require(index, id)?.kind {
            NodeKind::Element { .. } => Ok(()),
            NodeKind::Text(_) => Err(Self::invalid(index, format!("text node {id} cannot have children"))),
        }
    }

    fn create(&mut self, index: usize, id: u64, kind: NodeKind, journal: &mut Journal) -> Result<(), TreeError> {
        if self.nodes.contains_key(&id) {
            return Err(TreeError::DuplicateId { index, id });
        }
        self.touch(id, journal);
        self.nodes.insert(id, Node { kind, parent: None, children: Vec::new() });
        Ok(())
    }

    /// Takes `child` out of its current parent's children, if it has one.
    fn detach(&mut self, child: u64, journal: &mut Journal) {
        let Some(p) = self.nodes.get(&child).and_then(|n| n.parent) else { return };
        if self.reachable(p) {
            self.count_subtree(child, -1);
        }
        self.touch(p, journal);
        self.touch(child, journal);
        if let Some(pn) = self.nodes.get_mut(&p) {
            pn.children.retain(|&c| c != child);
        }
        if let Some(n) = self.nodes.get_mut(&child) {
            n.parent = None;
        }
    }

    /// Frees `id` and its whole subtree (the node must already be detached).
    fn free_subtree(&mut self, id: u64, journal: &mut Journal, applied: &mut Applied) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            self.touch(n, journal);
            if let Some(node) = self.nodes.remove(&n) {
                applied.removed.push(n);
                // Reverse so children pop in order (parents first, siblings left to right).
                stack.extend(node.children.iter().rev().copied());
            }
        }
    }

    fn check_attachable(&self, index: usize, parent: u64, child: u64) -> Result<(), TreeError> {
        self.require_parent(index, parent)?;
        self.require(index, child)?;
        if child == ROOT || child == BODY {
            return Err(Self::invalid(index, format!("container {child} cannot be a child")));
        }
        // Reject a cycle: `parent` must not be `child` or inside child's subtree.
        let mut cur = Some(parent);
        while let Some(id) = cur {
            if id == child {
                return Err(Self::invalid(index, format!("cannot attach node {child} inside itself")));
            }
            cur = self.nodes.get(&id).and_then(|n| n.parent);
        }
        Ok(())
    }

    fn apply_op(&mut self, index: usize, op: Op, journal: &mut Journal, applied: &mut Applied) -> Result<(), TreeError> {
        match op {
            Op::Create { id, tag, props } => {
                let mut p = Props::default();
                p.try_merge(&props, &[]).map_err(|e| Self::invalid(index, e))?;
                self.create(index, id, NodeKind::Element { tag: Tag::parse(&tag), props: p }, journal)?;
                Self::pull_pseudo(id, &props, applied);
            }
            Op::Text { id, text } => self.create(index, id, NodeKind::Text(text), journal)?,
            Op::SetProps { id, set, unset } => {
                let NodeKind::Element { props, .. } = &self.require(index, id)?.kind else {
                    return Err(Self::invalid(index, format!("node {id} is a text node and has no props")));
                };
                let mut merged = props.clone();
                merged.try_merge(&set, &unset).map_err(|e| Self::invalid(index, e))?;
                let before = props.events;
                if merged.events != before && self.reachable(id) {
                    self.counts.add(before, -1);
                    self.counts.add(merged.events, 1);
                }
                self.touch(id, journal);
                if let Some(Node { kind: NodeKind::Element { props, .. }, .. }) = self.nodes.get_mut(&id) {
                    *props = merged;
                }
                Self::pull_pseudo(id, &set, applied);
            }
            Op::SetText { id, text } => {
                if !matches!(self.require(index, id)?.kind, NodeKind::Text(_)) {
                    return Err(Self::invalid(index, format!("node {id} is not a text node")));
                }
                self.touch(id, journal);
                if let Some(Node { kind: NodeKind::Text(t), .. }) = self.nodes.get_mut(&id) {
                    *t = text;
                }
            }
            Op::Append { parent, child } => {
                self.check_attachable(index, parent, child)?;
                self.detach(child, journal);
                self.touch(parent, journal);
                self.touch(child, journal);
                self.nodes.get_mut(&parent).expect("checked").children.push(child);
                self.nodes.get_mut(&child).expect("checked").parent = Some(parent);
                if self.reachable(parent) {
                    self.count_subtree(child, 1);
                }
            }
            Op::Insert { parent, child, before } => {
                self.check_attachable(index, parent, child)?;
                if before == child {
                    return Err(Self::invalid(index, format!("cannot insert node {child} before itself")));
                }
                if self.require(index, before)?.parent != Some(parent) {
                    return Err(Self::invalid(index, format!("node {before} is not a child of {parent}")));
                }
                self.detach(child, journal);
                self.touch(parent, journal);
                self.touch(child, journal);
                let p = self.nodes.get_mut(&parent).expect("checked");
                let at = p.children.iter().position(|&c| c == before).expect("before is a child");
                p.children.insert(at, child);
                self.nodes.get_mut(&child).expect("checked").parent = Some(parent);
                if self.reachable(parent) {
                    self.count_subtree(child, 1);
                }
            }
            Op::Remove { parent, child } => {
                self.require_parent(index, parent)?;
                if self.require(index, child)?.parent != Some(parent) {
                    return Err(Self::invalid(index, format!("node {child} is not a child of {parent}")));
                }
                self.detach(child, journal);
                self.free_subtree(child, journal, applied);
            }
            Op::Listen { event, on } => {
                // A type the host has no event for is accepted and ignored.
                if let Some(mask) = EventMask::for_event(&event) {
                    if on { self.listeners.insert(mask) } else { self.listeners.remove(mask) }
                }
            }
            Op::RootAttr { name, value } => match value {
                Some(v) => {
                    self.root_attrs.insert(name, v);
                }
                None => {
                    self.root_attrs.remove(&name);
                }
            },
            Op::Var { name, value } => {
                let colour = value.as_deref().and_then(parse_css_color);
                if let (Some(v), None) = (&value, colour) {
                    applied.bad_vars.push((name.clone(), v.clone()));
                }
                if self.vars.get(&name) != colour.as_ref() {
                    let vars = Arc::make_mut(&mut self.vars);
                    match colour {
                        Some(c) => {
                            vars.insert(name, c);
                        }
                        None => {
                            vars.remove(&name);
                        }
                    }
                }
            }
            Op::Clear { container } => {
                self.require_parent(index, container)?;
                let kids = self.nodes[&container].children.clone();
                if self.reachable(container) {
                    for &k in &kids {
                        self.count_subtree(k, -1);
                    }
                }
                self.touch(container, journal);
                self.nodes.get_mut(&container).expect("checked").children.clear();
                for k in kids {
                    self.touch(k, journal);
                    if let Some(n) = self.nodes.get_mut(&k) {
                        n.parent = None;
                    }
                    self.free_subtree(k, journal, applied);
                }
            }
        }
        Ok(())
    }

    fn pull_pseudo(id: u64, set: &serde_json::Map<String, serde_json::Value>, applied: &mut Applied) {
        let on = |k: &str| set.get(k).and_then(serde_json::Value::as_bool) == Some(true);
        if on("__focus") {
            applied.focus = Some(id);
        }
        if on("__blur") {
            applied.blur = Some(id);
        }
        if on("__select") {
            applied.select = Some(id);
        }
        if let Some(seq) = set.get("__answer").and_then(serde_json::Value::as_u64) {
            if let Some(value) = set.get("__restoreValue").or(set.get("value")).and_then(crate::props::text_of) {
                applied.answers.push((id, seq, value));
            }
        } else if let Some(value) = set.get("__restoreValue").and_then(serde_json::Value::as_str) {
            applied.restore.push((id, value.to_owned()));
        }
        if let Some(checked) = set.get("__restoreChecked").and_then(serde_json::Value::as_bool) {
            applied.restore_checked.push((id, checked));
        }
        if let Some(top) = set.get("__scrollTop").and_then(serde_json::Value::as_f64) {
            applied.scroll_top.push((id, top as f32));
        }
        if let Some(id) = set.get("__refocus").and_then(serde_json::Value::as_u64) {
            // One focus target survives a commit, so the last request wins (it is where the page
            // finally wants focus); restores above are per node, so each is kept.
            applied.refocus = Some(id);
        }
        if let Some(direction) = set.get("__focusNext").and_then(serde_json::Value::as_i64) {
            applied.focus_next = Some(if direction < 0 { -1 } else { 1 });
        }
        if on("__scrollIntoView") {
            applied.scroll_into_view.push(id);
        }
        if let Some(open) = set.get("__open").and_then(serde_json::Value::as_bool) {
            applied.open.push((id, open, on("__close")));
        }
    }
}
