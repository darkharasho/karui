use crate::{
    AbsoluteLength, App, Bounds, DefiniteLength, Edges, GridTemplate, Length, PathHash, Pixels,
    Point, ScrollbarMode, Scrollbars, Size, Style, Window, point, size,
    util::{
        ceil_to_device_pixel, round_half_toward_zero, round_stroke_to_device_pixel,
        round_to_device_pixel,
    },
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use slotmap::{DefaultKey, KeyData, SecondaryMap};
use smallvec::SmallVec;
use std::{any::Any, fmt::Debug, ops::Range};
use taffy::{
    TaffyTree, TraversePartialTree as _,
    geometry::{Point as TaffyPoint, Rect as TaffyRect, Size as TaffySize},
    prelude::{max_content, min_content},
    style::AvailableSpace as TaffyAvailableSpace,
    tree::NodeId,
};

#[cfg(feature = "stacker")]
type StackSafe<T> = stacksafe::StackSafe<T>;
#[cfg(not(feature = "stacker"))]
type StackSafe<T> = T;

type NodeContext = StackSafe<Box<dyn Measure>>;

/// Lets a node hold any [`KeyedMeasure`] in a single allocation.
trait Measure: Any {
    /// `final_layout` is false when Taffy is only probing the node's size.
    fn measure(
        &mut self,
        known_dimensions: Size<Option<Pixels>>,
        available_space: Size<AvailableSpace>,
        final_layout: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels>;
}

/// Replaces `previous` in place when it already holds a `KeyedMeasure<K, F>`, returning
/// whether `reuse` said its cached sizes still apply. Returns `Err((key, measure))` when
/// the node held a measure of a different type and needs a fresh allocation.
///
/// Unlike the rest of a layout request, this reads the node's context, which with the
/// `stacker` feature may only be done from a stack-safe function.
#[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
fn replace_measure_in_place<K, F>(
    previous: &mut NodeContext,
    mut key: K,
    reuse: fn(&mut K, &mut K) -> bool,
    measure: F,
) -> Result<bool, (K, F)>
where
    K: 'static,
    F: FnMut(
            &K,
            Size<Option<Pixels>>,
            Size<AvailableSpace>,
            bool,
            &mut Window,
            &mut App,
        ) -> Size<Pixels>
        + 'static,
{
    let previous: &mut Box<dyn Measure> = previous;
    let Some(previous) = (&mut **previous as &mut dyn Any).downcast_mut::<KeyedMeasure<K, F>>()
    else {
        return Err((key, measure));
    };
    let reused = reuse(&mut key, &mut previous.key);
    previous.key = key;
    previous.measure = measure;
    Ok(reused)
}

fn box_measure<K, F>(key: K, measure: F) -> NodeContext
where
    K: 'static,
    F: FnMut(
            &K,
            Size<Option<Pixels>>,
            Size<AvailableSpace>,
            bool,
            &mut Window,
            &mut App,
        ) -> Size<Pixels>
        + 'static,
{
    let measure: Box<dyn Measure> = Box::new(KeyedMeasure { key, measure });
    #[cfg(feature = "stacker")]
    let measure = StackSafe::new(measure);
    measure
}

/// A measure function and the key describing what its measured size depends on.
struct KeyedMeasure<K, F> {
    key: K,
    measure: F,
}

impl<K, F> Measure for KeyedMeasure<K, F>
where
    K: 'static,
    F: FnMut(
            &K,
            Size<Option<Pixels>>,
            Size<AvailableSpace>,
            bool,
            &mut Window,
            &mut App,
        ) -> Size<Pixels>
        + 'static,
{
    fn measure(
        &mut self,
        known_dimensions: Size<Option<Pixels>>,
        available_space: Size<AvailableSpace>,
        final_layout: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        (self.measure)(
            &self.key,
            known_dimensions,
            available_space,
            final_layout,
            window,
            cx,
        )
    }
}

pub struct TaffyLayoutEngine {
    taffy: TaffyTree,
    /// Kept outside of Taffy, whose context map hashes every access and marks a node dirty
    /// whenever its context is replaced.
    contexts: SecondaryMap<DefaultKey, NodeContext>,
    /// Keeps layout nodes alive from one frame to the next, so Taffy's layout cache can
    /// skip subtrees whose styles and children didn't change.
    cache: LayoutCache,
    absolute_layout_bounds: FxHashMap<LayoutId, Bounds<Pixels>>,
    /// Unrounded absolute border-box top-left per-node coordinate in device pixels.
    absolute_outer_origins: FxHashMap<LayoutId, Point<f32>>,
    computed_layouts: FxHashSet<LayoutId>,
    layout_bounds_scratch_space: Vec<LayoutId>,
    /// KarUI (M3 Task 12b): the nodes requested this frame whose bounds are snapped relative to
    /// their parent's snapped origin (`snap_to_parent`), and, memoised per frame, whether a
    /// parent has such a child (then all its children are).
    snap_to_parent: FxHashSet<LayoutId>,
    snaps_children: FxHashMap<LayoutId, bool>,
    /// KarUI: how many passes over a tree were made (tests).
    #[cfg(any(test, feature = "test-support"))]
    passes: usize,
}

/// Layout nodes requested by elements under one element ID path, in request order.
///
/// Elements without IDs are distinguished only by their order within the nearest ancestor
/// with one. Which node a request reuses only affects how much of Taffy's cache survives:
/// a reused node's style, children and measure function are always brought up to date.
#[derive(Default)]
struct LayoutScope {
    /// How many of `nodes` were requested this frame.
    requested: usize,
    nodes: SmallVec<[NodeId; 4]>,
}

struct CachedNode {
    /// What the node's Taffy style was converted from, compared before converting again.
    style: LayoutStyle,
    /// The last frame the node was requested in.
    frame: u64,
    /// Whether `stretch_auto_size_to_fill` changed the Taffy style since it was converted.
    stretched: bool,
}

#[derive(Default)]
struct LayoutCache {
    scopes: FxHashMap<PathHash, LayoutScope>,
    nodes: SecondaryMap<DefaultKey, CachedNode>,
    /// Nodes no element requested last frame, detached from the tree. A request that
    /// misses reuses one before allocating, and those still unused at the end of this
    /// frame are removed.
    free_nodes: Vec<NodeId>,
    frame: u64,
    /// Scale factor Taffy's cached device-pixel styles and measurements were computed at.
    scale_factor: Option<f32>,
    /// KarUI: the nodes with an `Auto` scrollbar.
    auto_gutters: FxHashMap<LayoutId, AutoGutters>,
}

/// KarUI: which of a node's `Auto` scrollbars take space now.
#[derive(Default)]
struct AutoGutters {
    on: Point<bool>,
    /// The node's `space` when they settled.
    space: (TaffySize<f32>, TaffyRect<f32>),
    /// `on` when the node got a new style, which starts without gutters.
    before: Point<bool>,
    /// `on` in the last frame, if the node was in it.
    last: Option<Point<bool>>,
}

fn node_key(id: NodeId) -> DefaultKey {
    KeyData::from_ffi(id.into()).into()
}

const EXPECT_MESSAGE: &str = "we should avoid taffy layout errors by construction if possible";

impl TaffyLayoutEngine {
    pub fn new() -> Self {
        let mut taffy = TaffyTree::new();
        taffy.disable_rounding();
        TaffyLayoutEngine {
            taffy,
            contexts: SecondaryMap::new(),
            cache: LayoutCache::default(),
            absolute_layout_bounds: FxHashMap::default(),
            absolute_outer_origins: FxHashMap::default(),
            computed_layouts: FxHashSet::default(),
            layout_bounds_scratch_space: Vec::new(),
            snap_to_parent: FxHashSet::default(),
            snaps_children: FxHashMap::default(),
            #[cfg(any(test, feature = "test-support"))]
            passes: 0,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pass_count(&self) -> usize {
        self.passes
    }

    /// KarUI: the space `id`'s scrollbars take (see `Style::scrollbars`).
    pub(crate) fn gutters(&self, id: LayoutId) -> Size<Pixels> {
        let Some(node) = self.cache.nodes.get(node_key(id.0)) else {
            return Size::default();
        };
        let on = self.cache.auto_gutters.get(&id).map(|auto| auto.on);
        node.style
            .gutters(on.unwrap_or_default())
            .map(|gutter| Pixels(gutter / node.style.scale_factor))
    }

    /// KarUI: the width of `id`'s borders in this frame's layout.
    pub(crate) fn borders(&self, id: LayoutId, scale_factor: f32) -> Edges<Pixels> {
        let border = self.taffy.layout(id.0).expect(EXPECT_MESSAGE).border;
        Edges {
            top: Pixels(border.top / scale_factor),
            right: Pixels(border.right / scale_factor),
            bottom: Pixels(border.bottom / scale_factor),
            left: Pixels(border.left / scale_factor),
        }
    }

    /// Drops every layout node kept from earlier frames, so the next frame builds its
    /// tree from scratch.
    pub(crate) fn clear_layout_cache(&mut self) {
        self.taffy.clear();
        self.contexts.clear();
        self.cache = LayoutCache::default();
        self.absolute_layout_bounds.clear();
        self.absolute_outer_origins.clear();
        self.computed_layouts.clear();
        self.snap_to_parent.clear();
        self.snaps_children.clear();
    }

    /// Clears the layout cache when the window's scale factor changes. Taffy stores styles
    /// and measured leaf sizes in device pixels, so none of the cached layouts apply at a
    /// different scale factor.
    pub(crate) fn clear_if_scale_factor_changed(&mut self, scale_factor: f32) {
        if self
            .cache
            .scale_factor
            .is_some_and(|previous| previous != scale_factor)
        {
            self.clear_layout_cache();
        }
        self.cache.scale_factor = Some(scale_factor);
    }

    #[cfg(test)]
    pub(crate) fn node_count(&self) -> usize {
        self.taffy.total_node_count()
    }

    /// Ends the frame: nodes that weren't requested during it are evicted.
    pub fn clear(&mut self) {
        self.cache
            .evict_unrequested(&mut self.taffy, &mut self.contexts);
        self.absolute_layout_bounds.clear();
        self.absolute_outer_origins.clear();
        self.computed_layouts.clear();
        self.snap_to_parent.clear();
        self.snaps_children.clear();
    }

    /// KarUI (M3 Task 12b): snaps `id`'s bounds, and those of its siblings, relative to their
    /// parent's snapped origin for the rest of this frame, instead of in the layout root's
    /// coordinates. Their snapped sizes and their places relative to the parent then don't
    /// change when the parent moves by a fraction of a device pixel. See `layout_bounds`.
    pub(crate) fn snap_to_parent(&mut self, id: LayoutId) {
        self.snap_to_parent.insert(id);
    }

    pub fn request_layout(
        &mut self,
        scope: PathHash,
        style: &Style,
        rem_size: Pixels,
        scale_factor: f32,
        children: &[LayoutId],
    ) -> LayoutId {
        let id = self.acquire_node(scope, style, rem_size, scale_factor, children);
        if self.contexts.remove(node_key(id)).is_some() {
            self.taffy.mark_dirty(id).expect(EXPECT_MESSAGE);
        }
        id.into()
    }

    /// See [`Window::request_keyed_measure`].
    pub(crate) fn request_keyed_measure<K, F>(
        &mut self,
        scope: PathHash,
        style: &Style,
        rem_size: Pixels,
        scale_factor: f32,
        key: K,
        reuse: fn(&mut K, &mut K) -> bool,
        measure: F,
    ) -> LayoutId
    where
        K: 'static,
        F: FnMut(
                &K,
                Size<Option<Pixels>>,
                Size<AvailableSpace>,
                bool,
                &mut Window,
                &mut App,
            ) -> Size<Pixels>
            + 'static,
    {
        let id = self.acquire_node(scope, style, rem_size, scale_factor, &[]);
        let key_id = node_key(id);
        // A measure that measures the same as the node's previous one keeps the sizes
        // Taffy cached from it; any other must invalidate them. Updating a same-type
        // context in place avoids allocating and freeing a Box on steady-state frames.
        let reused = if let Some(previous) = self.contexts.get_mut(key_id) {
            match replace_measure_in_place(previous, key, reuse, measure) {
                Ok(reused) => reused,
                Err((key, measure)) => {
                    *previous = box_measure(key, measure);
                    false
                }
            }
        } else {
            self.contexts.insert(key_id, box_measure(key, measure));
            false
        };
        if !reused {
            self.taffy.mark_dirty(id).expect(EXPECT_MESSAGE);
        }
        id.into()
    }

    fn acquire_node(
        &mut self,
        scope: PathHash,
        style: &Style,
        rem_size: Pixels,
        scale_factor: f32,
        children: &[LayoutId],
    ) -> NodeId {
        // This is safe because LayoutId is repr(transparent) to taffy::tree::NodeId.
        let children = LayoutId::to_taffy_slice(children);
        let taffy = &mut self.taffy;
        let cache = &mut self.cache;

        let frame = cache.frame;
        let scope = cache.scopes.entry(scope).or_default();
        let ordinal = scope.requested;
        scope.requested += 1;
        let id = if let Some(&id) = scope.nodes.get(ordinal) {
            let node = &mut cache.nodes[node_key(id)];
            debug_assert_ne!(
                node.frame, frame,
                "layout node requested twice in one frame"
            );
            if node.stretched || !node.style.matches(style, rem_size, scale_factor) {
                node.style = LayoutStyle::new(style, rem_size, scale_factor);
                node.stretched = false;
                let taffy_style = node.style.to_taffy();
                track_gutters(&mut cache.auto_gutters, id, &node.style);
                if taffy.style(id).expect(EXPECT_MESSAGE) != &taffy_style {
                    taffy.set_style(id, taffy_style).expect(EXPECT_MESSAGE);
                }
            }
            if !taffy.child_ids(id).eq(children.iter().copied()) {
                taffy.set_children(id, children).expect(EXPECT_MESSAGE);
            }
            id
        } else {
            let style = LayoutStyle::new(style, rem_size, scale_factor);
            let taffy_style = style.to_taffy();
            let id = if let Some(id) = cache.free_nodes.pop() {
                taffy.set_style(id, taffy_style).expect(EXPECT_MESSAGE);
                let node = &mut cache.nodes[node_key(id)];
                node.style = style;
                node.stretched = false;
                id
            } else {
                let id = taffy.new_leaf(taffy_style).expect(EXPECT_MESSAGE);
                let node = CachedNode {
                    style,
                    frame,
                    stretched: false,
                };
                cache.nodes.insert(node_key(id), node);
                id
            };
            track_gutters(
                &mut cache.auto_gutters,
                id,
                &cache.nodes[node_key(id)].style,
            );
            if !children.is_empty() {
                // Unlike `new_with_children`, this detaches children from their previous parents.
                taffy.set_children(id, children).expect(EXPECT_MESSAGE);
            }
            scope.nodes.push(id);
            id
        };

        cache.nodes[node_key(id)].frame = frame;
        id
    }

    /// Treats any `auto` dimension of the given node's style as filling `size`.
    ///
    /// This is applied to window roots before layout so they behave like the
    /// root element on the web, which stretches to fill the initial containing
    /// block (the viewport) unless given an explicit size. Explicitly styled
    /// dimensions are preserved.
    pub fn stretch_auto_size_to_fill(
        &mut self,
        id: LayoutId,
        size: Size<Pixels>,
        scale_factor: f32,
    ) {
        let style = self.taffy.style(id.0).expect(EXPECT_MESSAGE);
        let stretch_width = style.size.width.is_auto();
        let stretch_height = style.size.height.is_auto();
        if !stretch_width && !stretch_height {
            return;
        }
        // The next request for this node must restore its style, unless it is stretched
        // again; it may not be a root by then.
        if let Some(node) = self.cache.nodes.get_mut(node_key(id.0)) {
            node.stretched = true;
        }
        let mut style = style.clone();
        if stretch_width {
            style.size.width =
                taffy::style::Dimension::length(round_to_device_pixel(size.width.0, scale_factor));
        }
        if stretch_height {
            style.size.height =
                taffy::style::Dimension::length(round_to_device_pixel(size.height.0, scale_factor));
        }
        self.taffy.set_style(id.0, style).expect(EXPECT_MESSAGE);
    }

    // Used to understand performance
    #[allow(dead_code)]
    fn count_all_children(&self, parent: LayoutId) -> anyhow::Result<u32> {
        let mut count = 0;

        for child in self.taffy.children(parent.0)? {
            // Count this child.
            count += 1;

            // Count all of this child's children.
            count += self.count_all_children(LayoutId(child))?
        }

        Ok(count)
    }

    // Used to understand performance
    #[allow(dead_code)]
    fn max_depth(&self, depth: u32, parent: LayoutId) -> anyhow::Result<u32> {
        println!(
            "{parent:?} at depth {depth} has {} children",
            self.taffy.child_count(parent.0)
        );

        let mut max_child_depth = 0;

        for child in self.taffy.children(parent.0)? {
            max_child_depth = std::cmp::max(max_child_depth, self.max_depth(0, LayoutId(child))?);
        }

        Ok(depth + 1 + max_child_depth)
    }

    // Used to understand performance
    #[allow(dead_code)]
    fn get_edges(&self, parent: LayoutId) -> anyhow::Result<Vec<(LayoutId, LayoutId)>> {
        let mut edges = Vec::new();

        for child in self.taffy.children(parent.0)? {
            edges.push((parent, LayoutId(child)));

            edges.extend(self.get_edges(LayoutId(child))?);
        }

        Ok(edges)
    }

    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub fn compute_layout(
        &mut self,
        id: LayoutId,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Leaving this here until we have a better instrumentation approach.
        // println!("Laying out {} children", self.count_all_children(id)?);
        // println!("Max layout depth: {}", self.max_depth(0, id)?);

        // Output the edges (branches) of the tree in Mermaid format for visualization.
        // println!("Edges:");
        // for (a, b) in self.get_edges(id)? {
        //     println!("N{} --> N{}", u64::from(a), u64::from(b));
        // }
        //

        // A node computed as a root may still be attached to a parent from an earlier
        // frame that no element requested in this one. Its layout must not be relative to
        // that parent.
        let cache = &self.cache;
        if let Some(parent) = self.taffy.parent(id.0)
            && cache
                .nodes
                .get(node_key(parent))
                .is_none_or(|node| node.frame != cache.frame)
        {
            self.taffy.remove_child(parent, id.0).expect(EXPECT_MESSAGE);
        }

        if !self.computed_layouts.insert(id) {
            let stack = &mut self.layout_bounds_scratch_space;
            stack.push(id);
            while let Some(id) = stack.pop() {
                self.absolute_layout_bounds.remove(&id);
                self.absolute_outer_origins.remove(&id);
                self.snaps_children.remove(&id);
                stack.extend(
                    self.taffy
                        .children(id.into())
                        .expect(EXPECT_MESSAGE)
                        .into_iter()
                        .map(LayoutId::from),
                );
            }
        }

        self.run_taffy(id, available_space, false, window, cx);
    }

    /// KarUI: lays out `id`'s subtree as if it were a root in `available_space` and returns its
    /// size, leaving this frame's bounds as they were computed (they are cached for the frame
    /// before this pass runs). The subtree's Taffy layouts now hold this
    /// pass, so the node and its ancestors are marked dirty and the next frame lays them out in
    /// place again.
    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub(crate) fn measure_subtree(
        &mut self,
        id: LayoutId,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        let scale_factor = window.scale_factor();
        // Every node's frame bounds are cached first: what prepaints later (a deferred draw in
        // the subtree) reads them, not this pass.
        let mut stack = std::mem::take(&mut self.layout_bounds_scratch_space);
        stack.push(id);
        while let Some(node) = stack.pop() {
            self.layout_bounds(node, scale_factor);
            stack.extend(
                self.taffy
                    .children(node.into())
                    .expect(EXPECT_MESSAGE)
                    .into_iter()
                    .map(LayoutId::from),
            );
        }
        self.layout_bounds_scratch_space = stack;
        // KarUI: given a definite width, the root takes it as its own for the pass, as in its
        // parent's layout. Taffy stretches only a block root to a definite available width: a
        // flex or grid root would shrink to its content (fit-content), and a percentage width
        // would resolve against it, so a child sized from the root's width (an aspect-ratio
        // cover, `w-full`) would measure smaller than it draws.
        let restore = match available_space.width {
            AvailableSpace::Definite(width) => {
                let style = self.taffy.style(id.0).expect(EXPECT_MESSAGE).clone();
                let mut own = style.clone();
                own.size.width = taffy::style::Dimension::length(width.0 * scale_factor);
                self.taffy.set_style(id.0, own).expect(EXPECT_MESSAGE);
                Some(style)
            }
            _ => None,
        };
        // The gutters stay this frame's too.
        let gutters: Vec<_> = self
            .cache
            .auto_gutters
            .iter()
            .map(|(id, auto)| (*id, auto.on))
            .collect();
        self.run_taffy(id, available_space, true, window, cx);
        let size = self.taffy.layout(id.into()).expect(EXPECT_MESSAGE).size;
        for (id, on) in gutters {
            if self.cache.auto_gutters[&id].on != on {
                self.set_auto_gutters(id, on);
            }
        }
        if let Some(style) = restore {
            self.taffy.set_style(id.0, style).expect(EXPECT_MESSAGE);
        }
        self.taffy.mark_dirty(id.0).expect(EXPECT_MESSAGE);
        Size {
            width: Pixels(size.width / scale_factor),
            height: Pixels(size.height / scale_factor),
        }
    }

    /// KarUI: lays out `root`'s subtree, again until its `Auto` scrollbars are settled. As in
    /// Chromium, a box whose content or space changed starts without them, and each axis that
    /// overflows after a pass gets its own. The others keep theirs, and cost no pass. The result
    /// is the one of a new tree:
    /// - A box that kept its gutters has to have the same size and overflow as before in every
    ///   pass. If one hasn't, it starts without them too, and so does all that got a gutter
    ///   beside the old ones. A box starts again at most once, and gutters are only added
    ///   between two starts, so this ends.
    /// - A box that holds a cached box keeps its gutters: see `holds_cached`.
    ///
    /// `probe`: see `taffy_pass`.
    fn run_taffy(
        &mut self,
        root: LayoutId,
        available_space: Size<AvailableSpace>,
        probe: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        type Boxes = SmallVec<[(LayoutId, Point<bool>); 4]>;
        // The boxes that settle in this run, with the gutters they start with.
        let mut settling: Boxes = SmallVec::new();
        let dirty: SmallVec<[LayoutId; 4]> = self
            .cache
            .auto_gutters
            .iter()
            .filter(|(id, auto)| {
                (auto.on.x || auto.on.y || auto.before.x || auto.before.y)
                    && self.is_dirty(**id)
                    && self.is_within(**id, root)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in dirty {
            let start = self.start_gutters(id);
            if self.cache.auto_gutters[&id].on != start {
                self.set_auto_gutters(id, start);
            }
            if let Some(auto) = self.cache.auto_gutters.get_mut(&id) {
                auto.before = Point::default();
            }
            settling.push((id, start));
        }
        loop {
            self.taffy_pass(root, available_space, probe, window, cx);

            let mut moved: SmallVec<[LayoutId; 4]> = SmallVec::new();
            let mut added: Boxes = SmallVec::new();
            for (&id, auto) in &self.cache.auto_gutters {
                // A node that is still dirty isn't displayed, or is in another tree.
                if self.is_dirty(id) {
                    continue;
                }
                let overflows = self.overflows(id);
                let on = Point {
                    x: auto.on.x || overflows.x,
                    y: auto.on.y || overflows.y,
                };
                let kept = (auto.on.x || auto.on.y) && !settling.iter().any(|(s, _)| *s == id);
                if kept && (on != auto.on || self.space(id) != auto.space) {
                    if self.is_within(id, root) {
                        moved.push(id);
                    }
                } else if on != auto.on && self.is_within(id, root) {
                    added.push((id, on));
                }
            }
            if !moved.is_empty() {
                for id in moved {
                    settling.push((id, self.start_gutters(id)));
                }
                for &(id, start) in &settling {
                    if self.cache.auto_gutters[&id].on != start {
                        self.set_auto_gutters(id, start);
                    }
                }
                continue;
            }
            if added.is_empty() {
                break;
            }
            for (id, on) in added {
                if !settling.iter().any(|(s, _)| *s == id) {
                    settling.push((id, self.cache.auto_gutters[&id].on));
                }
                self.set_auto_gutters(id, on);
            }
        }
        if !probe {
            for (id, _) in settling {
                let space = self.space(id);
                if let Some(auto) = self.cache.auto_gutters.get_mut(&id) {
                    auto.space = space;
                }
            }
        }
    }

    /// The gutters `id` starts to settle with.
    fn start_gutters(&self, id: LayoutId) -> Point<bool> {
        if !self.holds_cached(id) {
            return Point::default();
        }
        let auto = &self.cache.auto_gutters[&id];
        let can = self.cache.nodes[node_key(id.0)].style.auto_scrollbars();
        Point {
            x: can.x && (auto.on.x || auto.before.x),
            y: can.y && (auto.on.y || auto.before.y),
        }
    }

    /// KarUI: whether `id` holds a cached box (`exact_width`), at any depth. That box has the size
    /// it was measured at beside `id`'s gutters, so a pass without them doesn't show whether the
    /// content fits then. The host measures it again where that matters (the host's
    /// `piece::Gutters`), and the gutters settle anew in that frame.
    fn holds_cached(&self, id: LayoutId) -> bool {
        self.taffy.child_ids(id.0).any(|child| {
            let style = &self.cache.nodes[node_key(child)].style;
            style.exact_width.is_some() || self.holds_cached(LayoutId(child))
        })
    }

    /// `id`'s border box and padding as last laid out: the space its content gets.
    fn space(&self, id: LayoutId) -> (TaffySize<f32>, TaffyRect<f32>) {
        let layout = self.taffy.layout(id.0).expect(EXPECT_MESSAGE);
        (layout.size, layout.padding)
    }

    fn is_dirty(&self, id: LayoutId) -> bool {
        self.taffy.dirty(id.0).expect(EXPECT_MESSAGE)
    }

    fn is_within(&self, id: LayoutId, root: LayoutId) -> bool {
        let mut at = Some(id.0);
        while let Some(node) = at {
            if node == root.0 {
                return true;
            }
            at = self.taffy.parent(node);
        }
        false
    }

    /// KarUI: the `Auto` axes along which `id`'s children, as last laid out, reach 1 px or more
    /// out of its content box. Like a `Div`'s scroll range, this looks at the children only, and
    /// from the first one on: a box that gets a gutter has something to scroll.
    ///
    /// A cached box (`exact_width`) has the width its content was laid out at in an earlier frame.
    /// If that is too wide only now, the box follows in a frame to come: it is no overflow.
    fn overflows(&self, id: LayoutId) -> Point<bool> {
        let style = &self.cache.nodes[node_key(id.0)].style;
        let layout = self.taffy.layout(id.0).expect(EXPECT_MESSAGE);
        let (border, padding, bars) = (layout.border, layout.padding, layout.scrollbar_size);
        let start = point(border.left + padding.left, border.top + padding.top);
        let end = point(
            layout.size.width - border.right - bars.width - padding.right,
            layout.size.height - border.bottom - bars.height - padding.bottom,
        );
        let mut near = point(f32::MAX, f32::MAX);
        let mut far = start;
        let had_no_x = self.cache.auto_gutters[&id]
            .last
            .is_some_and(|last| !last.x);
        for child in self.taffy.child_ids(id.0) {
            let stale = had_no_x
                && self.cache.nodes[node_key(child)]
                    .style
                    .exact_width
                    .is_some();
            let absolute = self.taffy.style(child).expect(EXPECT_MESSAGE).position
                == taffy::style::Position::Absolute;
            let child = self.taffy.layout(child).expect(EXPECT_MESSAGE);
            let mut child_far = point(
                child.location.x + child.size.width,
                child.location.y + child.size.height,
            );
            if absolute {
                // The padding after the content is not for it.
                child_far = child_far - point(padding.right, padding.bottom);
            }
            if stale {
                child_far.x = start.x;
            }
            near = near.min(&child.location.into());
            far = far.max(&child_far);
        }
        let over = (far - near.max(&start)) - (end - start);
        // A CSS pixel, less what the arithmetic may lose.
        let limit = style.scale_factor - 0.01;
        let auto = style.auto_scrollbars();
        point(auto.x && over.x >= limit, auto.y && over.y >= limit)
    }

    fn set_auto_gutters(&mut self, id: LayoutId, on: Point<bool>) {
        let mut style = self.taffy.style(id.0).expect(EXPECT_MESSAGE).clone();
        self.cache.nodes[node_key(id.0)]
            .style
            .make_room(&mut style, on);
        self.taffy.set_style(id.0, style).expect(EXPECT_MESSAGE);
        if let Some(auto) = self.cache.auto_gutters.get_mut(&id) {
            auto.on = on;
        }
    }

    /// `probe`: a measuring pass, whose measurements are not the final ones (a text keeps the
    /// lines it will paint).
    fn taffy_pass(
        &mut self,
        id: LayoutId,
        available_space: Size<AvailableSpace>,
        probe: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scale_factor = window.scale_factor();

        let transform = |v: AvailableSpace| match v {
            AvailableSpace::Definite(pixels) => {
                AvailableSpace::Definite(Pixels(pixels.0 * scale_factor))
            }
            AvailableSpace::MinContent => AvailableSpace::MinContent,
            AvailableSpace::MaxContent => AvailableSpace::MaxContent,
        };
        let available_space = size(
            transform(available_space.width),
            transform(available_space.height),
        );

        #[cfg(any(test, feature = "test-support"))]
        {
            self.passes += 1;
        }
        let contexts = &mut self.contexts;
        self.taffy
            .compute_layout_with_measure(
                id.into(),
                available_space.into(),
                |input, id, _, style| {
                    let node_context = contexts.get_mut(node_key(id));
                    taffy::compute_leaf_layout(
                        input,
                        style,
                        |_, _| 0.0,
                        |known_dimensions, available_space| {
                            let Some(node_context) = node_context else {
                                return taffy::geometry::Size::default();
                            };

                            let known_dimensions = Size {
                                width: known_dimensions.width.map(|e| Pixels(e / scale_factor)),
                                height: known_dimensions.height.map(|e| Pixels(e / scale_factor)),
                            };

                            let available_space: Size<AvailableSpace> = available_space.into();
                            let untransform = |ev: AvailableSpace| match ev {
                                AvailableSpace::Definite(pixels) => {
                                    AvailableSpace::Definite(Pixels(pixels.0 / scale_factor))
                                }
                                AvailableSpace::MinContent => AvailableSpace::MinContent,
                                AvailableSpace::MaxContent => AvailableSpace::MaxContent,
                            };
                            let available_space = size(
                                untransform(available_space.width),
                                untransform(available_space.height),
                            );

                            let final_layout =
                                !probe && input.run_mode == taffy::RunMode::PerformLayout;
                            let measured_size = node_context.measure(
                                known_dimensions,
                                available_space,
                                final_layout,
                                window,
                                cx,
                            );
                            snap_measured_size_to_device_pixels(measured_size, scale_factor).into()
                        },
                    )
                },
            )
            .expect(EXPECT_MESSAGE);
    }

    // Pixel snapping
    //
    // Painting primitives at non-integer pixel coordinates produces blurry
    // output. Pixel snapping converts layout coordinates into integer
    // device-pixel coordinates so painted edges land exactly on physical
    // pixel boundaries.
    //
    // Non-integer coordinates can arise for several reasons, including:
    //   - flex distribution, percentages, centering, and text measurement
    //     can produce fractional element sizes and positions;
    //   - at fractional scale factors (for example 125% or 150%), integer
    //     logical-pixel values can map to non-integer device-pixel values.
    //
    // We pixel-snap by rounding in device-pixel space, after multiplying
    // by `scale_factor`, so that snapping targets physical pixels. Bounds
    // are divided by `scale_factor` before being returned to GPUI.
    //
    // Midpoints are rounded toward zero. This is a stylistic choice: a
    // 1-logical-pixel line at 150% scale should render as 1 dp rather than
    // 2 dp.
    //
    // Pixel snapping is done in two phases:
    //
    //  1. Pre-layout metric snapping. Before Taffy computes layout, all
    //     authored absolute lengths are rounded in `to_taffy`. This
    //     includes borders, padding, gaps, and explicit sizes.
    //     Custom-measured leaf nodes have their measured sizes rounded up
    //     to integer device-pixel lengths.
    //
    //  2. Post-layout edge snapping. After Taffy resolves the tree, layout
    //     relationships such as flex shares, grid tracks, percentages, and
    //     centering can produce new fractional edge positions. Boxes now
    //     have edges in absolute coordinates, and snapping must decide
    //     where those edges land on the device-pixel grid.
    //
    // Ideally, post-layout snapping would satisfy:
    //
    //  - Edge closure. Two raw layout edges at the same absolute position
    //    should snap to the same pixel column.
    //  - Translation stability. A component's internal geometry should not
    //    change when it moves to a new absolute position.
    //
    // These goals are in tension because rounding is not associative.
    // The simple local schemes make different tradeoffs:
    //
    //  - Absolute edge rounding gives each window coordinate one answer,
    //    so coincident edges always close globally. But a span's snapped
    //    length is `round(far) - round(near)`, which may change by 1 dp
    //    as its absolute origin moves.
    //
    //  - Parent-relative edge rounding rounds each child inside its
    //    parent's coordinate space. This guarantees translation stability,
    //    but a shared edge reached through different parents can
    //    accumulate different rounding, causing non-closure between
    //    cousins.
    //
    //  - Length rounding rounds each width, height, and thickness
    //    independently and then places boxes from those rounded lengths.
    //    Sizes stay stable under translation, but neighboring boxes derive
    //    their shared boundary from different sources, so closure is not
    //    guaranteed.
    //
    // We apply absolute edge rounding for each element's outer box in
    // post-layout rounding to preserve closure. Border and padding widths
    // are not touched by post-layout rounding; they keep their pre-layout
    // rounded value so that they remain stable under translation.
    //
    // This gives both closure and translation stability in the case that
    // all local metrics are integer device-pixel lengths. Pre-layout
    // rounding covers that in most cases. The exception is metrics
    // resolved by layout relationships, such as percentages. Outer box
    // edges will still close globally, and painted border widths are still
    // snapped independently, but the raw content-box origin can carry a
    // 1dp residual into descendants.
    //
    // KarUI (M3 Task 12b): the children of a parent with a child marked
    // `snap_to_parent` (a cached view's box) use parent-relative edge
    // rounding instead, against the parent's snapped origin, so a cached
    // view keeps its snapped size when its parent moves by a fraction of a
    // device pixel. Siblings still close; a child's far edge can be 1dp off
    // its parent's far edge.

    /// KarUI: `id`'s border-box size as laid out, before snapping to device pixels.
    pub(crate) fn unsnapped_size(&self, id: LayoutId, scale_factor: f32) -> Size<Pixels> {
        let size = self.taffy.layout(id.into()).expect(EXPECT_MESSAGE).size;
        Size {
            width: Pixels(size.width / scale_factor),
            height: Pixels(size.height / scale_factor),
        }
    }

    pub fn layout_bounds(&mut self, id: LayoutId, scale_factor: f32) -> Bounds<Pixels> {
        if let Some(layout) = self.absolute_layout_bounds.get(&id).cloned() {
            return layout;
        }

        let layout = self.taffy.layout(id.into()).expect(EXPECT_MESSAGE);
        let layout_location = layout.location;
        let layout_size = layout.size;
        let parent = self.taffy.parent(id.0);

        let location = Point::from(layout_location);
        let far = location + Point::from(Size::from(layout_size));
        let (absolute_outer_origin, snapped_bounds) = match parent {
            Some(parent_id) => {
                let parent_id = LayoutId::from(parent_id);
                self.layout_bounds(parent_id, scale_factor);
                let parent_origin = *self
                    .absolute_outer_origins
                    .get(&parent_id)
                    .expect("parent absolute outer origin should be cached");
                if self.snaps_children(parent_id) {
                    // KarUI (M3 Task 12b): relative to the parent's snapped origin (see
                    // `snap_to_parent`). The origin descendants snap from is the snapped one, so
                    // they too are placed as they would be at any other fraction of a pixel.
                    let base = parent_origin.map(round_half_toward_zero);
                    let near = base + location.map(round_half_toward_zero);
                    let far = base + far.map(round_half_toward_zero);
                    (near, Bounds::from_corners(near, far))
                } else {
                    let origin = parent_origin + location;
                    let absolute_far = parent_origin + far;
                    let snapped = Bounds::from_corners(
                        origin.map(round_half_toward_zero),
                        absolute_far.map(round_half_toward_zero),
                    );
                    (origin, snapped)
                }
            }
            None => (
                location,
                Bounds::from_corners(
                    location.map(round_half_toward_zero),
                    far.map(round_half_toward_zero),
                ),
            ),
        };
        self.absolute_outer_origins
            .insert(id, absolute_outer_origin);

        let bounds = (snapped_bounds / scale_factor).map(Pixels);
        self.absolute_layout_bounds.insert(id, bounds);
        bounds
    }

    /// KarUI (M3 Task 12b): whether `parent`'s children are snapped relative to it: one of them
    /// was marked with `snap_to_parent` this frame.
    fn snaps_children(&mut self, parent: LayoutId) -> bool {
        if self.snap_to_parent.is_empty() {
            return false;
        }
        if let Some(&snaps) = self.snaps_children.get(&parent) {
            return snaps;
        }
        let snaps = self
            .taffy
            .children(parent.into())
            .expect(EXPECT_MESSAGE)
            .into_iter()
            .any(|child| self.snap_to_parent.contains(&LayoutId::from(child)));
        self.snaps_children.insert(parent, snaps);
        snaps
    }
}

/// KarUI: `id` has a new style, which starts without `Auto` gutters.
fn track_gutters(
    auto_gutters: &mut FxHashMap<LayoutId, AutoGutters>,
    id: NodeId,
    style: &LayoutStyle,
) {
    let auto = style.auto_scrollbars();
    if auto.x || auto.y {
        let gutters = auto_gutters.entry(LayoutId(id)).or_default();
        gutters.before = std::mem::take(&mut gutters.on);
    } else {
        auto_gutters.remove(&LayoutId(id));
    }
}

impl LayoutCache {
    fn evict_unrequested(
        &mut self,
        taffy: &mut TaffyTree,
        contexts: &mut SecondaryMap<DefaultKey, NodeContext>,
    ) {
        for id in self.free_nodes.drain(..) {
            self.nodes.remove(node_key(id));
            taffy.remove(id).expect(EXPECT_MESSAGE);
        }

        let free_nodes = &mut self.free_nodes;
        self.scopes.retain(|_, scope| {
            let requested = std::mem::take(&mut scope.requested);
            free_nodes.extend(scope.nodes.drain(requested..));
            requested > 0
        });

        // Every node an element requested this frame had its children set to nodes also
        // requested this frame, so an unrequested node's parent is unrequested too (or it
        // has none). Clearing their children therefore detaches all of them without
        // touching the live tree. Measure functions can hold on to anything, so they're
        // dropped now rather than when the node is reused or removed.
        for &id in &self.free_nodes {
            contexts.remove(node_key(id));
            self.auto_gutters.remove(&LayoutId(id));
            if taffy.child_count(id) > 0 {
                taffy.set_children(id, &[]).expect(EXPECT_MESSAGE);
            }
        }
        debug_assert!(self.free_nodes.iter().all(|&id| taffy.parent(id).is_none()));
        for auto in self.auto_gutters.values_mut() {
            auto.last = Some(auto.on);
        }
        self.frame += 1;
    }
}

/// A unique identifier for a layout node, generated when requesting a layout from Taffy
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
#[repr(transparent)]
pub struct LayoutId(NodeId);

impl LayoutId {
    fn to_taffy_slice(node_ids: &[Self]) -> &[taffy::NodeId] {
        // SAFETY: LayoutId is repr(transparent) to taffy::tree::NodeId.
        unsafe { std::mem::transmute::<&[LayoutId], &[taffy::NodeId]>(node_ids) }
    }
}

impl std::hash::Hash for LayoutId {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        u64::from(self.0).hash(state);
    }
}

impl From<NodeId> for LayoutId {
    fn from(node_id: NodeId) -> Self {
        Self(node_id)
    }
}

impl From<LayoutId> for NodeId {
    fn from(layout_id: LayoutId) -> NodeId {
        layout_id.0
    }
}

fn snap_measured_size_to_device_pixels(size: Size<Pixels>, scale_factor: f32) -> Size<f32> {
    size.map(|d| ceil_to_device_pixel(d.0.max(0.0), scale_factor))
}

fn border_widths_to_taffy(
    widths: &Edges<AbsoluteLength>,
    rem_size: Pixels,
    scale_factor: f32,
) -> TaffyRect<taffy::style::LengthPercentage> {
    let snap = |w: &AbsoluteLength| {
        taffy::style::LengthPercentage::length(round_stroke_to_device_pixel(
            w.to_pixels(rem_size).0,
            scale_factor,
        ))
    };
    TaffyRect {
        top: snap(&widths.top),
        right: snap(&widths.right),
        bottom: snap(&widths.bottom),
        left: snap(&widths.left),
    }
}

trait ToTaffy<Output> {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> Output;
}

// Conversion reads the copied fields, not `Style`, so a field can't affect layout
// without also being compared to decide whether to convert again.
macro_rules! layout_style {
    ($($field:ident: $field_type:ty),* $(,)?) => {
        /// The fields of a [`Style`] that affect layout, and what their lengths are
        /// resolved against.
        #[derive(Clone, Debug)]
        struct LayoutStyle {
            rem_size: Pixels,
            scale_factor: f32,
            $($field: $field_type,)*
        }

        impl LayoutStyle {
            fn new(style: &Style, rem_size: Pixels, scale_factor: f32) -> Self {
                Self {
                    rem_size,
                    scale_factor,
                    $($field: Clone::clone(&style.$field),)*
                }
            }

            fn matches(&self, style: &Style, rem_size: Pixels, scale_factor: f32) -> bool {
                self.rem_size == rem_size
                    && self.scale_factor == scale_factor
                    $(&& self.$field == style.$field)*
            }
        }
    };
}

layout_style! {
    display: crate::Display,
    overflow: Point<crate::Overflow>,
    scrollbar_width: AbsoluteLength,
    scrollbars: Option<Scrollbars>,
    position: crate::Position,
    inset: Edges<Length>,
    size: Size<Length>,
    min_size: Size<Length>,
    max_size: Size<Length>,
    aspect_ratio: Option<f32>,
    margin: Edges<Length>,
    padding: Edges<DefiniteLength>,
    border_widths: Edges<AbsoluteLength>,
    align_items: Option<crate::AlignItems>,
    align_self: Option<crate::AlignSelf>,
    align_content: Option<crate::AlignContent>,
    justify_content: Option<crate::JustifyContent>,
    gap: Size<DefiniteLength>,
    flex_direction: crate::FlexDirection,
    flex_wrap: crate::FlexWrap,
    flex_basis: Length,
    flex_grow: f32,
    flex_shrink: f32,
    grid_rows: Option<GridTemplate>,
    grid_cols: Option<GridTemplate>,
    grid_cols_auto_fill: Option<Pixels>,
    exact_width: Option<Pixels>,
    exact_height: Option<Pixels>,
    exact_min_height: Option<Pixels>,
    grid_location: Option<crate::GridLocation>,
}

impl LayoutStyle {
    /// KarUI: the axes with an `Auto` scrollbar that has a size.
    fn auto_scrollbars(&self) -> Point<bool> {
        self.scrollbars.map_or(Point::default(), |bars| Point {
            x: bars.x == ScrollbarMode::Auto && bars.height > Pixels::ZERO,
            y: bars.y == ScrollbarMode::Auto && bars.width > Pixels::ZERO,
        })
    }

    /// KarUI: the space the scrollbars take, in device pixels, with the `Auto` ones that are `on`.
    fn gutters(&self, on: Point<bool>) -> Size<f32> {
        let Some(bars) = self.scrollbars else {
            return Size::default();
        };
        let gutter = |mode, on, size: Pixels| match mode {
            ScrollbarMode::Always => round_to_device_pixel(size.0, self.scale_factor),
            ScrollbarMode::Auto if on => round_to_device_pixel(size.0, self.scale_factor),
            _ => 0.,
        };
        size(
            gutter(bars.y, on.y, bars.width),
            gutter(bars.x, on.x, bars.height),
        )
    }

    /// KarUI: gives `style` the space of the scrollbars. Taffy keeps `scrollbar_width` beside
    /// each `Scroll` axis, one width for both. What a bar needs more than that is padding (none
    /// is added to a percentage).
    fn make_room(&self, style: &mut taffy::style::Style, on: Point<bool>) {
        if self.scrollbars.is_none() {
            return;
        }
        let gutters = self.gutters(on);
        let axis = |overflow, gutter| match overflow {
            _ if gutter > 0. => taffy::style::Overflow::Scroll,
            crate::Overflow::Scroll => taffy::style::Overflow::Hidden,
            overflow => overflow.into(),
        };
        style.overflow.x = axis(self.overflow.x, gutters.height);
        style.overflow.y = axis(self.overflow.y, gutters.width);
        let shared = if gutters.width > 0. && gutters.height > 0. {
            gutters.width.min(gutters.height)
        } else {
            gutters.width.max(gutters.height)
        };
        style.scrollbar_width = shared;
        let pad = |padding: DefiniteLength, gutter: f32| match padding {
            DefiniteLength::Absolute(length) => {
                let length: f32 = length.to_taffy(self.rem_size, self.scale_factor);
                taffy::style::LengthPercentage::length(length + (gutter - shared).max(0.))
            }
            padding => padding.to_taffy(self.rem_size, self.scale_factor),
        };
        style.padding.right = pad(self.padding.right, gutters.width);
        style.padding.bottom = pad(self.padding.bottom, gutters.height);
    }

    fn to_taffy(&self) -> taffy::style::Style {
        use taffy::style_helpers::{fr, length, minmax, repeat};

        let rem_size = self.rem_size;
        let scale_factor = self.scale_factor;

        fn to_grid_line(
            placement: &Range<crate::GridPlacement>,
        ) -> taffy::Line<taffy::GridPlacement> {
            taffy::Line {
                start: placement.start.into(),
                end: placement.end.into(),
            }
        }

        fn to_grid_repeat<T: taffy::style::CheapCloneStr>(
            unit: &Option<GridTemplate>,
        ) -> Vec<taffy::GridTemplateComponent<T>> {
            unit.map(|template| {
                match template.min_size {
                    // grid-template-*: repeat(<number>, minmax(0, 1fr));
                    crate::GridTemplateMinSize::Zero => {
                        vec![repeat(
                            template.repeat,
                            vec![minmax(length(0.0_f32), fr(1.0_f32))],
                        )]
                    }
                    // grid-template-*: repeat(<number>, minmax(min-content, 1fr));
                    crate::GridTemplateMinSize::MinContent => {
                        vec![repeat(
                            template.repeat,
                            vec![minmax(min_content(), fr(1.0_f32))],
                        )]
                    }
                    // grid-template-*: repeat(<number>, minmax(0, max-content))
                    crate::GridTemplateMinSize::MaxContent => {
                        vec![repeat(
                            template.repeat,
                            vec![minmax(length(0.0_f32), max_content())],
                        )]
                    }
                }
            })
            .unwrap_or_default()
        }

        // KarUI: exact lengths replace the snapped ones (see `Style::exact_width`).
        let mut size: taffy::geometry::Size<taffy::style::Dimension> = self.size.to_taffy(rem_size, scale_factor);
        let mut min_size: taffy::geometry::Size<taffy::style::LengthPercentageAuto> = self.min_size.to_taffy(rem_size, scale_factor);
        if let Some(width) = self.exact_width {
            size.width = taffy::style::Dimension::length(width.0 * scale_factor);
        }
        if let Some(height) = self.exact_height {
            size.height = taffy::style::Dimension::length(height.0 * scale_factor);
        }
        if let Some(height) = self.exact_min_height {
            min_size.height = taffy::style::LengthPercentageAuto::length(height.0 * scale_factor);
        }

        let mut style = taffy::style::Style {
            display: self.display.into(),
            overflow: self.overflow.into(),
            scrollbar_width: self.scrollbar_width.to_taffy(rem_size, scale_factor),
            position: self.position.into(),
            inset: self.inset.to_taffy(rem_size, scale_factor),
            size,
            min_size,
            max_size: self.max_size.to_taffy(rem_size, scale_factor),
            aspect_ratio: self.aspect_ratio,
            margin: self.margin.to_taffy(rem_size, scale_factor),
            padding: self.padding.to_taffy(rem_size, scale_factor),
            border: border_widths_to_taffy(&self.border_widths, rem_size, scale_factor),
            align_items: self.align_items.map(Into::into).unwrap_or_default(),
            align_self: self.align_self.map(|x| x.into()),
            align_content: self.align_content.map(Into::into).unwrap_or_default(),
            justify_content: self.justify_content.map(Into::into).unwrap_or_default(),
            gap: self.gap.to_taffy(rem_size, scale_factor),
            flex_direction: self.flex_direction.into(),
            flex_wrap: self.flex_wrap.into(),
            flex_basis: self.flex_basis.to_taffy(rem_size, scale_factor),
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            grid_template_rows: to_grid_repeat(&self.grid_rows),
            grid_template_columns: match self.grid_cols_auto_fill {
                // KarUI: repeat(auto-fill, minmax(<min>, 1fr)).
                Some(min) => vec![repeat(
                    taffy::style::RepetitionCount::AutoFill,
                    vec![minmax(length(f32::from(min) * scale_factor), fr(1.0_f32))],
                )],
                None => to_grid_repeat(&self.grid_cols),
            },
            grid_row: self
                .grid_location
                .as_ref()
                .map(|location| to_grid_line(&location.row))
                .unwrap_or_default(),
            grid_column: self
                .grid_location
                .as_ref()
                .map(|location| to_grid_line(&location.column))
                .unwrap_or_default(),
            ..Default::default()
        };
        self.make_room(&mut style, Point::default());
        style
    }
}

impl ToTaffy<f32> for AbsoluteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> f32 {
        round_to_device_pixel(self.to_pixels(rem_size).0, scale_factor)
    }
}

impl ToTaffy<taffy::style::LengthPercentageAuto> for Length {
    fn to_taffy(
        &self,
        rem_size: Pixels,
        scale_factor: f32,
    ) -> taffy::prelude::LengthPercentageAuto {
        match self {
            Length::Definite(length) => length.to_taffy(rem_size, scale_factor),
            Length::Auto => taffy::prelude::LengthPercentageAuto::auto(),
        }
    }
}

impl ToTaffy<taffy::style::Dimension> for Length {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::prelude::Dimension {
        match self {
            Length::Definite(length) => length.to_taffy(rem_size, scale_factor),
            Length::Auto => taffy::prelude::Dimension::auto(),
        }
    }
}

impl ToTaffy<taffy::style::LengthPercentage> for DefiniteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::LengthPercentage {
        match self {
            DefiniteLength::Absolute(length) => length.to_taffy(rem_size, scale_factor),
            DefiniteLength::Fraction(fraction) => {
                taffy::style::LengthPercentage::percent(*fraction)
            }
        }
    }
}

impl ToTaffy<taffy::style::LengthPercentageAuto> for DefiniteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::LengthPercentageAuto {
        match self {
            DefiniteLength::Absolute(length) => length.to_taffy(rem_size, scale_factor),
            DefiniteLength::Fraction(fraction) => {
                taffy::style::LengthPercentageAuto::percent(*fraction)
            }
        }
    }
}

impl ToTaffy<taffy::style::Dimension> for DefiniteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::Dimension {
        match self {
            DefiniteLength::Absolute(length) => length.to_taffy(rem_size, scale_factor),
            DefiniteLength::Fraction(fraction) => taffy::style::Dimension::percent(*fraction),
        }
    }
}

impl ToTaffy<taffy::style::LengthPercentage> for AbsoluteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::LengthPercentage {
        taffy::style::LengthPercentage::length(self.to_taffy(rem_size, scale_factor))
    }
}

