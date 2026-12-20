//! The GPUI view of a window's node tree: elements, styles, the fixed-position overlay and the
//! auto-fill grid. Rendering reads the tree out of [`HostCore`]; it never writes to it.
//!
//! Spike gaps (not drawn): `backdrop-blur`, `letter-spacing`, transitions, animations; images
//! and inline SVG are empty boxes until Task 13; events and interaction states are Task 12.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Mutex;

use gpui::prelude::*;
use gpui::{
    AlignContent, AnyElement, App, Bounds, Context, ElementId, EntityId, Fill, Hsla, Pixels, SharedString,
    Window, div, px,
};
use karui_tree::{BODY, Decl, Display, GridCols, Node, NodeKind, Position, ROOT, StyleTable, Tag, Tree};

use crate::commands::HostCore;
use crate::style_map::{StyleCtx, autofill_columns, base_refinement, px_of};

static WARNED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Prints `message` to stderr and records it, once per `key` for the whole process.
fn warn_once(key: String, message: String) {
    let mut seen = WARNED.lock().unwrap();
    if seen.get_or_insert_with(HashSet::new).insert(key) {
        eprintln!("{message}");
        WARNINGS.lock().unwrap().push(message);
    }
}

/// Every warning the view has printed so far, in order.
pub fn warnings() -> Vec<String> {
    WARNINGS.lock().unwrap().clone()
}

/// What a node's auto-fill grid assumed when it was last built.
struct AutoFillUse {
    min_px: f32,
    gap_px: f32,
    /// Horizontal padding and border: subtracted from the node's width to get the track area.
    inset_px: f32,
    used: u16,
}

type SharedBounds = Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>;

pub struct WindowView {
    core: Rc<RefCell<HostCore>>,
    wc: u32,
    last_bounds: SharedBounds,
    autofill: Rc<RefCell<HashMap<u64, AutoFillUse>>>,
    /// The text system's family names, read once.
    fonts: Option<Vec<String>>,
    /// The `backgroundColor` window option: painted behind the page.
    background: Option<Hsla>,
}

impl WindowView {
    pub fn new(core: Rc<RefCell<HostCore>>, wc: u32) -> WindowView {
        WindowView {
            core,
            wc,
            last_bounds: Rc::default(),
            autofill: Rc::default(),
            fonts: None,
            background: None,
        }
    }

    pub fn with_background(mut self, background: Option<Hsla>) -> WindowView {
        self.background = background;
        self
    }

    /// Where node `id` was laid out in the last frame, in window coordinates.
    pub fn bounds_of(&self, id: u64) -> Option<Bounds<Pixels>> {
        self.last_bounds.borrow().get(&id).copied()
    }
}

impl Render for WindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fonts = self
            .fonts
            .take()
            .unwrap_or_else(|| window.text_system().all_font_names());
        let mut core = self.core.borrow_mut();
        let Some((tree, styles)) = core.page_mut(self.wc) else {
            self.fonts = Some(fonts);
            return div().id(ElementId::Name("karui-window".into())).size_full().into_any_element();
        };
        self.last_bounds.borrow_mut().retain(|id, _| tree.node(*id).is_some());
        let mut builder = Builder {
            tree,
            styles,
            ctx: StyleCtx { rem_px: 16.0, font_fallback: fonts, autofill_cols: 1 },
            last_bounds: self.last_bounds.clone(),
            autofill: self.autofill.clone(),
            seen_autofill: HashSet::new(),
            viewport_width: f32::from(window.viewport_size().width),
            view_id: cx.entity_id(),
            fixed: Vec::new(),
        };

        let root_decl = builder.styles.root().clone();
        let root_style = base_refinement(&root_decl, &builder.ctx);

        let page = builder.container(ROOT, &root_decl);
        let body = builder.container(BODY, &root_decl);
        let overlay = builder.overlay();

        for class in builder.styles.take_unknown() {
            warn_once(format!("class {class}"), format!("karui: unknown class {class}"));
        }
        let Builder { ctx, seen_autofill, .. } = builder;
        drop(core);
        self.autofill.borrow_mut().retain(|id, _| seen_autofill.contains(id));
        self.fonts = Some(ctx.font_fallback);

        let mut root = div()
            .id(ElementId::Name("karui-window".into()))
            .relative()
            .size_full()
            .flex()
            .flex_col();
        // The root text style is the base every node inherits.
        root.style().text = root_style.text;
        root.style().background = match self.background {
            Some(color) => Some(Fill::from(color)),
            None => root_style.background,
        };
        root.child(page).child(body).child(overlay).into_any_element()
    }
}

