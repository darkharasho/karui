//! Cached pieces: page subtrees drawn as GPUI cached views (`Entity::cached`), so a frame reuses
//! what an untouched subtree drew instead of building it again.
//!
//! Which nodes root a piece is the [`PiecePolicy`]'s call: by default ([`PiecePolicy::Auto`])
//! each element child of an element with [`LIST_MIN`] or more element children
//! ([`is_piece_root`]), the boundary Task 8's checkpoint chose. The builder
//! hands such a node to [`Pieces::element`] instead of building it, with what the node inherits
//! from its ancestors ([`PieceInput`]). A piece is drawn:
//! - uncached (measured in its parent's layout, R11) when it is dirty, has no size yet, its input
//!   changed, its parent's width changed, it was not drawn in the last frame, or it animates;
//! - otherwise cached at its last measured size, in a box that takes the root's place in its
//!   parent (its margins, position and flex part); inside it the root fills the box.
//!
//! GPUI renders the window's root view on every draw; a piece renders later in the same draw (in
//! the layout, uncached, or the prepaint, cached, when GPUI misses its cache) with a [`Builder`]
//! of its own that borrows the host core again (`WindowView::render_piece`). What a piece built is
//! kept in its [`Record`]: its nodes, their bounds relative to the piece's origin, its hit list,
//! its fixed boxes (which the root's overlay draws) and its children pieces.
//!
//! A piece is dirty when a node it built is touched by a batch (or, for a new node, its nearest
//! piece ancestor), when its node states change, when view state of a node in it changes (a
//! control, a select, a finished image, a scroll), and when a page-wide input cascades (theme
//! variables, root attributes, page listeners), when a resize crosses a breakpoint or changes
//! the size of a piece that follows the window, and when the hover of a `group` outside it that
//! its `group-hover:` styles follow changes (docs/notes/pieces.md lists every input). Marking a
//! piece dirty marks the pieces around it too: a reused outer piece would replay the inner one's
//! old drawing.
//!
//! In a frame where a piece is reused, its recorders and builder do not run. So the per-frame
//! state that forgets what a frame did not build (text fields, focus handles, controls, selects,
//! animations, scroll handles, images) counts every node of the frame's pieces as
//! built, and once the frame is laid out a reused piece's nodes are put back into `drawn` and
//! `last_bounds` from its record (`Fixup`), before the layout store is published.
//!
//! Task 12 note: stock GPUI reuses a cached view only at the same absolute bounds and content mask
//! (vendor/gpui/src/view.rs, the cache key check), so a piece that moved is rendered again.
//!
//! Left out: a piece that opens a selection block or holds a Markdown document is built inline
//! from then on (their per-frame state is rebuilt by every frame); a piece root met inside a
//! selection block, or by a `list-disc` item waiting for its marker, is built inline too.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, DefiniteLength, Element, ElementId, Entity, EntityId, GlobalElementId, InspectorElementId,
    LayoutId, Length, Pixels, Size, StyleRefinement, WeakEntity, Window, div, px, relative,
};
use karui_tree::{Cascade, Decl, EventMask, Node, NodeKind, Overflow, Position, Tree};

use crate::commands::PageKey;
use crate::stacking::HitSlot;
use crate::view::{Inherited, ScrollHandles, WindowView};

/// The nodes of the frame's reused pieces, shared with the per-frame prunes (which count them as
/// built) instead of copied into each one's set.
pub(crate) type Kept = Rc<HashSet<u64>>;

/// Which nodes root a piece.
#[derive(Clone, Debug, Default)]
pub(crate) enum PiecePolicy {
    /// None: the whole page is built every frame.
    #[default]
    None,
    /// These nodes (tests).
    Roots(HashSet<u64>),
    /// The items of long lists ([`is_piece_root`]); `WindowView::new`'s default.
    Auto,
}

impl PiecePolicy {
    /// The policy a new window starts with: `Auto`. Test builds can set `KARUI_PIECES` to `none`
    /// or `auto` (ruling F19).
    pub(crate) fn initial() -> PiecePolicy {
        #[cfg(feature = "test-support")]
        if let Ok(value) = std::env::var("KARUI_PIECES") {
            match value.as_str() {
                "none" => return PiecePolicy::None,
                "auto" => return PiecePolicy::Auto,
                other => panic!("KARUI_PIECES is none or auto, not {other:?}"),
            }
        }
        PiecePolicy::Auto
    }
}

/// How many element children make an element's children pieces (Task 8, decision 3: HML's game
/// grid, whose cards are about 97% of the nodes a frame builds).
pub(crate) const LIST_MIN: usize = 24;

/// Whether element `id`, whose style is `decl`, roots a piece under [`PiecePolicy::Auto`]: an
/// element child of an element with at least [`LIST_MIN`] element children (text children do not
/// count). Not a text field (already its own entity), a scroll container (its content moves on
/// every scroll, so it would never be reused), a hidden node or a fixed box (drawn by the
/// overlay): those are built in place. A list inside a piece makes its own items pieces.
pub(crate) fn is_piece_root(tree: &Tree, id: u64, decl: &Decl) -> bool {
    let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(id) else { return false };
    if props.hidden || crate::controls::text_mode(tag, props).is_some() {
        return false;
    }
    if decl.position == Some(Position::Fixed) || scrolls(decl) {
        return false;
    }
    let Some(parent) = tree.parent(id) else { return false };
    let element = |child: &&u64| matches!(tree.node(**child), Some(Node { kind: NodeKind::Element { .. }, .. }));
    tree.children(parent).iter().filter(element).take(LIST_MIN).count() >= LIST_MIN
}

/// Whether element `id`, whose style is `decl`, can root a piece at all: not a text field, a
/// scroll container, a hidden node or a fixed box (see [`is_piece_root`]).
pub(crate) fn can_root(tree: &Tree, id: u64, decl: &Decl) -> bool {
    let Some(Node { kind: NodeKind::Element { tag, props }, .. }) = tree.node(id) else { return false };
    !props.hidden
        && crate::controls::text_mode(tag, props).is_none()
        && decl.position != Some(Position::Fixed)
        && !scrolls(decl)
}

/// Whether `decl` makes a scroll container.
fn scrolls(decl: &Decl) -> bool {
    [decl.overflow_x, decl.overflow_y].into_iter().flatten().any(Overflow::scrolls)
}

/// What a piece's render reads from outside its subtree: when it differs from the last render's,
/// the piece is drawn again.
#[derive(Clone, PartialEq)]
pub(crate) struct PieceInput {
    pub(crate) inherited: Inherited,
    /// Bumped when the page's colour variables change.
    pub(crate) vars_gen: u64,
    /// Bumped when the window width crosses a breakpoint some class uses, or the root attributes
    /// or the page listeners change (see [`PageState`]).
    pub(crate) page_state_gen: u64,
    /// The ancestors' horizontal padding, as the builder passes it down.
    pub(crate) pad: f32,
    pub(crate) parent_flex: Option<gpui::FlexDirection>,
    /// The top border its parent's `divide-y` gives the root (none for the first child).
    pub(crate) divider: Option<(f32, Option<karui_tree::Color>)>,
}

/// Compares piece inputs. The inherited text style is compared deeply only once per pair of
/// styles: a list's items share their parent's style (one `Rc`), and their records share last
/// frame's, so the other items of the list compare two pointers. The pair is held, so neither
/// address can be reused by another style while it is remembered.
#[derive(Default)]
pub(crate) struct TextMemo {
    last: RefCell<Option<(Rc<gpui::TextStyleRefinement>, Rc<gpui::TextStyleRefinement>, bool)>>,
}