impl ToTaffy<taffy::style::LengthPercentageAuto> for AbsoluteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::LengthPercentageAuto {
        taffy::style::LengthPercentageAuto::length(self.to_taffy(rem_size, scale_factor))
    }
}

impl ToTaffy<taffy::style::Dimension> for AbsoluteLength {
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> taffy::style::Dimension {
        taffy::style::Dimension::length(self.to_taffy(rem_size, scale_factor))
    }
}

impl<T, T2> From<TaffyPoint<T>> for Point<T2>
where
    T: Into<T2>,
    T2: Clone + Debug + Default + PartialEq,
{
    fn from(point: TaffyPoint<T>) -> Point<T2> {
        Point {
            x: point.x.into(),
            y: point.y.into(),
        }
    }
}

impl<T, T2> From<Point<T>> for TaffyPoint<T2>
where
    T: Into<T2> + Clone + Debug + Default + PartialEq,
{
    fn from(val: Point<T>) -> Self {
        TaffyPoint {
            x: val.x.into(),
            y: val.y.into(),
        }
    }
}

impl<T, U> ToTaffy<TaffySize<U>> for Size<T>
where
    T: ToTaffy<U> + Clone + Debug + Default + PartialEq,
{
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> TaffySize<U> {
        TaffySize {
            width: self.width.to_taffy(rem_size, scale_factor),
            height: self.height.to_taffy(rem_size, scale_factor),
        }
    }
}