/// A child's part in its parent's flow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Draws nothing in this parent (hidden, missing, fixed).
    Skip,
    Inline,
    Block,
}

struct Builder<'a> {
    tree: &'a Tree,
    styles: &'a mut StyleTable,
    ctx: StyleCtx,
    last_bounds: SharedBounds,
    autofill: Rc<RefCell<HashMap<u64, AutoFillUse>>>,
    seen_autofill: HashSet<u64>,
    viewport_width: f32,
    view_id: EntityId,
    /// `position: fixed` nodes met while building, in tree order, with their z-index.
    fixed: Vec<(u64, i32)>,
}

impl Builder<'_> {
    /// Container 0 (the page) or 1 (the body layer). The page carries the root decl; the body
    /// layer only the inherited text style, and sits over the page without taking space.
    fn container(&mut self, id: u64, root: &Decl) -> AnyElement {
        let kids = self.children(id, 0.0, None);
        let mut el = self.element(id, &kids);
        let mut style = base_refinement(root, &self.ctx);
        style.display = Some(gpui::Display::Block);
        if id == BODY {
            let text = style.text;
            style = Default::default();
            style.text = text;
            style.position = Some(gpui::Position::Absolute);
            style.inset.top = Some(px(0.).into());
            style.inset.left = Some(px(0.).into());
            style.inset.right = Some(px(0.).into());
            style.inset.bottom = Some(px(0.).into());
        }
        *el.style() = style;
        el.children(kids.into_iter().map(|(_, e)| e)).into_any_element()
    }

    /// The window-sized layer for `position: fixed` nodes, by z-index (stable, so tree order
    /// breaks ties). A fixed node's insets are measured against the window, not its parent.
    fn overlay(&mut self) -> AnyElement {
        let mut built: Vec<(i32, u64, AnyElement)> = Vec::new();
        let mut next = 0;
        while next < self.fixed.len() {
            let (id, z) = self.fixed[next];
            next += 1;
            if let Some(el) = self.node(id, 0.0, true) {
                built.push((z, id, el));
            }
        }
        built.sort_by_key(|(z, ..)| *z);
        let ids: Vec<Option<u64>> = built.iter().map(|(_, id, _)| Some(*id)).collect();
        let mut el = div().absolute().top_0().left_0().right_0().bottom_0();
        if !ids.is_empty() {
            el = el.on_children_prepainted(self.recorder(ids));
        }
        el.children(built.into_iter().map(|(.., e)| e)).into_any_element()
    }

    /// A bare element with the node's id and (when it has children) the bounds recorder.
    fn element(&self, id: u64, kids: &[(Option<u64>, AnyElement)]) -> gpui::Stateful<gpui::Div> {
        let mut el = div();
        if !kids.is_empty() {
            el = el.on_children_prepainted(self.recorder(kids.iter().map(|(id, _)| *id).collect()));
        }
        el.id(ElementId::Integer(id))
    }

    /// How a child takes part in its parent's flow (see `children`).
    fn flow(&mut self, id: u64) -> Flow {
        let Some(node) = self.tree.node(id) else { return Flow::Skip };
        let (tag, props) = match &node.kind {
            NodeKind::Text(_) => return Flow::Inline,
            NodeKind::Element { tag, props } => (tag, props),
        };
        if props.hidden {
            return Flow::Skip;
        }
        let mut decl = props
            .class_name
            .as_deref()
            .map(|c| self.styles.resolve(c).base.clone())
            .unwrap_or_default();
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        if decl.position == Some(Position::Fixed) {
            return Flow::Skip;
        }
        let inline_tag = matches!(
            tag,
            Tag::Span | Tag::Label | Tag::Button | Tag::Img | Tag::Svg | Tag::Input
        );
        if inline_tag && decl.display.is_none() { Flow::Inline } else { Flow::Block }
    }

    /// A row that holds a run of inline children, so they sit side by side and shrink-wrap.
    fn inline_row(justify: Option<AlignContent>) -> gpui::Div {
        let mut row = div();
        let style = row.style();
        style.display = Some(gpui::Display::Flex);
        style.flex_wrap = Some(gpui::FlexWrap::Wrap);
        style.align_items = Some(gpui::AlignItems::Baseline);
        style.justify_content = justify;
        row
    }

    /// Records the children's bounds, and asks for another frame when an auto-fill grid among
    /// them now fits a different number of columns than it was built with.
    fn recorder(&self, ids: Vec<Option<u64>>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let last = self.last_bounds.clone();
        let autofill = self.autofill.clone();
        let view_id = self.view_id;
        move |bounds, window, _| {
            let mut last = last.borrow_mut();
            let mut fills = autofill.borrow_mut();
            let mut changed = false;
            for (id, b) in ids.iter().zip(bounds) {
                let Some(id) = id else { continue };
                last.insert(*id, b);
                if let Some(fill) = fills.get_mut(id) {
                    let cols = autofill_columns(f32::from(b.size.width) - fill.inset_px, fill.min_px, fill.gap_px);
                    if cols != fill.used {
                        fill.used = cols;
                        changed = true;
                    }
                }
            }
            if changed {
                // Mid-draw, `notify` only marks the view dirty and schedules no frame; the
                // next-frame callback does both.
                window.on_next_frame(move |_, cx| cx.notify(view_id));
            }
        }
    }

    /// The visible children of `id` as `(node id, element)`. Fixed children are left for the
    /// overlay. `pad` is the horizontal padding of the ancestors, for the first-frame grid width.
    /// With `wrap_runs`, each run of inline children (text, span, label, button, img, svg, input
    /// with no `display`) goes into an anonymous row, as CSS's inline flow would line them up.
    fn children(&mut self, id: u64, pad: f32, wrap_runs: Option<Option<AlignContent>>) -> Vec<(Option<u64>, AnyElement)> {
        let tree = self.tree;
        let mut out = Vec::new();
        let mut run: Vec<(Option<u64>, AnyElement)> = Vec::new();
        for &child in tree.children(id) {
            let flow = self.flow(child);
            let Some(el) = self.node(child, pad, false) else { continue };
            match (wrap_runs, flow) {
                (Some(_), Flow::Inline) => run.push((Some(child), el)),
                (Some(justify), _) => {
                    self.flush_run(&mut run, justify, &mut out);
                    out.push((Some(child), el));
                }
                (None, _) => out.push((Some(child), el)),
            }
        }
        if let Some(justify) = wrap_runs {
            self.flush_run(&mut run, justify, &mut out);
        }
        out
    }

    fn flush_run(&self, run: &mut Vec<(Option<u64>, AnyElement)>, justify: Option<AlignContent>, out: &mut Vec<(Option<u64>, AnyElement)>) {
        if run.is_empty() {
            return;
        }
        let mut row = Self::inline_row(justify);
        row = row.on_children_prepainted(self.recorder(run.iter().map(|(id, _)| *id).collect()));
        out.push((None, row.children(run.drain(..).map(|(_, e)| e)).into_any_element()));
    }

    /// One node as an element, or `None` when it draws nothing here (hidden, missing, or fixed
    /// and so drawn by the overlay).
    fn node(&mut self, id: u64, pad: f32, in_overlay: bool) -> Option<AnyElement> {
        let tree = self.tree;
        let Node { kind, .. } = tree.node(id)?;
        let (tag, props) = match kind {
            NodeKind::Text(text) => return Some(SharedString::from(text.clone()).into_any_element()),
            NodeKind::Element { tag, props } => (tag, props),
        };
        if props.hidden {
            return None;
        }
        let resolved = props.class_name.as_deref().map(|c| self.styles.resolve(c));
        let mut decl = resolved.as_ref().map(|r| r.base.clone()).unwrap_or_default();
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        if decl.position == Some(Position::Fixed) && !in_overlay {
            self.fixed.push((id, decl.z_index.unwrap_or(0)));
            return None;
        }
        if let Tag::Unknown(name) = tag {
            warn_once(format!("tag {name}"), format!("karui: unknown tag {name}"));
        }

        let inset = |l: &Option<karui_tree::Len>| px_of(*l).unwrap_or(0.0);
        let own_pad = inset(&decl.padding_left) + inset(&decl.padding_right);
        let own_inset = own_pad
            + decl.border_left_width.unwrap_or(0.0)
            + decl.border_right_width.unwrap_or(0.0);
        let mut ctx_cols = None;
        if decl.display == Some(Display::Grid)
            && let Some(GridCols::AutoFill { min_px }) = decl.grid_cols
        {
            let gap_px = px_of(decl.column_gap).unwrap_or(0.0);
            let width = match self.last_bounds.borrow().get(&id) {
                Some(b) => f32::from(b.size.width) - own_inset,
                None => self.viewport_width - pad - own_inset,
            };
            let cols = autofill_columns(width, min_px, gap_px);
            self.seen_autofill.insert(id);
            self.autofill
                .borrow_mut()
                .insert(id, AutoFillUse { min_px, gap_px, inset_px: own_inset, used: cols });
            ctx_cols = Some(cols);
        }

        // Children: the value (or placeholder) text for an input, nothing for a replaced
        // element (Task 13 draws those).
        let mut input_text: Option<AnyElement> = None;
        // Without a `display`, a CSS element is a block. GPUI has no inline flow, so a block
        // whose children are all inline-level becomes a baseline row (and shrink-wraps them),
        // and in a mixed block each run of inline children gets an anonymous row.
        let justify = match decl.text_align {
            Some(karui_tree::TextAlign::Center) => Some(AlignContent::Center),
            Some(karui_tree::TextAlign::Right) => Some(AlignContent::FlexEnd),
            _ => None,
        };
        let (mut as_row, mut wrap) = (false, None);
        if decl.display.is_none() {
            let flows: Vec<Flow> = tree.children(id).iter().map(|&c| self.flow(c)).collect();
            let inline = flows.iter().filter(|f| **f == Flow::Inline).count();
            let block = flows.iter().filter(|f| **f == Flow::Block).count();
            let element_child = tree.children(id).iter().zip(&flows).any(|(c, f)| {
                *f == Flow::Inline && matches!(tree.node(*c).map(|n| &n.kind), Some(NodeKind::Element { .. }))
            });
            as_row = block == 0 && inline > 0 && (inline > 1 || element_child);
            if block > 0 && inline > 0 {
                wrap = Some(justify);
            }
        }
        let kids: Vec<(Option<u64>, AnyElement)> = match tag {
            Tag::Img | Tag::Svg | Tag::Path | Tag::Rect | Tag::Circle => Vec::new(),
            Tag::Input => {
                let shown = props.value.as_deref().filter(|v| !v.is_empty());
                let text = SharedString::from(shown.or(props.placeholder.as_deref()).unwrap_or("").to_owned());
                let hint = resolved.as_ref().and_then(|r| r.placeholder.as_ref()).and_then(|d| d.color);
                input_text = Some(match hint {
                    Some(color) if shown.is_none() => {
                        div().text_color(crate::style_map::color(color)).child(text).into_any_element()
                    }
                    _ => text.into_any_element(),
                });
                Vec::new()
            }
            _ => self.children(id, pad + own_pad, wrap),
        };

        let saved = self.ctx.autofill_cols;
        self.ctx.autofill_cols = ctx_cols.unwrap_or(saved);
        let mut style = base_refinement(&decl, &self.ctx);
        self.ctx.autofill_cols = saved;
        if style.display.is_none() {
            if as_row {
                style.display = Some(gpui::Display::Flex);
                style.flex_wrap = Some(gpui::FlexWrap::Wrap);
                style.align_items = Some(gpui::AlignItems::Baseline);
                style.justify_content = justify;
            } else {
                style.display = Some(gpui::Display::Block);
            }
        }
        let (scroll_x, scroll_y) = (
            style.overflow.x == Some(gpui::Overflow::Scroll),
            style.overflow.y == Some(gpui::Overflow::Scroll),
        );

        let mut el = self.element(id, &kids);
        *el.style() = style;
        // Overflow last: `overflow_*_scroll` writes the same base style.
        if scroll_x {
            el = el.overflow_x_scroll();
        }
        if scroll_y {
            el = el.overflow_y_scroll();
        }
        Some(el.children(kids.into_iter().map(|(_, e)| e)).children(input_text).into_any_element())
    }
}