impl TextMemo {
    fn same_input(&self, old: &PieceInput, new: &PieceInput) -> bool {
        old.vars_gen == new.vars_gen
            && old.page_state_gen == new.page_state_gen
            && old.pad == new.pad
            && old.parent_flex == new.parent_flex
            && old.divider == new.divider
            && old.inherited.same_but_text(&new.inherited)
            && self.same_text(old.inherited.text_style(), new.inherited.text_style())
    }

    fn same_text(&self, a: &Rc<gpui::TextStyleRefinement>, b: &Rc<gpui::TextStyleRefinement>) -> bool {
        if Rc::ptr_eq(a, b) {
            return true;
        }
        let mut last = self.last.borrow_mut();
        if let Some((x, y, same)) = &*last
            && Rc::ptr_eq(x, a)
            && Rc::ptr_eq(y, b)
        {
            return *same;
        }
        let same = **a == **b;
        *last = Some((a.clone(), b.clone(), same));
        same
    }
}

/// How a piece is drawn this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// In its parent's layout, so its size is measured.
    #[default]
    Measure,
    /// GPUI's cached view at the last measured size.
    Cached,
}

/// What the view keeps about one piece.
#[derive(Default)]
pub(crate) struct Record {
    pub(crate) input: Option<PieceInput>,
    pub(crate) mode: Mode,
    /// The piece whose render placed this one (`None`: the root's).
    pub(crate) parent_piece: Option<u64>,
    /// The nodes its last render built (its children pieces' are theirs).
    pub(crate) nodes: HashSet<u64>,
    /// Other ids its last render kept state for (a Markdown document's images).
    pub(crate) extra: HashSet<u64>,
    /// The pieces its last render placed.
    pub(crate) children: Vec<u64>,
    /// Where its nodes and children pieces were drawn, relative to its origin.
    pub(crate) bounds: HashMap<u64, Bounds<Pixels>>,
    /// Its root's size when last measured.
    pub(crate) size: Option<Size<Pixels>>,
    /// The root's part in its parent's layout (margins, position, flex), for the cached box.
    pub(crate) outer: Option<StyleRefinement>,
    /// The root's tree parent, and its [`inner_size`] when the piece was last measured.
    pub(crate) parent_node: Option<u64>,
    pub(crate) parent_size: Option<Size<Pixels>>,
    /// The parent can stretch the root on its cross axis (a flex row or a grid): the cached box
    /// leaves its height to the row (see `content`), and siblings that change size re-measure it.
    pub(crate) watch_height: bool,
    /// The root's intrinsic height when last measured: its subtree laid out on its own at its
    /// width, unstretched (see [`Probe`]). The cached box's minimum height, so the row's stretch
    /// applies and a row that loses its tallest item shrinks. `None`: the box keeps the
    /// measured height.
    pub(crate) content: Option<f32>,
    /// The root's own style leaves its height to its content (see [`height_free`]).
    pub(crate) free: bool,
    /// The root's size does not follow its parent's (see [`fixed_size`]): a parent that changes
    /// width leaves it as measured.
    pub(crate) sized: bool,
    /// A length in it read the window size (`vw`, `vh`): a resize measures it again.
    pub(crate) viewport: bool,
    /// The `group` nodes outside it whose hover its `group-hover:` styles follow.
    pub(crate) groups: HashSet<u64>,
    pub(crate) hits: Vec<HitSlot>,
    /// Its `position: fixed` boxes, for the root's overlay.
    pub(crate) fixed: Vec<(u64, i32, Inherited)>,
    /// The frame it last rendered in, and the last it was placed in.
    pub(crate) rendered: Option<u64>,
    pub(crate) placed: Option<u64>,
    /// Rendered since the last frame began: its bounds are read at the next one.
    pub(crate) finalize: bool,
    /// What runs in it: a piece whose running values move or size a node is measured each
    /// frame; one that only repaints stays cached and asks for paint-only frames (Task 13).
    pub(crate) animating: crate::animate::PieceRun,
    /// Built inline from now on (see the module docs).
    pub(crate) inline: bool,
    /// The root's intrinsic height at its last probe (see [`Probe`]), unsnapped.
    pub(crate) own: Option<f32>,
    /// The root's size when last measured, before GPUI snapped it to device pixels (see
    /// [`Probe`]). The cached box takes it, so the layout around the box is the one the measured
    /// piece gave: a snapped box would move what follows it by a fraction of a pixel, enough to
    /// move pieces below it to another pixel and render them again.
    pub(crate) exact: Option<Size<Pixels>>,
    /// The origin its nodes' bounds were last put back at by [`Fixup`], and its render count then.
    pub(crate) restored: Option<(gpui::Point<Pixels>, u64)>,
    /// How many times it rendered (tests), and how many of those were measured.
    pub(crate) renders: u64,
    pub(crate) measures: u64,
}

/// One piece's GPUI entity: its render builds the subtree through the window's view.
pub(crate) struct Piece {
    root: u64,
    view: WeakEntity<WindowView>,
}

impl Render for Piece {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.root;
        self.view.update(cx, |view, cx| view.render_piece(root, window, cx)).unwrap_or_else(|_| div().into_any_element())
    }
}

/// What the page-state generation follows: what the style variants read from the page (focus
/// and the input modality are not page-wide: see `restyled` in [`Pieces::begin_frame`]). The window width counts only through the band between the breakpoints the
/// classes use ([`StyleTable::width_band`](karui_tree::StyleTable::width_band)): a resize inside
/// a band restyles nothing, and measures again only the pieces whose size follows the window
/// (see [`Pieces::begin_frame`]).
#[derive(Clone, PartialEq)]
struct PageState {
    band: usize,
    root_attrs: BTreeMap<String, String>,
    listeners: EventMask,
}

/// The window's pieces.
#[derive(Default)]
pub(crate) struct Pieces {
    pub(crate) policy: PiecePolicy,
    by_root: HashMap<u64, Entity<Piece>>,
    /// Shared with the frame's layout fix-up (see [`Fixup`]).
    pub(crate) records: Rc<RefCell<HashMap<u64, Record>>>,
    /// The piece that built each node.
    owner: HashMap<u64, u64>,
    /// Pieces to draw uncached next (shared with the recorders).
    pub(crate) dirty: Rc<RefCell<HashSet<u64>>>,
    /// Touched nodes not yet mapped to their pieces (that needs the tree).
    pending: Vec<u64>,
    pending_cascade: Cascade,
    /// The frame being built (bumped by each root render).
    pub(crate) frame: u64,
    page: Option<PageKey>,
    vars: usize,
    pub(crate) vars_gen: u64,
    page_state: Option<PageState>,
    pub(crate) page_state_gen: u64,
    viewport: Option<(f32, f32)>,
    /// Each measured piece root's unsnapped size and, if probed, its intrinsic height, written by
    /// its [`Probe`] in prepaint.
    pub(crate) intrinsic: Rc<RefCell<HashMap<u64, Probed>>>,
    /// The last two inherited text styles found equal or not (see [`TextMemo`]).
    text_memo: TextMemo,
    /// Bumped whenever a record's nodes may have changed (a piece rendered, or pieces dropped).
    records_gen: u64,
    /// The last [`Pieces::kept`]: its `records_gen`, live roots and ids.
    kept_cache: RefCell<Option<(u64, Vec<u64>, Kept, Rc<Vec<u64>>)>>,
    /// The boxes with an `auto` scrollbar as last drawn (shared with the fix-up).
    gutters: Rc<RefCell<HashMap<u64, Gutters>>>,
    /// How long the last layout fix-up took (the frame profile's `pieces`).
    pub(crate) fixup_time: Rc<std::cell::Cell<std::time::Duration>>,
}