impl<T, U> ToTaffy<TaffyRect<U>> for Edges<T>
where
    T: ToTaffy<U> + Clone + Debug + Default + PartialEq,
{
    fn to_taffy(&self, rem_size: Pixels, scale_factor: f32) -> TaffyRect<U> {
        TaffyRect {
            top: self.top.to_taffy(rem_size, scale_factor),
            right: self.right.to_taffy(rem_size, scale_factor),
            bottom: self.bottom.to_taffy(rem_size, scale_factor),
            left: self.left.to_taffy(rem_size, scale_factor),
        }
    }
}

impl<T, U> From<TaffySize<T>> for Size<U>
where
    T: Into<U>,
    U: Clone + Debug + Default + PartialEq,
{
    fn from(taffy_size: TaffySize<T>) -> Self {
        Size {
            width: taffy_size.width.into(),
            height: taffy_size.height.into(),
        }
    }
}

impl<T, U> From<Size<T>> for TaffySize<U>
where
    T: Into<U> + Clone + Debug + Default + PartialEq,
{
    fn from(size: Size<T>) -> Self {
        TaffySize {
            width: size.width.into(),
            height: size.height.into(),
        }
    }
}

/// The space available for an element to be laid out in
#[derive(Copy, Clone, Default, Debug, Eq, PartialEq)]
pub enum AvailableSpace {
    /// The amount of space available is the specified number of pixels
    Definite(Pixels),
    /// The amount of space available is indefinite and the node should be laid out under a min-content constraint
    #[default]
    MinContent,
    /// The amount of space available is indefinite and the node should be laid out under a max-content constraint
    MaxContent,
}