impl Pieces {
    pub(crate) fn new(policy: PiecePolicy) -> Pieces {
        Pieces { policy, ..Pieces::default() }
    }

    /// Whether pieces are in use at all (with none, the view builds as it always did).
    pub(crate) fn active(&self) -> bool {
        !matches!(self.policy, PiecePolicy::None) || !self.by_root.is_empty()
    }

    /// Whether node `id` roots a piece (built inline when its last render asked to be). `auto`
    /// answers for [`PiecePolicy::Auto`]; `animated`, whether the node animates (Task 13: a
    /// running animation or transition makes its node a piece root, under any policy but
    /// `None`, so its frames draw it alone).
    pub(crate) fn is_root(&self, id: u64, auto: impl FnOnce() -> bool, animated: impl FnOnce() -> bool) -> bool {
        let chosen = match &self.policy {
            PiecePolicy::None => false,
            PiecePolicy::Roots(roots) => roots.contains(&id) || animated(),
            PiecePolicy::Auto => auto() || animated(),
        };
        chosen && !self.records.borrow().get(&id).is_some_and(|r| r.inline)
    }

    /// Whether node `id` has a piece now.
    pub(crate) fn has_piece(&self, id: u64) -> bool {
        self.by_root.contains_key(&id)
    }

    /// The roots that have a piece, sorted.
    pub(crate) fn roots(&self) -> Vec<u64> {
        let mut roots: Vec<u64> = self.by_root.keys().copied().collect();
        roots.sort_unstable();
        roots
    }

    /// Whether a piece built node `id`.
    pub(crate) fn owns(&self, id: u64) -> bool {
        self.owner.contains_key(&id)
    }

    /// A batch touched these nodes and page-wide inputs: their pieces are drawn again.
    pub(crate) fn invalidate(&mut self, touched: &[u64], cascade: Cascade) {
        if !self.active() {
            return;
        }
        self.pending.extend_from_slice(touched);
        self.pending_cascade.insert(cascade);
    }

    /// View state of these nodes changed (a control, a select, an image, a scroll): the pieces
    /// that built them are drawn again.
    pub(crate) fn mark_nodes(&mut self, ids: &[u64]) {
        for id in ids {
            if let Some(piece) = self.owner.get(id).copied() {
                self.mark(piece);
            }
        }
    }

    /// Piece `root` and every piece around it are drawn again.
    fn mark(&self, root: u64) {
        self.marker().mark(root);
    }

    /// Marks pieces dirty from outside the view (a recorder that finds a piece stale).
    pub(crate) fn marker(&self) -> Marker {
        Marker { records: self.records.clone(), dirty: self.dirty.clone() }
    }

    /// The start of a root render: a new page drops every piece; the touched nodes go to their
    /// pieces; pieces whose root is gone are dropped; what the pieces rendered last frame is read
    /// back from its layout; the page-wide generations follow their inputs. `restyled`: nodes
    /// whose GPUI state styles changed (focus, the input modality).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_frame(
        &mut self,
        page: Option<PageKey>,
        tree: &Tree,
        viewport: (f32, f32),
        band: usize,
        restyled: &[u64],
        bounds: &RefCell<HashMap<u64, Bounds<Pixels>>>,
        scroll: &ScrollHandles,
        drawn: &RefCell<HashSet<u64>>,
    ) {
        self.frame += 1;
        if self.page != page {
            self.page = page;
            self.records_gen += 1;
            self.by_root.clear();
            self.records.borrow_mut().clear();
            self.owner.clear();
            self.dirty.borrow_mut().clear();
            self.pending.clear();
            self.pending_cascade = Cascade::default();
        }
        self.prune(tree);
        // Touched nodes: the piece that built each, else (a new node) its nearest piece ancestor.
        let pending = std::mem::take(&mut self.pending);
        self.mark_predicted(&pending, tree);
        self.check_scrollbars(&pending, tree, &scroll.borrow());
        for id in pending {
            let piece = self.owner.get(&id).copied().or_else(|| {
                let mut at = Some(id);
                while let Some(node) = at {
                    if self.by_root.contains_key(&node) {
                        return Some(node);
                    }
                    at = tree.parent(node);
                }
                None
            });
            if let Some(piece) = piece {
                self.mark(piece);
            }
        }
        let cascade = std::mem::take(&mut self.pending_cascade);
        let vars = std::sync::Arc::as_ptr(tree.vars()) as usize;
        if vars != self.vars {
            self.vars = vars;
            self.vars_gen += 1;
        }
        // Nodes whose GPUI state styles changed (focus, the input modality): their pieces, and
        // the pieces whose `group-hover:` follows one of them, are drawn again.
        for &id in restyled {
            if let Some(piece) = self.owner.get(&id).copied() {
                self.mark(piece);
            }
            self.marker().mark_group_users(id);
        }
        let state = PageState { band, root_attrs: tree.root_attrs().clone(), listeners: tree.listeners() };
        if self.page_state.as_ref() != Some(&state) {
            self.page_state = Some(state);
            self.page_state_gen += 1;
        }
        // A resize: the pieces whose size follows the window are measured in its frame (the
        // others keep their size; GPUI's refresh draws them again at it).
        if self.viewport.replace(viewport).is_some_and(|old| old != viewport) {
            let follow: Vec<u64> = self.records.borrow().iter().filter(|(_, r)| !r.sized || r.viewport).map(|(root, _)| *root).collect();
            for root in follow {
                self.mark(root);
            }
        }
        if !cascade.is_empty() {
            self.dirty.borrow_mut().extend(self.by_root.keys().copied());
        }
        // What the pieces that rendered last frame drew, relative to their origins.
        let (bounds, scroll, drawn) = (bounds.borrow(), scroll.borrow(), drawn.borrow());
        let mut intrinsic = self.intrinsic.borrow_mut();
        let mut resized_parents = Vec::new();
        for (root, rec) in self.records.borrow_mut().iter_mut() {
            let (exact, measured) = intrinsic.remove(root).map_or((None, None), |p| (Some(p.exact), p.own));
            if !std::mem::take(&mut rec.finalize) {
                continue;
            }
            let Some(origin) = bounds.get(root).filter(|_| drawn.contains(root)).copied() else {
                rec.size = None;
                continue;
            };
            rec.bounds = rec
                .nodes
                .iter()
                .chain(&rec.children)
                .filter(|id| drawn.contains(id))
                .filter_map(|id| bounds.get(id).map(|b| (*id, Bounds { origin: b.origin - origin.origin, size: b.size })))
                .collect();
            if rec.mode == Mode::Measure {
                let old = rec.size.replace(origin.size);
                rec.parent_size = tree.parent(*root).and_then(|p| inner_size(p, &bounds, &scroll));
                rec.exact = exact;
                // Its own height, unless its box is shorter (a `max-height`).
                let height = exact.map_or(f32::from(origin.size.height), |e| f32::from(e.height));
                rec.content = measured.filter(|_| rec.watch_height && rec.free).map(|own| own.min(height));
                // Its size snaps to whole pixels at its position, so a piece that moved can come
                // out a pixel taller or shorter with nothing in it changed. What counts: a width
                // change of more than a pixel (it changes its row siblings' share of a flex row or
                // a content-sized grid row, so their wrapped heights), and a height change: with
                // a probe, of its unsnapped height by more than half a pixel (its siblings' boxes
                // follow the row's stretch either way); without one, of its box by more than a
                // pixel.
                let prev_own = std::mem::replace(&mut rec.own, measured.filter(|_| rec.watch_height));
                let wider = old.is_some_and(|old| (old.width - origin.size.width).abs() > px(1.));
                let taller = old.is_some_and(|old| match (prev_own, rec.own) {
                    (Some(a), Some(b)) => (a - b).abs() > 0.5,
                    _ => (old.height - origin.size.height).abs() > px(1.),
                });
                if (wider || taller) && rec.watch_height {
                    resized_parents.extend(rec.parent_node.map(|p| (p, *root, wider)));
                }
            }
        }
        drop(intrinsic);
        // A piece that changed size in a flex row may change its siblings' share of the row, one
        // that changed width in a grid may change its siblings' widths (content-sized columns),
        // and one in a grid row the height of siblings whose box keeps its measured height.
        if !resized_parents.is_empty() {
            let siblings: Vec<u64> = self
                .records
                .borrow()
                .iter()
                .filter(|(root, rec)| {
                    let mut beside = resized_parents.iter().filter(|(p, r, _)| rec.parent_node == Some(*p) && r != *root).peekable();
                    if !rec.watch_height || beside.peek().is_none() {
                        return false;
                    }
                    beside.any(|(_, _, wider)| *wider)
                        || rec.input.as_ref().is_some_and(|i| matches!(i.parent_flex, Some(gpui::FlexDirection::Row | gpui::FlexDirection::RowReverse)))
                        || match (rec.content, rec.size) {
                            (Some(c), Some(size)) => c >= f32::from(size.height) - 0.5,
                            _ => true,
                        }
                })
                .map(|(root, _)| *root)
                .collect();
            for root in siblings {
                self.mark(root);
            }
        }
    }

    /// The page update predicts these pieces change size: they are measured in this frame, not
    /// laid out at their cached size. A touched node that is a piece root's tree parent re-measures
    /// that piece; a touched node, or one of its ancestors up to the piece it is in, that sits in a
    /// flex row or a grid re-measures the pieces beside it (a card added to or removed from a
    /// grid, a sibling's text that grows). Changes inside a piece stop at its root: they reach
    /// their own piece, and its row siblings follow its height through their boxes (see
    /// [`Record::content`]).
    fn mark_predicted(&self, touched: &[u64], tree: &Tree) {
        let records = self.records.borrow();
        let mut under: HashMap<u64, Vec<(u64, bool)>> = HashMap::new();
        for (root, rec) in records.iter() {
            if let Some(parent) = rec.parent_node {
                under.entry(parent).or_default().push((*root, rec.watch_height));
            }
        }
        if under.is_empty() {
            return;
        }
        let mut marks = Vec::new();
        for &id in touched {
            if tree.node(id).is_none() {
                continue;
            }
            if let Some(kids) = under.get(&id) {
                marks.extend(kids.iter().map(|(root, _)| *root));
            }
            let mut at = id;
            loop {
                let is_root = records.contains_key(&at);
                if !is_root && self.owner.contains_key(&at) {
                    break;
                }
                let Some(parent) = tree.parent(at) else { break };
                if let Some(kids) = under.get(&parent) {
                    marks.extend(kids.iter().filter(|(root, watch)| *watch && *root != at).map(|(root, _)| *root));
                }
                if is_root {
                    break;
                }
                at = parent;
            }
        }
        drop(records);
        for root in marks {
            self.mark(root);
        }
    }

    /// Measures the pieces in a box whose scrollbar may not be needed any more, in this frame:
    /// those the last fix-up asked for, and those in a box the page update changed something in. (If
    /// the box's content was far too long until this update, the fix-up finds it, a frame later.)
    /// See [`Gutters`].
    fn check_scrollbars(&self, touched: &[u64], tree: &Tree, scroll: &HashMap<u64, gpui::ScrollHandle>) {
        let mut gutters = self.gutters.borrow_mut();
        gutters.retain(|id, _| tree.node(*id).is_some() && scroll.get(id).is_some_and(|h| h.has_auto_gutters()));
        let mut changed = HashSet::new();
        let mut looked_up = HashMap::new();
        for (&id, handle) in scroll.iter().filter(|(id, h)| h.has_auto_gutters() && tree.node(**id).is_some()) {
            let new = !gutters.contains_key(&id);
            let gutter = gutters.entry(id).or_default();
            gutter.pieces = None;
            if gutter.check || !Room::of(handle).surely_overflows() {
                looked_up.insert(id, (Vec::new(), new));
            }
        }
        if looked_up.is_empty() {
            return;
        }
        for &id in touched {
            let mut at = Some(id);
            while let Some(node) = at {
                if looked_up.contains_key(&node) {
                    changed.insert(node);
                }
                at = tree.parent(node);
            }
        }
        let records = self.records.borrow();
        for (&root, _) in records.iter().filter(|(_, rec)| !rec.sized) {
            let mut at = tree.parent(root);
            while let Some(node) = at {
                if let Some((pieces, _)) = looked_up.get_mut(&node) {
                    pieces.push(root);
                }
                at = tree.parent(node);
            }
        }
        let mut marks = Vec::new();
        for (id, (pieces, new)) in looked_up {
            let gutter = gutters.get_mut(&id).expect("entered above");
            if new && pieces.iter().all(|p| records[p].mode == Mode::Measure) {
                // It came with every piece measured.
                gutter.needed[0] = Some(Room::of(&scroll[&id]));
            }
            if std::mem::take(&mut gutter.check) || changed.contains(&id) {
                marks.extend(&pieces);
            }
            gutter.pieces = Some(pieces);
        }
        drop(records);
        for root in marks {
            self.mark(root);
        }
    }

    /// Drops the pieces whose root is gone from `tree`, and those the last frame did not place
    /// (a list that fell under [`LIST_MIN`] items builds them in place; placed again, a piece is
    /// measured anyway).
    pub(crate) fn prune(&mut self, tree: &Tree) {
        let frame = self.frame;
        let records = self.records.borrow();
        let gone: Vec<u64> = self
            .by_root
            .keys()
            .copied()
            .filter(|id| tree.node(*id).is_none() || records.get(id).is_some_and(|r| r.placed.is_some_and(|p| p + 1 < frame)))
            .collect();
        drop(records);
        if gone.is_empty() {
            return;
        }
        self.records_gen += 1;
        let mut records = self.records.borrow_mut();
        for root in &gone {
            self.by_root.remove(root);
            records.remove(root);
            self.dirty.borrow_mut().remove(root);
        }
        self.owner.retain(|_, piece| records.contains_key(piece));
    }

    /// Piece `root` as an element of its parent: uncached when it must be measured, else cached at
    /// its size. `parent` is the piece placing it; `parent_node` the root's tree parent, which was
    /// `parent_size` last frame; `watch_height`: see [`Record::watch_height`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn element(
        &mut self,
        root: u64,
        input: PieceInput,
        parent: Option<u64>,
        parent_node: Option<u64>,
        parent_size: Option<Size<Pixels>>,
        watch_height: bool,
        cx: &mut Context<WindowView>,
    ) -> AnyElement {
        let entity = match self.by_root.get(&root) {
            Some(entity) => entity.clone(),
            None => {
                let view = cx.entity().downgrade();
                let entity = cx.new(|_| Piece { root, view });
                self.by_root.insert(root, entity.clone());
                entity
            }
        };
        let frame = self.frame;
        let dirty = self.dirty.borrow_mut().remove(&root);
        let mut records = self.records.borrow_mut();
        let rec = records.entry(root).or_default();
        let changed = rec.input.as_ref().is_none_or(|old| !self.text_memo.same_input(old, &input));
        let was_placed = rec.placed.is_some_and(|p| p + 1 >= frame);
        let resized = !rec.sized && parent_size.zip(rec.parent_size).is_some_and(|(now, then)| parent_changed(now, then));
        let measure = dirty || changed || !was_placed || resized || rec.animating.layout || rec.size.is_none() || rec.outer.is_none();
        rec.input = Some(input);
        rec.parent_piece = parent;
        rec.parent_node = parent_node;
        rec.watch_height = watch_height;
        rec.placed = Some(frame);
        match (measure, rec.size, rec.outer.clone()) {
            (false, Some(size), Some(mut style)) => {
                rec.mode = Mode::Cached;
                // The unsnapped sizes, where known (see `Record::exact`). An exact width says that
                // it followed the parent's (GPUI makes no new scrollbar for it, and keeps one there is).
                style.size.width = Some(size.width.into());
                style.exact_width = rec.exact.filter(|_| !rec.sized).map(|e| e.width);
                // Where the row stretches it, the box sizes from the content and the row's stretch.
                match rec.content.filter(|_| watch_height) {
                    Some(content) => {
                        style.min_size.height = Some(px(content).into());
                        style.exact_min_height = Some(px(content));
                    }
                    None => {
                        style.size.height = Some(size.height.into());
                        style.exact_height = rec.exact.map(|e| e.height);
                    }
                }
                entity.cached(style).into_any_element()
            }
            _ => {
                rec.mode = Mode::Measure;
                entity.into_any_element()
            }
        }
    }

    /// The frame's pieces: those the root placed and, through the records, every piece inside
    /// them (a reused piece's children are reused with it). Each is marked placed this frame.
    pub(crate) fn live(&self, placed: &[u64]) -> Vec<u64> {
        let mut records = self.records.borrow_mut();
        let mut out = Vec::new();
        let mut queue: Vec<u64> = placed.to_vec();
        let mut seen = HashSet::new();
        while let Some(root) = queue.pop() {
            if !seen.insert(root) {
                continue;
            }
            out.push(root);
            if let Some(rec) = records.get_mut(&root) {
                rec.placed = Some(self.frame);
                queue.extend(rec.children.iter().copied());
            }
        }
        out
    }

    /// Every id the `live` pieces keep state for. Built again only when the live pieces or what
    /// one of them recorded changed: on a frame that reuses every piece it is the last frame's.
    /// With it, the `live` pieces that have never rendered: what is inside them is built later
    /// in this draw, after the root's prunes.
    pub(crate) fn kept(&self, live: &[u64]) -> (Kept, Rc<Vec<u64>>) {
        let mut cache = self.kept_cache.borrow_mut();
        if let Some((generation, roots, kept, unbuilt)) = &*cache
            && *generation == self.records_gen
            && roots.as_slice() == live
        {
            return (kept.clone(), unbuilt.clone());
        }
        let records = self.records.borrow();
        let mut kept = HashSet::new();
        let mut unbuilt = Vec::new();
        for root in live {
            // The root too: a piece placed for the first time builds it later in the draw, and its
            // state (an animation's, say) must outlive the root's prunes.
            kept.insert(*root);
            if records.get(root).is_none_or(|rec| rec.renders == 0) {
                unbuilt.push(*root);
            }
            if let Some(rec) = records.get(root) {
                kept.extend(rec.nodes.iter().copied());
                kept.extend(rec.extra.iter().copied());
            }
        }
        let (kept, unbuilt) = (Rc::new(kept), Rc::new(unbuilt));
        *cache = Some((self.records_gen, live.to_vec(), kept.clone(), unbuilt.clone()));
        (kept, unbuilt)
    }

    /// The fixed boxes of the `live` pieces, for the root's overlay.
    pub(crate) fn fixed_of(&self, live: &[u64]) -> Vec<(u64, i32, Inherited)> {
        let records = self.records.borrow();
        live.iter().filter_map(|root| records.get(root)).flat_map(|rec| rec.fixed.iter().cloned()).collect()
    }

    /// Records what piece `root`'s render built (the owner map follows).
    pub(crate) fn record(&mut self, root: u64, built: Built) -> RecordOutcome {
        self.records_gen += 1;
        let mut records = self.records.borrow_mut();
        let Some(rec) = records.get_mut(&root) else { return RecordOutcome::default() };
        for id in &rec.nodes {
            if self.owner.get(id) == Some(&root) {
                self.owner.remove(id);
            }
        }
        let fixed_changed = rec.fixed != built.fixed;
        rec.nodes = built.nodes.into_iter().collect();
        if built.inline {
            // Built inline by its parent from the next frame on: its nodes are the parent's.
            rec.inline = true;
            rec.nodes.clear();
        }
        for id in &rec.nodes {
            self.owner.insert(*id, root);
        }
        rec.extra = built.extra;
        rec.children = built.children;
        rec.hits = built.hits;
        rec.fixed = built.fixed;
        rec.rendered = Some(self.frame);
        rec.finalize = true;
        rec.renders += 1;
        if rec.mode == Mode::Measure {
            rec.measures += 1;
        }
        rec.animating = built.animating;
        if rec.mode == Mode::Measure {
            rec.outer = built.root_style.as_ref().map(outer_of);
            rec.free = built.free;
            rec.sized = built.sized;
        }
        rec.viewport = built.viewport;
        rec.groups = built.groups.into_iter().filter(|g| !rec.nodes.contains(g)).collect();
        RecordOutcome { root_again: fixed_changed || built.inline }
    }

    /// Piece `root`'s mode and input this frame, if it has one.
    pub(crate) fn current(&self, root: u64) -> Option<(Mode, PieceInput, Vec<u64>)> {
        let records = self.records.borrow();
        let rec = records.get(&root)?;
        Some((rec.mode, rec.input.clone()?, rec.nodes.iter().copied().collect()))
    }

    /// How many times piece `root` rendered (tests).
    pub(crate) fn renders(&self, root: u64) -> u64 {
        self.records.borrow().get(&root).map_or(0, |r| r.renders)
    }

    /// How many of piece `root`'s renders were measured (tests).
    pub(crate) fn measures(&self, root: u64) -> u64 {
        self.records.borrow().get(&root).map_or(0, |r| r.measures)
    }

    /// The nodes piece `root` built last, sorted (tests).
    pub(crate) fn nodes(&self, root: u64) -> Vec<u64> {
        let mut nodes: Vec<u64> = self.records.borrow().get(&root).map(|r| r.nodes.iter().copied().collect()).unwrap_or_default();
        nodes.sort_unstable();
        nodes
    }

    /// Piece `root`'s hit list as last built.
    pub(crate) fn hits(&self, root: u64) -> Option<Vec<HitSlot>> {
        self.records.borrow().get(&root).map(|r| r.hits.clone())
    }

    /// What the frame's layout fix-up needs (see [`Fixup`]).
    pub(crate) fn fixup(
        &self,
        placed: Vec<u64>,
        bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
        scroll: ScrollHandles,
        drawn: Rc<RefCell<HashSet<u64>>>,
        images: crate::images::SharedWatch,
        view: EntityId,
    ) -> Fixup {
        Fixup { records: self.records.clone(), gutters: self.gutters.clone(), marker: self.marker(), placed, skipped: Default::default(), parent_moved: Default::default(), frame: self.frame, bounds, scroll, drawn, images, view, time: self.fixup_time.clone() }
    }
}