impl AvailableSpace {
    /// Returns a `Size` with both width and height set to `AvailableSpace::MinContent`.
    ///
    /// This function is useful when you want to create a `Size` with the minimum content constraints
    /// for both dimensions.
    ///
    /// # Examples
    ///
    /// ```
    /// use gpui::AvailableSpace;
    /// let min_content_size = AvailableSpace::min_size();
    /// assert_eq!(min_content_size.width, AvailableSpace::MinContent);
    /// assert_eq!(min_content_size.height, AvailableSpace::MinContent);
    /// ```
    pub const fn min_size() -> Size<Self> {
        Size {
            width: Self::MinContent,
            height: Self::MinContent,
        }
    }
}

impl From<AvailableSpace> for TaffyAvailableSpace {
    fn from(space: AvailableSpace) -> TaffyAvailableSpace {
        match space {
            AvailableSpace::Definite(Pixels(value)) => TaffyAvailableSpace::Definite(value),
            AvailableSpace::MinContent => TaffyAvailableSpace::MinContent,
            AvailableSpace::MaxContent => TaffyAvailableSpace::MaxContent,
        }
    }
}

impl From<TaffyAvailableSpace> for AvailableSpace {
    fn from(space: TaffyAvailableSpace) -> AvailableSpace {
        match space {
            TaffyAvailableSpace::Definite(value) => AvailableSpace::Definite(Pixels(value)),
            TaffyAvailableSpace::MinContent => AvailableSpace::MinContent,
            TaffyAvailableSpace::MaxContent => AvailableSpace::MaxContent,
        }
    }
}