/// Marks pieces dirty: the piece and every piece around it.
#[derive(Clone)]
pub(crate) struct Marker {
    records: Rc<RefCell<HashMap<u64, Record>>>,
    dirty: Rc<RefCell<HashSet<u64>>>,
}

impl Marker {
    /// The hover of `group` changed: the pieces whose `group-hover:` styles follow it from
    /// outside are drawn again. Whether there were any.
    pub(crate) fn mark_group_users(&self, group: u64) -> bool {
        let users: Vec<u64> = self.records.borrow().iter().filter(|(_, r)| r.groups.contains(&group)).map(|(root, _)| *root).collect();
        for root in &users {
            self.mark(*root);
        }
        !users.is_empty()
    }

    pub(crate) fn mark(&self, root: u64) {
        let records = self.records.borrow();
        let mut dirty = self.dirty.borrow_mut();
        let mut at = Some(root);
        while let Some(piece) = at {
            if !dirty.insert(piece) {
                break;
            }
            at = records.get(&piece).and_then(|r| r.parent_piece);
        }
    }
}

/// What one piece render built.
#[derive(Default)]
pub(crate) struct Built {
    pub(crate) nodes: Vec<u64>,
    pub(crate) extra: HashSet<u64>,
    pub(crate) children: Vec<u64>,
    pub(crate) hits: Vec<HitSlot>,
    pub(crate) fixed: Vec<(u64, i32, Inherited)>,
    pub(crate) root_style: Option<StyleRefinement>,
    pub(crate) animating: crate::animate::PieceRun,
    pub(crate) inline: bool,
    /// See [`Record::free`], [`Record::sized`], [`Record::viewport`].
    pub(crate) free: bool,
    pub(crate) sized: bool,
    pub(crate) viewport: bool,
    /// The `group` nodes its `group-hover:` styles follow (those it built itself are left out).
    pub(crate) groups: HashSet<u64>,
}

/// What the view must do after recording a piece render.
#[derive(Default)]
pub(crate) struct RecordOutcome {
    /// The root must render again (its overlay or its inline subtree changed).
    pub(crate) root_again: bool,
}

/// The cached box's style: the root's part in its parent's layout (its size is set per frame).
fn outer_of(root: &StyleRefinement) -> StyleRefinement {
    StyleRefinement {
        margin: root.margin.clone(),
        position: root.position,
        inset: root.inset.clone(),
        flex_grow: root.flex_grow,
        flex_shrink: root.flex_shrink,
        flex_basis: root.flex_basis,
        align_self: root.align_self,
        grid_location: root.grid_location.clone(),
        ..StyleRefinement::default()
    }
}

/// A cached piece's root: it fills its box (the box takes its margins, position and flex part).
pub(crate) fn fill_cached_box(style: &mut StyleRefinement) {
    style.margin = Default::default();
    style.inset = Default::default();
    style.position = Some(gpui::Position::Relative);
    style.size.width = Some(relative(1.).into());
    style.size.height = Some(relative(1.).into());
    style.min_size = Default::default();
    style.max_size = Default::default();
    style.aspect_ratio = None;
    style.flex_grow = None;
    style.flex_shrink = None;
    style.flex_basis = None;
    style.align_self = None;
    style.grid_location = None;
}

/// Whether a piece root's size is its own, whatever its parent's: a px width and a height that is
/// px or its content's, no percentage minimum, maximum or padding, not flexed by a flex parent, and (when
/// absolutely placed) no size from its insets. Its content then lays out the same in a parent of
/// any size (a viewport-unit length is tracked apart, see [`Record::viewport`]).
pub(crate) fn fixed_size(decl: &karui_tree::Decl, parent_flex: Option<gpui::FlexDirection>) -> bool {
    use karui_tree::{Len, Position};
    let px = |l: Option<Len>| matches!(l, None | Some(Len::Px(_)));
    let content = |l: Option<Len>| matches!(l, None | Some(Len::Auto | Len::Fit | Len::Px(_)));
    let width = matches!(decl.width, Some(Len::Px(_))) && px(decl.min_width) && px(decl.max_width);
    let height = content(decl.height) && px(decl.min_height) && px(decl.max_height);
    // A percentage padding is of the parent's width, and takes from the root's content box.
    let padding = [decl.padding_top, decl.padding_right, decl.padding_bottom, decl.padding_left].into_iter().all(px);
    let unflexed = parent_flex.is_none()
        || (decl.flex_grow.is_none_or(|g| g == 0.0) && decl.flex_shrink == Some(0.0) && content(decl.flex_basis));
    let placed = match decl.position {
        Some(Position::Absolute | Position::Fixed) => matches!(decl.height, Some(Len::Px(_))),
        _ => true,
    };
    width && height && padding && unflexed && placed
}

/// Whether a piece root's own style leaves its height to its content and its parent (auto
/// height, a minimum that needs no parent size), so its intrinsic height can be the cached box's
/// minimum.
pub(crate) fn height_free(style: &StyleRefinement) -> bool {
    matches!(style.size.height, None | Some(Length::Auto))
        && !matches!(style.min_size.height, Some(Length::Definite(DefiniteLength::Fraction(_))))
}

impl Pieces {
    /// Whether piece `root` is measured with a [`Probe`] this frame (in a flex row or grid).
    pub(crate) fn probes(&self, root: u64) -> bool {
        self.records.borrow().get(&root).is_some_and(|r| r.mode == Mode::Measure && r.watch_height)
    }
}

/// A measured piece's root element. Once the subtree is prepainted (its bounds for this frame
/// are taken), it lays the subtree out again on its own at its width with an unconstrained
/// height, ignoring the row's stretch: the root's intrinsic height, which counts what a guess
/// from the children could not (`flex-1` and auto-margin children, a flex row root, absolute
/// children, the last child's margin).
struct Probe {
    child: AnyElement,
    root: u64,
    /// Lays the subtree out again for its intrinsic height (else only reads its size).
    measure: bool,
    sink: Rc<RefCell<HashMap<u64, Probed>>>,
}

/// What a [`Probe`] read in prepaint.
pub(crate) struct Probed {
    /// The root's size as laid out, before snapping.
    exact: Size<Pixels>,
    /// Its intrinsic height at that width, if measured.
    own: Option<f32>,
}