impl From<Pixels> for AvailableSpace {
    fn from(pixels: Pixels) -> Self {
        AvailableSpace::Definite(pixels)
    }
}

impl From<Size<Pixels>> for Size<AvailableSpace> {
    fn from(size: Size<Pixels>) -> Self {
        Size {
            width: AvailableSpace::Definite(size.width),
            height: AvailableSpace::Definite(size.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AnyElement, AnyWindowHandle, AppContext as _, Context, Div, Element, ElementId,
        GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, ScrollHandle, Stateful, StatefulInteractiveElement as _,
        Styled as _, TestAppContext, div, px,
        randomized_element_tree::{RandomizedElementTree, RandomizedElementTreeConfig},
        relative, rems,
    };
    use std::{cell::Cell, rc::Rc};

    type Frame = Box<dyn Fn(&mut Window) -> AnyElement>;

    struct FrameView {
        frame: Rc<Cell<usize>>,
        frames: Rc<Vec<Frame>>,
    }

    impl Render for FrameView {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            (self.frames[self.frame.get()])(window)
        }
    }

    /// Draws each frame in a window that keeps its layout nodes and in one that rebuilds
    /// them, checking that every element with a debug selector has the same bounds in
    /// both.
    fn assert_frames_match_uncached(cx: &mut TestAppContext, frames: Vec<Frame>) {
        assert_frames_match_uncached_with(cx, frames, |_| {}, |_| ());
    }

    /// Like [`assert_frames_match_uncached`], running `before_cached` before and
    /// `after_cached` after each cached frame draw and returning the observations.
    fn assert_frames_match_uncached_with<T>(
        cx: &mut TestAppContext,
        frames: Vec<Frame>,
        mut before_cached: impl FnMut(&Window),
        mut after_cached: impl FnMut(&Window) -> T,
    ) -> Vec<T> {
        let frames = Rc::new(frames);
        let frame = Rc::new(Cell::new(0));
        let windows = [false, true].map(|rebuild| {
            let frames = frames.clone();
            let frame = frame.clone();
            let window = cx.open_window(size(px(800.), px(600.)), move |_, _| FrameView {
                frame,
                frames,
            });
            (AnyWindowHandle::from(window), rebuild)
        });
        let mut observations = Vec::new();
        for index in 0..frames.len() {
            frame.set(index);
            let [cached, uncached] = windows.map(|(window, rebuild)| {
                cx.update_window(window, |_, window, cx| {
                    if rebuild {
                        window.clear_layout_cache();
                    } else {
                        before_cached(window);
                    }
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let observation = (!rebuild).then(|| after_cached(window));
                    let mut bounds = window
                        .rendered_frame
                        .debug_bounds
                        .iter()
                        .map(|(selector, bounds)| (selector.clone(), *bounds))
                        .collect::<Vec<_>>();
                    bounds.sort_by(|a, b| a.0.cmp(&b.0));
                    (bounds, observation)
                })
                .expect("window should remain open")
            });
            assert!(
                !uncached.0.is_empty(),
                "frame {index} has no debug selectors"
            );
            assert_eq!(cached.0, uncached.0, "frame {index}");
            observations.push(cached.1.expect("cached window observation"));
        }
        observations
    }

    fn frame(render: impl Fn(&mut Window) -> AnyElement + 'static) -> Frame {
        Box::new(render)
    }

    /// A leaf whose size comes from its measure function, which captures it and is keyed
    /// by it.
    struct MeasuredLeaf {
        size: Size<Pixels>,
        measurements: Option<Rc<Cell<usize>>>,
    }

    impl MeasuredLeaf {
        fn new(size: Size<Pixels>) -> Self {
            Self {
                size,
                measurements: None,
            }
        }

        fn with_counter(size: Size<Pixels>, measurements: Rc<Cell<usize>>) -> Self {
            Self {
                size,
                measurements: Some(measurements),
            }
        }
    }

    impl Element for MeasuredLeaf {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            window: &mut Window,
            _: &mut App,
        ) -> (LayoutId, ()) {
            let measured = self.size;
            let measurements = self.measurements.clone();
            let layout_id = window.request_keyed_measured_layout(
                Style::default(),
                measured,
                move |_, _, _, _| {
                    if let Some(measurements) = &measurements {
                        measurements.set(measurements.get() + 1);
                    }
                    measured
                },
            );
            (layout_id, ())
        }

        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            _: &mut Window,
            _: &mut App,
        ) {
        }