impl Element for Probe {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, LayoutId) {
        let id = self.child.request_layout(window, cx);
        // Snapped from its parent's origin, as its cached box will be (GPUI's cached views snap
        // their box so): the frame that measures it and the frames that replay it put it on the
        // same pixels (Task 12b).
        window.snap_layout_to_parent(id);
        (id, id)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
        // Before `measure_subtree`, which lays the subtree out again.
        let exact = window.unsnapped_layout_size(*layout);
        let own = self.measure.then(|| {
            let space = gpui::size(AvailableSpace::Definite(exact.width), AvailableSpace::MinContent);
            f32::from(window.measure_subtree(*layout, space, cx).height)
        });
        self.sink.borrow_mut().insert(self.root, Probed { exact, own });
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut LayoutId, _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

/// The space node `id` had for its children when last drawn: its box, less its scrollbars.
pub(crate) fn inner_size(id: u64, bounds: &HashMap<u64, Bounds<Pixels>>, scroll: &HashMap<u64, gpui::ScrollHandle>) -> Option<Size<Pixels>> {
    let size = bounds.get(&id)?.size;
    Some(scroll.get(&id).map_or(size, |handle| size - handle.gutters()))
}

/// A box with an `auto` scrollbar. A cached piece in it has the size it was measured at beside the
/// scrollbar, and GPUI keeps the scrollbar while there is one (`holds_cached` in its `taffy.rs`):
/// only a frame that measures the pieces shows whether the content fits without it. The fix-up asks
/// for such a frame when something in the box changed.
#[derive(Default)]
struct Gutters {
    /// The pieces in it, at any depth, whose size follows their parent's. `None`: not looked up,
    /// as the content was far too long to fit (see [`Room::surely_overflows`]).
    pieces: Option<Vec<u64>>,
    /// The sizes the scrollbar is known to be needed at: when every piece was measured, and when
    /// that frame was asked for (cached pieces can come out a little different).
    needed: [Option<Room>; 2],
    asked: Option<Room>,
    /// The next frame measures the pieces.
    check: bool,
}

/// The size of a scroll container and of its content.
#[derive(Clone, Copy)]
struct Room {
    port: Size<Pixels>,
    content: Size<Pixels>,
    gutters: Size<Pixels>,
}

impl Room {
    fn of(handle: &gpui::ScrollHandle) -> Room {
        Room { port: handle.viewport().size, content: handle.content_size(), gutters: handle.gutters() }
    }

    fn same(&self, other: &Room) -> bool {
        let near = |a: Size<Pixels>, b: Size<Pixels>| (a.width - b.width).abs() < px(0.5) && (a.height - b.height).abs() < px(0.5);
        near(self.port, other.port) && near(self.content, other.content) && near(self.gutters, other.gutters)
    }

    /// Whether the content is so long that it is taken to overflow without the scrollbars too, so
    /// the pieces aren't measured. Four times the box is a limit chosen for cost, not a proof. Items
    /// of a fixed size take at most three lines beside a scrollbar for one without. But items whose
    /// height follows their width can grow more (two square ones in an auto-fill grid that loses a
    /// column: 148 px without the scrollbar, 620 with it), and so can what wraps inside what wraps.
    fn surely_overflows(&self) -> bool {
        (self.gutters.width <= px(0.) || self.content.height >= self.port.height * 4.)
            && (self.gutters.height <= px(0.) || self.content.width >= self.port.width * 4.)
    }
}

/// Whether the parent a cached piece was measured in is a different width now.
fn parent_changed(now: Size<Pixels>, then: Size<Pixels>) -> bool {
    (f32::from(now.width) - f32::from(then.width)).abs() > 0.01
}

/// Once a frame is laid out: the nodes of the pieces it reused are drawn where their records say,
/// relative to where each piece is now (so `drawn` and `last_bounds` are whole for the layout
/// store, `topmost_at` and the next frame).
pub(crate) struct Fixup {
    records: Rc<RefCell<HashMap<u64, Record>>>,
    gutters: Rc<RefCell<HashMap<u64, Gutters>>>,
    marker: Marker,
    /// The root view, drawn again when a cached piece is found stale.
    view: EntityId,
    placed: Vec<u64>,
    /// The pieces the first pass found not drawn.
    skipped: std::cell::RefCell<Vec<u64>>,
    /// The pieces marked because their parent's width changed, so one pass marks each.
    parent_moved: std::cell::RefCell<HashSet<u64>>,
    frame: u64,
    bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    scroll: ScrollHandles,
    drawn: Rc<RefCell<HashSet<u64>>>,
    /// The images' watches (see `WindowView::recorder`), checked for a piece GPUI replayed at a
    /// new origin (Task 12), whose recorders did not run.
    images: crate::images::SharedWatch,
    time: Rc<std::cell::Cell<std::time::Duration>>,
}

impl Fixup {
    /// Run once the tree is prepainted (before the layout is published). A piece inside a raised
    /// box, which GPUI prepaints after the tree, is not drawn yet: see [`Fixup::run_raised`].
    pub(crate) fn run(&self, window: &mut Window) {
        self.timed(window, self.placed.iter().copied().collect());
    }

    /// Asks for a frame that measures the pieces of each box whose scrollbar may not be needed any
    /// more (see [`Gutters`]). Run at paint: a box or a piece inside a raised box is drawn by then.
    fn check_scrollbars(&self, window: &mut Window) {
        let (records, scroll, drawn) = (self.records.borrow(), self.scroll.borrow(), self.drawn.borrow());
        let mut ask = false;
        for (id, gutter) in self.gutters.borrow_mut().iter_mut() {
            let Some(handle) = scroll.get(id).filter(|h| drawn.contains(id) && h.has_auto_gutters()) else { continue };
            let now = Room::of(handle);
            let far = now.surely_overflows();
            let Some(pieces) = &gutter.pieces else {
                gutter.needed = [None; 2];
                gutter.check = !far;
                ask |= !far;
                continue;
            };
            if !pieces.iter().any(|p| records.get(p).is_some_and(|rec| rec.mode == Mode::Cached)) {
                gutter.needed = [Some(now), gutter.asked.take()];
                continue;
            }
            if far {
                gutter.needed = [None; 2];
                continue;
            }
            // A piece that changed can need less room without the scrollbar and as much with it. (One
            // that is measured in every frame of an animation is left out: its size shows it.)
            let changed = pieces.iter().filter(|p| drawn.contains(p)).filter_map(|p| records.get(p)).any(|rec| {
                rec.mode == Mode::Measure && rec.rendered == Some(self.frame) && !rec.animating.layout
            });
            if changed || !gutter.needed.iter().flatten().any(|room| room.same(&now)) {
                gutter.asked = Some(now);
                gutter.check = true;
                ask = true;
            }
        }
        if ask {
            let view = self.view;
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
    }

    /// Run again at paint, after every deferred box's prepaint: the pieces [`Fixup::run`] found
    /// not drawn, then the scrollbars of every box.
    pub(crate) fn run_raised(&self, window: &mut Window) {
        let skipped = std::mem::take(&mut *self.skipped.borrow_mut());
        if !skipped.is_empty() {
            self.timed(window, skipped.into());
        }
        let start = Instant::now();
        self.check_scrollbars(window);
        self.time.set(self.time.get() + start.elapsed());
    }

    fn timed(&self, window: &mut Window, queue: std::collections::VecDeque<u64>) {
        let start = Instant::now();
        self.fix(window, queue);
        self.time.set(self.time.get() + start.elapsed());
    }

    fn fix(&self, window: &mut Window, mut queue: std::collections::VecDeque<u64>) {
        let mut records = self.records.borrow_mut();
        let mut stale = Vec::new();
        let (mut bounds, mut drawn) = (self.bounds.borrow_mut(), self.drawn.borrow_mut());
        let (scroll, images) = (self.scroll.borrow(), self.images.borrow());
        let (viewport, scale) = (window.viewport_size(), window.scale_factor());
        // Parents first: a reused piece puts its children pieces' roots in place.
        let mut seen = HashSet::new();
        while let Some(root) = queue.pop_front() {
            if !seen.insert(root) {
                continue;
            }
            let Some(rec) = records.get_mut(&root) else { continue };
            queue.extend(rec.children.iter().copied());
            if rec.mode == Mode::Cached && !rec.sized {
                // A cached piece keeps the width it was measured at: when its parent's width
                // changed in a way the page update could not predict (an ancestor's), it is
                // measured again next frame.
                let parent_moved = rec
                    .parent_node
                    .filter(|p| drawn.contains(p))
                    .and_then(|p| inner_size(p, &bounds, &scroll))
                    .is_some_and(|now| rec.parent_size.is_some_and(|then| parent_changed(now, then)));
                if parent_moved && self.parent_moved.borrow_mut().insert(root) {
                    stale.push(root);
                }
            }
            // Rendered this frame: its own recorders have run.
            if rec.rendered == Some(self.frame) {
                continue;
            }
            let Some(origin) = bounds.get(&root).filter(|_| drawn.contains(&root)).map(|b| b.origin) else {
                self.skipped.borrow_mut().push(root);
                continue;
            };
            // Put back at this origin by the last frame, with no render since: the bounds are
            // still there; only `drawn` (cleared each frame) needs its nodes.
            let restored = rec.restored == Some((origin, rec.renders));
            let mut image_moved = false;
            for (id, b) in &rec.bounds {
                if !restored {
                    let now = Bounds { origin: origin + b.origin, size: b.size };
                    bounds.insert(*id, now);
                    // GPUI replays a piece that moved (Task 12): an image in it that came into
                    // or left the lazy range needs the piece drawn again, as its recorder would.
                    image_moved |= images.get(id).is_some_and(|w| w.changed(now, viewport, scale));
                }
                drawn.insert(*id);
            }
            if image_moved {
                stale.push(root);
            }
            rec.restored = Some((origin, rec.renders));
        }
        drop(records);
        if !stale.is_empty() {
            for root in stale {
                self.marker.mark(root);
            }
            // Mid-draw a notify schedules nothing; the next-frame callback draws again.
            let view = self.view;
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
    }
}

impl WindowView {
    /// Draws pieces at these roots, and only there (tests; the default policy is `Auto`).
    pub fn with_piece_roots(mut self, ids: impl IntoIterator<Item = u64>) -> WindowView {
        self.pieces.policy = PiecePolicy::Roots(ids.into_iter().collect());
        self
    }

    /// The nodes that root a piece, sorted.
    pub fn piece_roots(&self) -> Vec<u64> {
        self.pieces.roots()
    }

    /// How many times piece `root` rendered (tests).
    #[doc(hidden)]
    pub fn piece_renders(&self, root: u64) -> u64 {
        self.pieces.renders(root)
    }

    /// How many of piece `root`'s renders were measured, not cached (tests).
    #[doc(hidden)]
    pub fn piece_measures(&self, root: u64) -> u64 {
        self.pieces.measures(root)
    }

    /// The nodes piece `root` built in its last render, sorted (tests).
    #[doc(hidden)]
    pub fn piece_nodes(&self, root: u64) -> Vec<u64> {
        self.pieces.nodes(root)
    }

    /// A batch of the page changed the `touched` nodes and the `cascade` inputs: the pieces that
    /// draw them render again, and the view draws.
    pub fn batch_applied(&mut self, touched: &[u64], cascade: Cascade, cx: &mut Context<Self>) {
        self.enter_current_page();
        self.pieces.invalidate(touched, cascade);
        cx.notify();
    }

    /// Builds piece `root`'s subtree (its entity's render calls this; see the module docs).
    pub(crate) fn render_piece(&mut self, root: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let start = Instant::now();
        let Some((mode, input, old_nodes)) = self.pieces.current(root) else {
            return div().into_any_element();
        };
        let core_rc = self.core.clone();
        let Ok(mut core) = core_rc.try_borrow_mut() else {
            // The core is busy (it never is while GPUI draws): try again next frame.
            self.pieces.dirty.borrow_mut().insert(root);
            let view_id = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(view_id));
            return div().into_any_element();
        };
        let Some((tree, styles)) = core.page_mut(self.wc) else {
            return div().into_any_element();
        };
        // A frame that draws this piece alone (a paint-only frame) has no root render to start
        // the animator's frame.
        self.animator.begin(cx.background_executor().now());
        // The diagnostics of what it built last time are rebuilt below.
        for id in &old_nodes {
            self.shared.built_background.borrow_mut().remove(id);
            self.shared.built_text_color.borrow_mut().remove(id);
            self.shared.built_text_style.borrow_mut().remove(id);
            self.shared.built_opacity.borrow_mut().remove(id);
            self.shared.built_blur.borrow_mut().remove(id);
            self.shared.rotations.borrow_mut().remove(id);
            self.shared.gradients.borrow_mut().remove(id);
        }
        let fonts = self.fonts.take().unwrap_or_else(|| window.text_system().all_font_names());
        let mut hits = Vec::new();
        let (el, out) = {
            let mut builder = self.builder(tree, styles, fonts, window, cx, &mut hits, Some(PieceBuild { root, mode }));
            builder.inherit(input.inherited.clone());
            builder.parent_flex = input.parent_flex;
            let el = builder.node(root, input.pad, false);
            for class in builder.styles.take_unknown() {
                crate::view::warn_once(format!("class {class}"), format!("karui: unknown class {class}"));
            }
            (el, builder.finish())
        };
        drop(core);
        self.memo = out.memo;
        self.fonts = Some(out.fonts);
        self.start_images(out.frame_images.wanted, out.frame_images.events, window, cx);
        // The per-frame prunes ran in the root render; they count this piece's nodes through its
        // record, so its marks in their sets are not needed.
        self.interact.controls.forget_seen();
        self.interact.selects.forget_seen();
        let animating = self.animator.end_piece();
        if animating.running {
            if animating.layout || mode == Mode::Measure {
                // Draws this piece again next frame, and the root, which places (and measures)
                // it: the frame is laid out again.
                window.request_animation_frame();
            } else {
                // Only how the piece paints changes: the next frame draws this piece alone, in
                // its cached box (`Window::request_paint_frame`, docs/notes/vendor-gpui.md).
                window.request_paint_frame();
            }
        }
        let extra: HashSet<u64> = out.frame_images.seen_images.into_iter().chain(out.frame_images.seen_svgs).collect();
        let free = out.root_style.as_ref().is_some_and(height_free);
        let built = Built {
            free,
            sized: out.root_fixed,
            viewport: out.viewport_read,
            groups: out.group_uses,
            nodes: out.built,
            extra,
            children: out.placed,
            hits,
            fixed: out.fixed,
            root_style: out.root_style,
            animating,
            inline: out.volatile,
        };
        let outcome = self.pieces.record(root, built);
        if outcome.root_again {
            let view_id = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(view_id));
        }
        self.profiles.add_piece(start.elapsed(), out.counters, window.karui_draws().0, window.last_frame_timing(), &self.pieces.fixup_time);
        let el = el.unwrap_or_else(|| div().into_any_element());
        if mode == Mode::Measure {
            let measure = free && self.pieces.probes(root);
            return Probe { child: el, root, measure, sink: self.pieces.intrinsic.clone() }.into_any_element();
        }
        el
    }
}

/// The piece a builder builds.
#[derive(Clone, Copy)]
pub(crate) struct PieceBuild {
    pub(crate) root: u64,
    pub(crate) mode: Mode,
}