        fn paint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            _: &mut (),
            _: &mut Window,
            _: &mut App,
        ) {
        }
    }

    #[crate::test]
    fn stretched_root_style_is_restored_when_its_node_is_reused(cx: &mut TestAppContext) {
        // Elements without IDs are matched by request order, and children request first,
        // so the second frame's child reuses the first frame's root node.
        assert_frames_match_uncached(
            cx,
            vec![
                frame(|_| div().debug_selector(|| "root".into()).into_any_element()),
                frame(|_| {
                    div()
                        .size(px(100.))
                        .child(div().debug_selector(|| "child".into()))
                        .into_any_element()
                }),
            ],
        );
    }

    #[crate::test]
    fn root_is_detached_from_a_parent_no_longer_requested(cx: &mut TestAppContext) {
        // The second frame's root reuses the first frame's innermost node, whose parent
        // sat inside padding.
        assert_frames_match_uncached(
            cx,
            vec![
                frame(|_| {
                    div()
                        .p(px(10.))
                        .child(
                            div()
                                .p(px(7.))
                                .child(div().size(px(5.)).debug_selector(|| "leaf".into())),
                        )
                        .into_any_element()
                }),
                frame(|_| {
                    div()
                        .size(px(50.))
                        .debug_selector(|| "root".into())
                        .into_any_element()
                }),
            ],
        );
    }

    #[crate::test]
    fn hidden_element_is_laid_out_again_when_shown(cx: &mut TestAppContext) {
        let with_child_shown = |shown: bool| {
            frame(move |_| {
                let mut child = div().size(px(20.)).debug_selector(|| "child".into());
                if !shown {
                    child.style().display = Some(crate::Display::None);
                }
                div()
                    .flex()
                    .child(div().debug_selector(|| "wrapper".into()).child(child))
                    .into_any_element()
            })
        };
        assert_frames_match_uncached(
            cx,
            vec![
                with_child_shown(false),
                with_child_shown(false),
                with_child_shown(true),
                with_child_shown(false),
                with_child_shown(true),
            ],
        );
    }

    #[crate::test]
    fn measured_leaf_is_measured_again_only_when_its_key_changes(cx: &mut TestAppContext) {
        let counter = Rc::new(Cell::new(0));
        let measured = |width: f32, height: f32| {
            let counter = counter.clone();
            frame(move |_| {
                div()
                    .flex()
                    .child(div().debug_selector(|| "wrapper".into()).child(
                        MeasuredLeaf::with_counter(size(px(width), px(height)), counter.clone()),
                    ))
                    .into_any_element()
            })
        };
        let measurements = assert_frames_match_uncached_with(
            cx,
            vec![
                measured(10., 10.),
                measured(10., 10.),
                measured(30., 20.),
                measured(30., 20.),
                measured(5., 40.),
            ],
            |_| counter.set(0),
            |_| counter.get(),
        );
        // Opening the window draws the first frame, so drawing it again measures nothing.
        let measured = measurements
            .iter()
            .map(|count| *count > 0)
            .collect::<Vec<_>>();
        assert_eq!(
            measured,
            [false, false, true, false, true],
            "measurements per frame: {measurements:?}"
        );
    }

    #[crate::test]
    fn rem_size_changes_resolve_lengths_again(cx: &mut TestAppContext) {
        let with_rem_size = |rem_size: f32| {
            frame(move |window| {
                window.set_rem_size(px(rem_size));
                div()
                    .flex()
                    .child(
                        div()
                            .w(rems(2.5))
                            .h(rems(1.25))
                            .debug_selector(|| "sized".into()),
                    )
                    .into_any_element()
            })
        };
        assert_frames_match_uncached(
            cx,
            vec![with_rem_size(16.), with_rem_size(13.), with_rem_size(13.)],
        );
    }

    #[crate::test]
    fn element_ids_reused_by_different_elements(cx: &mut TestAppContext) {
        // One ID names a measured leaf, then nothing, then a container whose children
        // have no IDs, then a measured leaf again.
        let leaf = || {
            frame(|_| {
                div()
                    .flex()
                    .child(
                        div()
                            .id("reused")
                            .debug_selector(|| "reused".into())
                            .child(MeasuredLeaf::new(size(px(12.), px(9.)))),
                    )
                    .into_any_element()
            })
        };
        assert_frames_match_uncached(
            cx,
            vec![
                leaf(),
                frame(|_| {
                    div()
                        .flex()
                        .child(div().size(px(3.)).debug_selector(|| "other".into()))
                        .into_any_element()
                }),
                frame(|_| {
                    div()
                        .flex()
                        .child(
                            div()
                                .id("reused")
                                .flex_col()
                                .p(px(4.))
                                .debug_selector(|| "reused".into())
                                .child(div().size(px(20.)))
                                .child(div().size(px(8.)).debug_selector(|| "inner".into())),
                        )
                        .into_any_element()
                }),
                leaf(),
            ],
        );
    }

    #[crate::test]
    fn text_is_measured_again_only_when_it_changes(cx: &mut TestAppContext) {
        let text = |width: f32, text: &'static str, font_size: f32| {
            frame(move |_| {
                div()
                    .flex()
                    .child(
                        div()
                            .w(px(width))
                            .text_size(px(font_size))
                            .debug_selector(|| "wrapper".into())
                            .child(text),
                    )
                    .child(div().size(px(10.)).debug_selector(|| "sibling".into()))
                    .into_any_element()
            })
        };
        let short = "Some text";
        let same_length = "Same text";
        let long = "Some longer text that wraps in narrow parents";
        // Opening the window draws the first frame, so drawing it again measures nothing.
        let frames = [
            (text(200., short, 14.), false),
            (text(200., short, 14.), false),
            (text(200., same_length, 14.), true),
            (text(200., long, 14.), true),
            (text(200., long, 14.), false),
            (text(60., long, 14.), true),
            (text(60., long, 18.), true),
            (text(60., long, 18.), false),
            (text(200., long, 14.), true),
        ];
        let expected = frames
            .iter()
            .map(|(_, measured)| *measured)
            .collect::<Vec<_>>();
        let measurements = assert_frames_match_uncached_with(
            cx,
            frames.into_iter().map(|(frame, _)| frame).collect(),
            |_| {},
            |window| window.text_system().last_frame_wrapped_line_count(),
        );
        let measured = measurements
            .iter()
            .map(|count| *count > 0)
            .collect::<Vec<_>>();
        assert_eq!(
            measured, expected,
            "text measurements per frame: {measurements:?}"
        );
    }

    #[crate::test]
    fn measured_leaf_updates_when_scale_factor_changes(cx: &mut TestAppContext) {
        let at_scale = |scale_factor: f32| {
            frame(move |window| {
                window.set_scale_factor(scale_factor);
                div()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "wrapper".into())
                            .child(MeasuredLeaf::new(size(px(100.), px(40.)))),
                    )
                    .into_any_element()
            })
        };
        assert_frames_match_uncached(cx, vec![at_scale(1.0), at_scale(2.0), at_scale(1.0)]);
    }

    #[crate::test]
    fn text_is_measured_again_when_fonts_are_added(cx: &mut TestAppContext) {
        let with_text = || {
            frame(|_| {
                div()
                    .flex()
                    .child(
                        div()
                            .w(px(200.))
                            .debug_selector(|| "wrapper".into())
                            .child("Some text"),
                    )
                    .into_any_element()
            })
        };
        let mut frame_index = 0;
        let measurements = assert_frames_match_uncached_with(
            cx,
            vec![with_text(), with_text(), with_text()],
            |window| {
                if frame_index == 1 {
                    window
                        .text_system()
                        .add_fonts(Vec::new())
                        .expect("noop text system accepts empty font list");
                }
                frame_index += 1;
            },
            |window| window.text_system().last_frame_wrapped_line_count(),
        );
        let measured = measurements
            .iter()
            .map(|count| *count > 0)
            .collect::<Vec<_>>();
        assert_eq!(
            measured,
            [false, true, false],
            "text measurements per frame: {measurements:?}"
        );
    }

    #[crate::test]
    fn evicted_nodes_do_not_accumulate_when_ids_change_every_frame(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(800.), px(600.)), |_, cx| {
            RandomizedElementTree::new_with_config(RandomizedElementTreeConfig::new(3, 64), cx)
        });
        let root = window.root(cx).expect("window should have a root");
        let mut node_counts = Vec::new();
        for _ in 0..20 {
            root.update(cx, |tree, cx| tree.churn_element_ids(cx));
            let node_count = cx
                .update_window(window.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.layout_node_count()
                })
                .expect("window should remain open");
            node_counts.push(node_count);
        }
        // Each frame's evicted nodes are kept for the next frame to reuse, and every node
        // a frame doesn't reuse is removed, so the tree stays the size of one frame.
        assert!(
            node_counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{node_counts:?}"
        );
    }

    const BARS: Scrollbars = Scrollbars {
        x: ScrollbarMode::Auto,
        y: ScrollbarMode::Auto,
        width: px(10.),
        height: px(10.),
    };

    /// A box that scrolls both ways, with `bars`.
    fn scroller(id: &'static str, handle: &ScrollHandle, bars: Scrollbars) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .overflow_scroll()
            .track_scroll(handle)
            .scrollbars(bars)
    }

    fn child(width: impl Into<Length> + Clone, height: f32) -> Div {
        div()
            .flex_none()
            .w(width)
            .h(px(height))
            .debug_selector(|| "child".into())
    }

    /// One frame: what `build` makes of a 100x100 box, beside a sibling, so the box is no root.
    fn boxed(
        handle: &ScrollHandle,
        bars: Scrollbars,
        build: impl Fn(Stateful<Div>) -> Stateful<Div> + 'static,
    ) -> Frame {
        let handle = handle.clone();
        frame(move |_| {
            div()
                .flex()
                .child(build(
                    scroller("box", &handle, bars).w(px(100.)).h(px(100.)),
                ))
                .child(div().w(px(20.)).h(px(20.)))
                .into_any_element()
        })
    }

    struct Seen {
        gutters: Size<Pixels>,
        /// The bounds of the element with the selector `child`.
        child: Bounds<Pixels>,
        max_offset: Point<Pixels>,
        passes: usize,
    }

    /// Draws `frames` in one window that keeps its nodes, at `scale`.
    fn draw_at(
        cx: &mut TestAppContext,
        scale: f32,
        handle: &ScrollHandle,
        frames: Vec<Frame>,
    ) -> Vec<Seen> {
        let count = frames.len();
        let index = Rc::new(Cell::new(0));
        let window = cx.open_window(size(px(800.), px(600.)), {
            let index = index.clone();
            move |_, _| FrameView {
                frame: index,
                frames: Rc::new(frames),
            }
        });
        (0..count)
            .map(|frame| {
                index.set(frame);
                cx.update_window(window.into(), |_, window, cx| {
                    if frame == 0 {
                        // The frame drawn when the window opened doesn't count.
                        window.set_scale_factor(scale);
                        window.clear_layout_cache();
                    }
                    let before = window.layout_pass_count();
                    window.refresh();
                    window.draw(cx).clear(cx);
                    Seen {
                        gutters: handle.gutters(),
                        child: window.rendered_frame.debug_bounds["child"],
                        max_offset: handle.max_offset(),
                        passes: window.layout_pass_count() - before,
                    }
                })
                .unwrap()
            })
            .collect()
    }

    fn draw(cx: &mut TestAppContext, handle: &ScrollHandle, frames: Vec<Frame>) -> Vec<Seen> {
        draw_at(cx, 1., handle, frames)
    }

    fn draw_one(
        cx: &mut TestAppContext,
        bars: Scrollbars,
        build: impl Fn(Stateful<Div>) -> Stateful<Div> + 'static,
    ) -> Seen {
        let handle = ScrollHandle::new();
        let frames = vec![boxed(&handle, bars, build)];
        draw(cx, &handle, frames).remove(0)
    }

    fn gutters(width: f32, height: f32) -> Size<Pixels> {
        size(px(width), px(height))
    }

    #[crate::test]
    fn a_gutter_comes_with_one_pixel_of_overflow(cx: &mut TestAppContext) {
        let fits = draw_one(cx, BARS, |b| b.child(child(relative(1.), 100.)));
        assert_eq!(fits.gutters, gutters(0., 0.));
        assert_eq!(fits.child.size.width, px(100.));
        let over = draw_one(cx, BARS, |b| b.child(child(relative(1.), 101.)));
        assert_eq!(over.gutters, gutters(10., 0.));
        assert_eq!(over.child.size.width, px(90.));
        assert_eq!(over.max_offset, point(px(0.), px(1.)));
    }

    #[crate::test]
    fn the_overflow_that_counts_is_in_css_pixels(cx: &mut TestAppContext) {
        let at = |cx: &mut TestAppContext, scale, height| {
            let handle = ScrollHandle::new();
            let frames = vec![boxed(&handle, BARS, move |b| {
                b.child(child(relative(1.), height))
            })];
            let seen = draw_at(cx, scale, &handle, frames).remove(0);
            (seen.gutters, seen.child.size.width)
        };
        // Half a pixel is one device pixel here.
        assert_eq!(at(cx, 2., 100.5), (gutters(0., 0.), px(100.)));
        assert_eq!(at(cx, 2., 101.), (gutters(10., 0.), px(90.)));
        assert_eq!(at(cx, 1.5, 102.), (gutters(10., 0.), px(90.)));
    }

    /// Content that wraps: 60 px high in 96 px or more, else 120.
    #[crate::test]
    fn content_that_fits_without_a_gutter_gets_none(cx: &mut TestAppContext) {
        let wraps = |b: Stateful<Div>| {
            // Two 48 px pieces fit in one line of 100 px, not of 90.
            let piece = || div().flex_none().w(px(48.)).h(px(60.));
            b.child(
                div()
                    .flex()
                    .flex_wrap()
                    .w_full()
                    .debug_selector(|| "child".into())
                    .child(piece())
                    .child(piece()),
            )
        };
        let seen = draw_one(cx, BARS, wraps);
        assert_eq!(seen.gutters, gutters(0., 0.));
        assert_eq!(seen.child.size, size(px(100.), px(60.)));
        // The same content in 90 px would overflow.
        let seen = draw_one(
            cx,
            Scrollbars {
                y: ScrollbarMode::Always,
                ..BARS
            },
            wraps,
        );
        assert_eq!(seen.child.size, size(px(90.), px(120.)));
    }

    #[crate::test]
    fn both_axes_get_a_gutter(cx: &mut TestAppContext) {
        let seen = draw_one(cx, BARS, |b| {
            b.child(div().w(px(200.)).h(px(20.)))
                .child(child(relative(1.), 200.))
        });
        assert_eq!(seen.gutters, gutters(10., 10.));
        assert_eq!(seen.max_offset, point(px(110.), px(130.)));
        // The first gutter causes the second overflow.
        let seen = draw_one(cx, BARS, |b| b.child(child(px(95.), 200.)));
        assert_eq!(seen.gutters, gutters(10., 10.));
        assert_eq!(seen.max_offset, point(px(5.), px(110.)));
        assert_eq!(seen.passes, 3);
        // Not on an axis that has no scrollbar.
        let bars = Scrollbars {
            x: ScrollbarMode::Never,
            ..BARS
        };
        let seen = draw_one(cx, bars, |b| b.child(child(px(95.), 200.)));
        assert_eq!(seen.gutters, gutters(10., 0.));
    }

    #[crate::test]
    fn always_keeps_a_gutter(cx: &mut TestAppContext) {
        let bars = Scrollbars {
            x: ScrollbarMode::Never,
            y: ScrollbarMode::Always,
            ..BARS
        };
        let seen = draw_one(cx, bars, |b| b.child(child(relative(1.), 20.)));
        assert_eq!(seen.gutters, gutters(10., 0.));
        assert_eq!(seen.child.size.width, px(90.));
        assert_eq!(seen.max_offset, point(px(0.), px(0.)));
        assert_eq!(seen.passes, 1);
    }

    #[crate::test]
    fn bars_of_two_sizes_each_take_their_own(cx: &mut TestAppContext) {
        let bars = Scrollbars {
            width: px(12.),
            height: px(8.),
            ..BARS
        };
        let seen = draw_one(cx, bars, |b| b.child(child(relative(1.), 200.)));
        assert_eq!(
            (seen.gutters, seen.child.size.width),
            (gutters(12., 0.), px(88.))
        );
        for (width, height) in [(12., 8.), (8., 12.)] {
            let bars = Scrollbars {
                x: ScrollbarMode::Always,
                y: ScrollbarMode::Always,
                width: px(width),
                height: px(height),
            };
            let seen = draw_one(cx, bars, |b| {
                b.p(px(5.))
                    .child(div().size_full().debug_selector(|| "child".into()))
            });
            assert_eq!(seen.gutters, gutters(width, height));
            assert_eq!(seen.child.size, size(px(90. - width), px(90. - height)));
        }
        // A bar of no size takes no space and no pass.
        let bars = Scrollbars {
            width: px(0.),
            ..BARS
        };
        let seen = draw_one(cx, bars, |b| b.child(child(relative(1.), 200.)));
        assert_eq!((seen.gutters, seen.passes), (gutters(0., 0.), 1));
    }

    #[crate::test]
    fn a_gutter_goes_in_the_frame_its_content_shrinks(cx: &mut TestAppContext) {
        let handle = ScrollHandle::new();
        let with = |height| boxed(&handle, BARS, move |b| b.child(child(relative(1.), height)));
        let mut frames = vec![with(200.), with(50.), with(200.)];
        frames.extend((0..10).map(|_| with(200.)));
        let seen = draw(cx, &handle, frames);
        let widths: Vec<f32> = seen.iter().map(|s| s.child.size.width.into()).collect();
        assert_eq!(widths[..3], [90., 100., 90.]);
        assert_eq!(seen[1].gutters, gutters(0., 0.));
        // Equal inputs: equal bounds, in one pass each.
        for frame in &seen[3..] {
            assert_eq!(frame.child, seen[2].child);
            assert_eq!(frame.gutters, seen[2].gutters);
            assert_eq!(frame.passes, 1);
        }
    }

    /// The box's own content doesn't change here, only the space it gets.
    #[crate::test]
    fn a_gutter_follows_the_size_of_the_box(cx: &mut TestAppContext) {
        let handle = ScrollHandle::new();
        let within = |height: f32| {
            let handle = handle.clone();
            frame(move |_| {
                div()
                    .child(
                        div().w(px(100.)).h(px(height)).child(
                            scroller("box", &handle, BARS)
                                .size_full()
                                .child(child(relative(1.), 150.)),
                        ),
                    )
                    .into_any_element()
            })
        };
        let seen = draw(
            cx,
            &handle,
            vec![within(100.), within(150.), within(120.), within(120.)],
        );
        let got: Vec<_> = seen
            .iter()
            .map(|s| (f32::from(s.gutters.width), f32::from(s.child.size.width)))
            .collect();
        assert_eq!(got, [(10., 90.), (0., 100.), (10., 90.), (10., 90.)]);
    }

    #[crate::test]
    fn a_scrolling_box_in_another_settles_with_it(cx: &mut TestAppContext) {
        let (outer, inner) = (ScrollHandle::new(), ScrollHandle::new());
        let nested = |rows: f32| {
            let inner = inner.clone();
            boxed(&outer, BARS, move |b| {
                b.child(
                    scroller("inner", &inner, BARS)
                        .w_full()
                        .h(px(80.))
                        .child(child(relative(1.), rows)),
                )
                .child(div().h(px(40.)))
            })
        };
        let mut widths = Vec::new();
        // The inner box's gutter, read a frame at a time.
        for last in 1..=4 {
            let frames = [200., 50., 200., 200.][..last]
                .iter()
                .map(|r| nested(*r))
                .collect();
            let seen = draw(cx, &outer, frames);
            let seen = seen.last().unwrap();
            assert_eq!(seen.gutters, gutters(10., 0.));
            assert!(seen.passes <= 5, "{} passes", seen.passes);
            widths.push((
                f32::from(inner.gutters().width),
                f32::from(seen.child.size.width),
            ));
        }
        assert_eq!(widths, [(10., 80.), (0., 90.), (10., 80.), (10., 80.)]);
    }

    #[crate::test]
    fn scrolling_takes_one_pass(cx: &mut TestAppContext) {
        let handle = ScrollHandle::new();
        let at = |offset: f32| {
            let set = handle.clone();
            let build = boxed(&handle, BARS, |b| b.child(child(relative(1.), 500.)));
            frame(move |window| {
                set.set_offset(point(px(0.), px(-offset)));
                build(window)
            })
        };
        let seen = draw(cx, &handle, vec![at(0.), at(30.), at(60.)]);
        assert_eq!(seen[0].passes, 2);
        assert_eq!([seen[1].passes, seen[2].passes], [1, 1]);
        assert_eq!(handle.offset().y, px(-60.));
        assert!(seen.iter().all(|s| s.gutters == gutters(10., 0.)));
    }

    /// A cached box as wide as the space was in an earlier frame makes no sideways gutter when a
    /// vertical one takes some of that; one that was too wide already keeps its gutter.
    #[crate::test]
    fn a_cached_box_makes_no_new_sideways_gutter(cx: &mut TestAppContext) {
        let gutters_of = |cx: &mut TestAppContext, width: f32| {
            let handle = ScrollHandle::new();
            let with = |height| {
                boxed(&handle, BARS, move |b| {
                    let mut cached = child(px(width), 20.);
                    cached.style().exact_width = Some(px(width));
                    b.child(cached).child(div().h(px(height)))
                })
            };
            let frames = vec![with(20.), with(200.)];
            draw(cx, &handle, frames)
                .iter()
                .map(|s| s.gutters)
                .collect::<Vec<_>>()
        };
        assert_eq!(gutters_of(cx, 100.), [gutters(0., 0.), gutters(10., 0.)]);
        assert_eq!(gutters_of(cx, 120.), [gutters(0., 10.), gutters(10., 10.)]);
    }

    /// Kept nodes give what a new tree does, whatever came before.
    #[crate::test]
    fn gutters_match_uncached_frames(cx: &mut TestAppContext) {
        let handle = ScrollHandle::new();
        let with = |width: f32, height: f32| {
            boxed(&handle, BARS, move |b| b.child(child(px(width), height)))
        };
        let sizes = [
            (95., 200.),
            (95., 50.),
            (120., 50.),
            (120., 95.),
            (90., 101.),
            (50., 50.),
        ];
        let frames = sizes.map(|(w, h)| with(w, h)).into();
        assert_frames_match_uncached(cx, frames);
    }

    /// An inner box whose gutter came from the space of an outer one that goes.
    #[crate::test]
    fn a_nested_gutter_goes_with_the_one_that_caused_it(cx: &mut TestAppContext) {
        let (outer, inner) = (ScrollHandle::new(), ScrollHandle::new());
        let within = |width: f32, height: f32| {
            let (outer, inner) = (outer.clone(), inner.clone());
            frame(move |_| {
                let inner = scroller("inner", &inner, BARS)
                    .w_full()
                    .child(child(px(88.), 110.));
                let outer = scroller("outer", &outer, BARS).size_full().child(inner);
                let space = div().w(px(width)).h(px(height)).child(outer);
                div().child(space).into_any_element()
            })
        };
        let frames = || vec![within(100., 100.), within(95., 150.)];
        draw(cx, &outer, frames());
        assert_eq!(
            [outer.gutters(), inner.gutters()],
            [gutters(0., 0.), gutters(0., 0.)]
        );
        assert_frames_match_uncached(cx, frames());
    }

    /// Any boxes in boxes, with content that wraps, stretches or has its own size, one change at
    /// a time.
    #[crate::test]
    fn nested_gutters_match_uncached_frames(cx: &mut TestAppContext) {
        #[derive(Clone, Copy)]
        struct Shape {
            space: (f32, f32),
            /// Each inner box's height (0: its content's) and what it holds.
            inner: [(f32, usize, f32); 2],
            sibling: f32,
        }
        fn content(kind: usize, size: f32, name: String) -> Div {
            let item = || div().flex_none().w(px(size / 2.)).h(px(30.));
            match kind {
                0 => div().w(px(size)).h(px(40.)),
                1 => div().w_full().h(px(size)),
                2 => div().flex().flex_wrap().w_full().children([item(), item(), item()]),
                _ => div().w(relative(1.)).h(px(20.)).pl(px(size / 2.)),
            }
            .debug_selector(move || name)
        }
        fn build(shape: Shape, handles: &[ScrollHandle; 3]) -> Frame {
            let handles = handles.clone();
            frame(move |_| {
                let inner = (0..2).map(|i| {
                    let (height, kind, size) = shape.inner[i];
                    let inner = scroller(["a", "b"][i], &handles[i + 1], BARS)
                        .w_full()
                        .debug_selector(move || format!("inner {i}"))
                        .child(content(kind, size, format!("content {i}")));
                    if height > 0. { inner.h(px(height)) } else { inner }
                });
                let outer = scroller("outer", &handles[0], BARS)
                    .size_full()
                    .debug_selector(|| "outer".into())
                    .children(inner)
                    .child(content(1, shape.sibling, "sibling".into()));
                let (width, height) = shape.space;
                let space = div().w(px(width)).h(px(height)).child(outer);
                div().child(space).into_any_element()
            })
        }

        // xorshift: the same shapes in every run.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut pick = |from: &[f32]| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            from[(state >> 20) as usize % from.len()]
        };
        for _ in 0..40 {
            let mut shape = Shape {
                space: (100., 100.),
                inner: [(0., 0, 88.), (40., 2, 96.)],
                sibling: 20.,
            };
            let handles: [ScrollHandle; 3] = Default::default();
            let mut frames = Vec::new();
            for _ in 0..25 {
                let ix = pick(&[0., 1.]) as usize;
                match pick(&[0., 1., 2., 3., 4., 5.]) as usize {
                    0 => shape.space.0 = pick(&[80., 90., 95., 100., 110.]),
                    1 => shape.space.1 = pick(&[60., 100., 120., 150., 200.]),
                    2 => shape.inner[ix].0 = pick(&[0., 0., 35., 50., 80.]),
                    3 => shape.inner[ix].1 = pick(&[0., 1., 2., 3.]) as usize,
                    4 => shape.inner[ix].2 = pick(&[30., 60., 85., 88., 92., 96., 120.]),
                    _ => shape.sibling = pick(&[0., 20., 40., 60., 120.]),
                }
                frames.push(build(shape, &handles));
            }
            assert_frames_match_uncached(cx, frames);
        }
    }

    /// A cached box has the height it was measured at, in the narrower space beside a gutter. That
    /// can't show the gutter isn't needed, so the gutter stays until the box is measured again.
    #[crate::test]
    fn a_cached_box_holds_its_gutter(cx: &mut TestAppContext) {
        let handle = ScrollHandle::new();
        let with = |cached: bool, height: f32| {
            boxed(&handle, BARS, move |b| {
                // Its own style changes too.
                let b = b.pb(px(height / 100.));
                let mut piece = child(relative(1.), 60.);
                if cached {
                    piece = child(px(90.), 60.);
                    piece.style().exact_width = Some(px(90.));
                }
                b.child(piece).child(div().h(px(height)))
            })
        };
        let frames = vec![
            with(false, 200.),
            with(true, 200.),
            with(true, 201.),
            with(true, 20.),
            with(false, 20.),
        ];
        let seen = draw(cx, &handle, frames);
        let got: Vec<f32> = seen.iter().map(|s| s.gutters.width.into()).collect();
        assert_eq!(got, [10., 10., 10., 10., 0.]);
        // And it costs no pass.
        assert_eq!([seen[1].passes, seen[2].passes], [1, 1]);
    }

    /// `measure_subtree` settles for the size it tries and leaves the frame's gutters.
    #[crate::test]
    fn measuring_a_subtree_settles_its_gutters(cx: &mut TestAppContext) {
        struct Measured {
            child: AnyElement,
            /// The size measured, and the gutters after it.
            seen: Rc<Cell<(Size<Pixels>, Size<Pixels>)>>,
        }
        impl Element for Measured {
            type RequestLayoutState = LayoutId;
            type PrepaintState = ();
            fn id(&self) -> Option<ElementId> {
                None
            }
            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }
            fn request_layout(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                window: &mut Window,
                cx: &mut App,
            ) -> (LayoutId, LayoutId) {
                let id = self.child.request_layout(window, cx);
                (id, id)
            }
            fn prepaint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                id: &mut LayoutId,
                window: &mut Window,
                cx: &mut App,
            ) {
                self.child.prepaint(window, cx);
                let space = size(
                    AvailableSpace::Definite(px(100.)),
                    AvailableSpace::MinContent,
                );
                let measured = window.measure_subtree(*id, space, cx);
                self.seen.set((measured, window.layout_gutters(*id)));
            }
            fn paint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                _: &mut LayoutId,
                _: &mut (),
                window: &mut Window,
                cx: &mut App,
            ) {
                self.child.paint(window, cx);
            }
        }

        let handle = ScrollHandle::new();
        let seen = Rc::new(Cell::new(Default::default()));
        let build = || {
            let (handle, seen) = (handle.clone(), seen.clone());
            frame(move |_| {
                // 100 px high here: a gutter. On its own it is as high as its content.
                let child = scroller("box", &handle, BARS)
                    .w(px(100.))
                    .h_full()
                    .child(child(relative(1.), 150.))
                    .into_any_element();
                let seen = seen.clone();
                div()
                    .child(div().h(px(100.)).child(Measured { child, seen }))
                    .into_any_element()
            })
        };
        for frame in draw(cx, &handle, vec![build(), build(), build()]) {
            assert_eq!(frame.gutters, gutters(10., 0.));
            assert_eq!(frame.child.size.width, px(90.));
        }
        assert_eq!(seen.get(), (size(px(100.), px(150.)), gutters(10., 0.)));
    }

    #[test]
    fn border_widths_to_taffy_use_stroke_snapping() {
        let border_widths = Edges {
            top: Pixels(0.0).into(),
            right: Pixels(0.4).into(),
            bottom: Pixels(0.5).into(),
            left: Pixels(1.6).into(),
        };
        let taffy_border = border_widths_to_taffy(&border_widths, Pixels(16.0), 1.0);

        assert_eq!(
            taffy_border.top,
            taffy::style::LengthPercentage::length(0.0)
        );
        assert_eq!(
            taffy_border.right,
            taffy::style::LengthPercentage::length(1.0)
        );
        assert_eq!(
            taffy_border.bottom,
            taffy::style::LengthPercentage::length(1.0)
        );
        assert_eq!(
            taffy_border.left,
            taffy::style::LengthPercentage::length(2.0)
        );
    }
}
