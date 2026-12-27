use crate::{
    AnyElement, AnyEntity, AnyWeakEntity, App, AvailableSpace, Bounds, ContentMask, Context,
    Element, ElementId, Entity, EntityId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, PaintIndex, Pixels, Point, PrepaintStateIndex, Render, RenderOnce, ScaledPixels,
    Size, Style, StyleRefinement, TextStyle, WeakEntity, point, scene::PaintExtent,
};
use crate::{Empty, Window};
use anyhow::Result;
use gpui_util::collections::FxHashSet;
use refineable::Refineable;
use std::mem;
use std::{
    any::{TypeId, type_name},
    fmt,
    ops::Range,
};

/// A dynamically-typed view handle that can be downcast to a specific `Entity<V>`.
///
/// This is the type-erased counterpart to [`ViewElement`]: it holds an entity plus
/// a function pointer to its render, and is itself a [`View`], so embedding it as an
/// element goes through the same [`ViewElement`] machinery as any other view.
#[derive(Clone, Debug)]
pub struct AnyView {
    entity: AnyEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl<V: Render> From<Entity<V>> for AnyView {
    fn from(value: Entity<V>) -> Self {
        AnyView {
            entity: value.into_any(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl AnyView {
    /// Embed this view as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is recycled from the previous frame unless
    /// [Context::notify] was called on the backing entity since it was rendered
    /// (or [Window::refresh] is called, which ignores caching).
    pub fn cached(self, style: StyleRefinement) -> ViewElement<AnyView> {
        self.into_element().cached(style)
    }

    /// Convert this to a weak handle.
    pub fn downgrade(&self) -> AnyWeakView {
        AnyWeakView {
            entity: self.entity.downgrade(),
            render: self.render,
            view_type_name: self.view_type_name,
        }
    }

    /// Convert this to a [Entity] of a specific type.
    /// If this handle does not contain a view of the specified type, returns itself in an `Err` variant.
    pub fn downcast<T: 'static>(self) -> Result<Entity<T>, Self> {
        match self.entity.downcast() {
            Ok(entity) => Ok(entity),
            Err(entity) => Err(Self {
                entity,
                render: self.render,
                view_type_name: self.view_type_name,
            }),
        }
    }

    /// Gets the [TypeId] of the underlying view.
    pub fn entity_type(&self) -> TypeId {
        self.entity.entity_type
    }

    /// The [`EntityId`] of this view.
    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }
}

impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl Eq for AnyView {}

/// `AnyView` is the type-erased [`View`]: its `render` is a function pointer rather
/// than a concrete type, but it participates in the reactive graph exactly like any
/// other view via [`ViewElement`].
impl View for AnyView {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.entity.entity_id())
    }

    fn karui_any_view(&self) -> Option<AnyView> {
        Some(self.clone())
    }

    #[cfg(not(gpui_hot_reload))]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.render)(&self, window, cx)
    }

    // The stored function pointer was captured from the original binary, so it must be looked up
    // in the jump table to reach the patched render.
    #[cfg(gpui_hot_reload)]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        subsecond::HotFn::current(self.render).call((&self, window, cx))
    }
}

impl<V: 'static + Render> IntoElement for Entity<V> {
    type Element = ViewElement<Entity<V>>;

    fn into_element(self) -> Self::Element {
        ViewElement::with_type_name(self, type_name::<V>())
    }

    #[inline(never)]
    fn into_any_element(self) -> AnyElement {
        self.into_element().into_any()
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement<AnyView>;

    fn into_element(self) -> Self::Element {
        let view_type_name = self.view_type_name;
        ViewElement::with_type_name(self, view_type_name)
    }
}

/// A weak, dynamically-typed view handle.
pub struct AnyWeakView {
    entity: AnyWeakEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl AnyWeakView {
    /// Upgrade to a strong `AnyView` handle, if the view is still alive.
    pub fn upgrade(&self) -> Option<AnyView> {
        let entity = self.entity.upgrade()?;
        Some(AnyView {
            entity,
            render: self.render,
            view_type_name: self.view_type_name,
        })
    }
}

impl<V: 'static + Render> From<WeakEntity<V>> for AnyWeakView {
    fn from(view: WeakEntity<V>) -> Self {
        AnyWeakView {
            entity: view.into(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl PartialEq for AnyWeakView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl std::fmt::Debug for AnyWeakView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyWeakView")
            .field("entity_id", &self.entity.entity_id)
            .finish_non_exhaustive()
    }
}

mod any_view {
    use crate::{AnyElement, AnyView, App, IntoElement, Render, Window};

    pub(crate) fn render<V: 'static + Render>(
        view: &AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = view.clone().downcast::<V>().unwrap();
        // Record the view's Render type name so the accessibility debug dump can
        // attribute nodes to the view that produced them.
        #[cfg(debug_assertions)]
        window
            .a11y
            .view_type_names
            .insert(view.entity_id(), std::any::type_name::<V>());
        view.update(cx, |view, cx| view.render(window, cx).into_any_element())
    }
}

/// A renderable that participates in GPUI's reactive graph — the unifying model
/// behind [`Render`] and [`RenderOnce`].
///
/// When `entity_id()` returns `Some`, that id becomes the view's identity: it gets
/// a unique element-id space (so internal `use_state` / `.id(..)` never collide
/// across siblings) and `cx.notify()` on that entity re-renders only this view's
/// subtree. `None` behaves like a stateless component.
///
/// You rarely implement `View` directly. `Entity<T: Render>` and any `T: RenderOnce`
/// get a blanket impl below; implement it by hand only when a component needs both
/// parent-supplied props *and* a backing entity for identity.
pub trait View: 'static + Sized {
    /// This view's identity, if it has one. A view typically holds the backing
    /// entity as a field and returns its [`EntityId`] here.
    ///
    /// The id becomes this view's [`ElementId`], so two views keyed on the same
    /// entity must not be rendered at the same position in the element tree
    /// (e.g. as siblings under the same parent): their internal element state
    /// (`use_state`, scroll offsets, etc.) would silently collide. Nesting is
    /// fine — the id is scoped by the parent path.
    fn entity_id(&self) -> Option<EntityId>;

    /// Render this view into an element tree, consuming `self`.
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;

    /// KarUI (M3 Task 13): this view as an [`AnyView`], to draw it again in a splice (see
    /// `Window::karui_cache_root`). `None` for a view without an entity.
    #[doc(hidden)]
    fn karui_any_view(&self) -> Option<AnyView> {
        None
    }
}

/// A stateless component (`RenderOnce`) is a `View` with no identity.
impl<T: RenderOnce> View for T {
    fn entity_id(&self) -> Option<EntityId> {
        None
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        RenderOnce::render(self, window, cx)
    }
}

/// An entity that renders itself (`Render`) is a `View` keyed on its own id.
impl<T: Render> View for Entity<T> {
    fn entity_id(&self) -> Option<EntityId> {
        Some(Entity::entity_id(self))
    }

    fn karui_any_view(&self) -> Option<AnyView> {
        Some(AnyView::from(self.clone()))
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.update(cx, |this, cx| {
            Render::render(this, window, cx).into_any_element()
        })
    }
}

impl<T: Render> Entity<T> {
    /// Embed this entity as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is reused until the entity is notified (or the
    /// cached bounds / text style change). Caching requires a definite size:
    /// a cached view is laid out from `style` and is *not* measured from its
    /// contents. Use [`ViewElement::new`] (or `.child(entity)`) for the
    /// uncached case.
    #[track_caller]
    pub fn cached(self, style: StyleRefinement) -> ViewElement<Entity<T>> {
        ViewElement::with_type_name(self, type_name::<T>()).cached(style)
    }
}

/// The element type for [`View`] implementations. Wraps a `View` and hooks it
/// into layout, prepaint, and paint. Constructed via [`ViewElement::new`].
#[doc(hidden)]
pub struct ViewElement<V: View> {
    view: Option<V>,
    entity_id: Option<EntityId>,
    cached_style: Option<StyleRefinement>,
    /// KarUI (M3 CI fix): a cached view's box, whose unsnapped size its content is laid out at.
    karui_layout: Option<LayoutId>,
    #[cfg(feature = "profiler")]
    view_type_name: &'static str,
    #[cfg(debug_assertions)]
    source: &'static core::panic::Location<'static>,
}

impl<V: View> ViewElement<V> {
    /// Wrap a [`View`] as an element.
    #[track_caller]
    pub fn new(view: V) -> Self {
        Self::with_type_name(view, type_name::<V>())
    }

    /// Wraps a view whose draw time profiling attributes to `view_type_name`,
    /// such as an entity's type rather than [`Entity`]'s.
    #[track_caller]
    #[cfg_attr(not(feature = "profiler"), expect(unused_variables))]
    pub(crate) fn with_type_name(view: V, view_type_name: &'static str) -> Self {
        let entity_id = view.entity_id();
        ViewElement {
            entity_id,
            cached_style: None,
            karui_layout: None,
            #[cfg(feature = "profiler")]
            view_type_name,
            view: Some(view),
            #[cfg(debug_assertions)]
            source: core::panic::Location::caller(),
        }
    }

    /// Enable caching of this view's rendered subtree, laid out at `style`.
    /// The composer supplies the layout style because caching skips rendering
    /// the contents to measure them.
    ///
    /// Crate-private on purpose: caching is only sound for entity-backed views,
    /// where [`Context::notify`] is the contract that busts the cache. A stateless
    /// view has no such contract, so a frozen subtree could never be invalidated.
    /// Reach this through [`Entity::cached`] or [`AnyView::cached`], which are
    /// entity-backed by construction.
    pub(crate) fn cached(mut self, style: StyleRefinement) -> Self {
        self.cached_style = Some(style);
        self
    }
}

struct ViewElementState {
    prepaint_range: Range<PrepaintStateIndex>,
    paint_range: Range<PaintIndex>,
    cache_key: ViewElementCacheKey,
    /// The entities the view accessed while it was last drawn, in any phase,
    /// restored when its prepaint is reused so the window stays subscribed.
    accessed_entities: FxHashSet<EntityId>,
    /// KarUI (M3 Task 12): what its painting covered, at `cache_key.bounds`.
    extent: PaintExtent,
    /// KarUI (M3 Task 12): the union of its hitboxes, and whether its prepaint state can be
    /// moved (no deferred draws), at `cache_key.bounds`.
    hitboxes: Option<Bounds<Pixels>>,
    prepaint_movable: bool,
    /// KarUI (M3 Task 12, review): where the pointer was relative to its origin when it was last
    /// rendered, if it was inside its hitboxes' union. Its paint baked in the hover styles of
    /// that moment (`hover:`, `group-hover:` and the hover listeners all read this frame's hit
    /// test), so a moved replay is only right when the pointer is where it was relative to it.
    pointer: Option<Point<Pixels>>,
    /// KarUI (M3 Task 12): set when this frame's prepaint replayed it at a new origin, for its
    /// paint to replay at the same.
    moved: Option<ReplayOffset>,
    /// KarUI (M3 CI fix): the frame its ranges index (`KaruiSplice::frame`). Only ranges into the
    /// last frame are replayed.
    frame: u64,
}

struct ViewElementCacheKey {
    bounds: Bounds<Pixels>,
    content_mask: ContentMask<Pixels>,
    text_style: TextStyle,
    opacity: f32,
    /// KarUI (M3 Task 12): the scale factor the device-pixel extents are in.
    scale_factor: f32,
}

/// KarUI (M3 Task 12): how far a cached view moved since it was drawn: logical, and the same in
/// whole device pixels.
#[derive(Clone, Copy, Debug)]
struct ReplayOffset {
    logical: Point<Pixels>,
    device: Point<ScaledPixels>,
}

/// The part of `bounds` that `mask` shows, if any.
fn shown(bounds: Bounds<f32>, mask: Bounds<f32>) -> Option<Bounds<f32>> {
    let shown = bounds.intersect(&mask);
    (!shown.is_empty()).then_some(shown)
}

fn moved(bounds: Bounds<f32>, by: Point<f32>) -> Bounds<f32> {
    Bounds {
        origin: point(bounds.origin.x + by.x, bounds.origin.y + by.y),
        size: bounds.size,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn same_bounds(a: Option<Bounds<f32>>, b: Option<Bounds<f32>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            near(a.origin.x, b.origin.x)
                && near(a.origin.y, b.origin.y)
                && near(a.size.width, b.size.width)
                && near(a.size.height, b.size.height)
        }
        _ => false,
    }
}

fn scaled_f32(bounds: Bounds<ScaledPixels>) -> Bounds<f32> {
    bounds.map(|v| v.0)
}

fn pixels_f32(bounds: Bounds<Pixels>) -> Bounds<f32> {
    bounds.map(f32::from)
}

impl ViewElementState {
    /// KarUI (M3 Task 12): whether the cached output can be replayed at `bounds` under
    /// `content_mask`, and the offset to replay it at (`None`: where it was).
    ///
    /// Stock GPUI replays only at the same bounds and content mask. A view that moved can be
    /// replayed moved when a fresh render at the new origin would draw the same thing moved:
    /// - its size is the same (its contents lay out the same; the text style, opacity and
    ///   dirtiness are checked by the caller);
    /// - the move is a whole number of device pixels, so snapped edges and glyphs land where a
    ///   fresh paint puts them, and the content masks are on whole device pixels;
    /// - what of it the content mask shows is the same relative to its origin, both for its
    ///   primitives (their bounds before clipping, including those clipped away, see
    ///   [`PaintExtent`]) and its hitboxes. Each primitive is then clipped the same after the
    ///   move, and nothing it moved shows outside the new mask;
    /// - nothing in it holds an absolute position that the move can't update: an input handler,
    ///   a deferred draw, or a primitive that isn't [`PaintExtent::movable`];
    /// - the pointer is outside its hitboxes both when it was rendered and now, or at the same
    ///   place relative to it: otherwise what is hovered in it changed, and a fresh paint (which
    ///   reads this frame's hit test) draws its new hover styles. Stock GPUI renders every moved
    ///   view, so a card that scrolls under a still pointer gets its hover style in that frame.
    fn replay_offset(
        &self,
        bounds: Bounds<Pixels>,
        content_mask: &ContentMask<Pixels>,
        paint_movable: bool,
        scale_factor: f32,
        mouse: Point<Pixels>,
    ) -> Option<Option<ReplayOffset>> {
        let key = &self.cache_key;
        if key.bounds == bounds && key.content_mask == *content_mask {
            return Some(None);
        }
        if key.bounds.size != bounds.size
            || key.scale_factor.to_bits() != scale_factor.to_bits()
            || !self.prepaint_movable
            || !self.extent.movable
            || !paint_movable
        {
            return None;
        }
        let logical = bounds.origin - key.bounds.origin;
        let logical_f32 = point(f32::from(logical.x), f32::from(logical.y));
        let device = point(logical_f32.x * scale_factor, logical_f32.y * scale_factor);
        let rounded = point(device.x.round(), device.y.round());
        if !near(device.x, rounded.x) || !near(device.y, rounded.y) {
            return None;
        }
        let to_device = |mask: &ContentMask<Pixels>| {
            let scaled = scaled_f32(mask.bounds.scale(scale_factor));
            let aligned = scaled.map(f32::round);
            same_bounds(Some(scaled), Some(aligned)).then_some(aligned)
        };
        let (Some(old_mask), Some(new_mask)) =
            (to_device(&key.content_mask), to_device(content_mask))
        else {
            return None;
        };
        if let Some(extent) = self.extent.bounds.map(scaled_f32) {
            let before = shown(extent, old_mask).map(|b| moved(b, rounded));
            let after = shown(moved(extent, rounded), new_mask);
            if !same_bounds(before, after) {
                return None;
            }
        }
        if let Some(hitboxes) = self.hitboxes.map(pixels_f32) {
            let (old_mask, new_mask) =
                (pixels_f32(key.content_mask.bounds), pixels_f32(content_mask.bounds));
            let before = shown(hitboxes, old_mask).map(|b| moved(b, logical_f32));
            let after = shown(moved(hitboxes, logical_f32), new_mask);
            if !same_bounds(before, after) {
                return None;
            }
        }
        let pointer = self
            .hitboxes
            .filter(|hitboxes| (*hitboxes + logical).contains(&mouse))
            .map(|_| mouse - bounds.origin);
        match (self.pointer, pointer) {
            (None, None) => {}
            (Some(then), Some(now))
                if near(f32::from(then.x), f32::from(now.x))
                    && near(f32::from(then.y), f32::from(now.y)) => {}
            _ => return None,
        }
        Some(Some(ReplayOffset {
            logical,
            device: point(ScaledPixels(rounded.x), ScaledPixels(rounded.y)),
        }))
    }
}

/// KarUI (M3 Task 13): prepaints a hole of the root's splice where it was drawn last frame, in
/// the context it was drawn in. Its dispatch node is open.
pub(crate) fn karui_prepaint_hole(
    span: &crate::window::KaruiSpan,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let ids = mem::replace(&mut window.element_id_stack, span.element_id_stack.clone());
    let text = mem::replace(&mut window.text_style_stack, span.text_style_stack.clone());
    let opacity = mem::replace(&mut window.element_opacity, span.opacity);
    let entity_id = span.view.entity_id();
    let view = span.view.clone();
    let element = window.with_rem_size(Some(span.rem_size), |window| {
        window.with_content_mask(Some(span.content_mask), |window| {
            prepaint_view(entity_id, Some(&span.global_id), span.bounds, span.layout_size, &mut None, window, cx, &mut |window, cx| {
                render_view(view.clone(), window, cx)
            })
        })
    });
    window.element_id_stack = ids;
    window.text_style_stack = text;
    window.element_opacity = opacity;
    element
}

/// KarUI (M3 Task 13): paints a hole prepainted by [`karui_prepaint_hole`] (`node` is its new
/// dispatch node).
pub(crate) fn karui_paint_hole(
    span: &crate::window::KaruiSpan,
    node: crate::DispatchNodeId,
    mut element: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    let ids = mem::replace(&mut window.element_id_stack, span.element_id_stack.clone());
    let text = mem::replace(&mut window.text_style_stack, span.text_style_stack.clone());
    let opacity = mem::replace(&mut window.element_opacity, span.opacity);
    window.next_frame.dispatch_tree.set_active_node(node);
    let entity_id = span.view.entity_id();
    // The groups painted around it, as they were (`group-hover:` inside it reads them).
    let groups = crate::elements::GroupHitboxes::karui_replace(span.groups.clone(), cx);
    window.with_rem_size(Some(span.rem_size), |window| {
        window.with_content_mask(Some(span.content_mask), |window| {
            paint_view(entity_id, true, Some(&span.global_id), &mut element, window, cx);
        })
    });
    crate::elements::GroupHitboxes::karui_replace(groups, cx);
    window.element_id_stack = ids;
    window.text_style_stack = text;
    window.element_opacity = opacity;
}

#[cfg(not(gpui_hot_reload))]
#[inline]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    view.render(window, cx).into_any_element()
}

/// Every view and component render passes through this hot-patchable boundary, so the
/// patched code for that render and everything it calls runs on the next frame.
#[cfg(gpui_hot_reload)]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    #[inline(never)]
    fn render_view_impl<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
        view.render(window, cx).into_any_element()
    }

    subsecond::HotFn::current(render_view_impl::<V>).call((view, window, cx))
}

impl<V: View> Element for ViewElement<V> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        self.entity_id.map(ElementId::View)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.source);

        #[cfg(not(debug_assertions))]
        return None;
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path: create a reactive boundary.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let view = &mut self.view;
            let layout = request_layout_view(
                entity_id,
                self.cached_style.as_ref(),
                window,
                cx,
                &mut |window, cx| render_view(view.take().unwrap(), window, cx),
            );
            self.karui_layout = self.cached_style.is_some().then_some(layout.0);
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::RequestLayout,
            );
            layout
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            request_layout_component(type_name::<V>(), window, cx, &mut |window, cx| {
                render_view(self.view.take().unwrap(), window, cx)
            })
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            // KarUI (M3 Task 13): a cached child view of a cached root records its span.
            let span = (self.cached_style.is_some() && window.karui_records_span())
                .then(|| self.view.as_ref().and_then(|view| view.karui_any_view()))
                .flatten()
                .filter(|_| global_id.is_some())
                .map(|view| (view, window.karui_span_start(), window.karui.paint_requested.replace(false)));
            // KarUI (M3 CI fix): its box's size before snapping (an exact length stays
            // fractional): the size its content was measured at in its parent.
            let layout_size = self.karui_layout.map_or(bounds.size, |id| window.unsnapped_layout_size(id));
            let prepainted = prepaint_view(
                entity_id,
                global_id,
                bounds,
                layout_size,
                element,
                window,
                cx,
                &mut |window, cx| render_view(self.view.take().unwrap(), window, cx),
            );
            if let Some((view, span_start, outer)) = span
                && let Some(id) = global_id
            {
                // Only a child view that asked for a paint-only frame (itself or a view in it)
                // can be a hole next draw; the others aren't recorded. One replayed now keeps
                // its span if it had one (its request may still be pending).
                let requested = window.karui.paint_requested.replace(outer || window.karui.paint_requested.get());
                if requested || window.rendered_frame.karui_spans.contains_key(&entity_id) {
                    window.karui_record_prepaint(view, id.clone(), bounds, layout_size, span_start);
                }
            }
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Prepaint,
            );
            prepainted
        } else {
            // Stateless path: just prepaint the element.
            prepaint_component(type_name::<V>(), element, window, cx)
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            // KarUI (M3 Task 13): see `prepaint`.
            let span = (self.cached_style.is_some()
                && window.karui_records_span()
                && window.next_frame.karui_spans.contains_key(&entity_id))
                .then(|| (window.paint_index(), crate::elements::GroupHitboxes::karui_snapshot(cx)));
            paint_view(
                entity_id,
                self.cached_style.is_some(),
                global_id,
                element,
                window,
                cx,
            );
            if let Some((span_start, groups)) = span {
                window.karui_record_paint(entity_id, span_start, groups);
            }
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Paint,
            );
        } else {
            // Stateless path: just paint the element.
            paint_component(std::any::type_name::<V>(), element, window, cx);
        }
    }
}

/// A view that renders nothing
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[inline(never)]
fn request_layout_view(
    entity_id: EntityId,
    cached_style: Option<&StyleRefinement>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        match cached_style {
            Some(style) if !caching_disabled => {
                let mut root_style = Style::default();
                root_style.refine(style);
                let layout_id = window.request_layout(root_style, None, cx);
                // KarUI (M3 Task 12b): its contents are laid out as their own root and snapped
                // from its origin, so with its box snapped from its parent's origin a move of the
                // parent by a fraction of a device pixel moves it by whole device pixels, at the
                // same size: it can be replayed moved (`replay_offset`).
                window.snap_layout_to_parent(layout_id);
                (layout_id, None)
            }
            _ => {
                let mut element = render(window, cx);
                let layout_id = element.request_layout(window, cx);
                (layout_id, Some(element))
            }
        }
    })
}

#[inline(never)]
fn request_layout_component(
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_id(ElementId::from(name), |window| {
        let mut element = render(window, cx);
        let layout_id = element.request_layout(window, cx);
        (layout_id, Some(element))
    })
}

#[inline(never)]
fn prepaint_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    bounds: Bounds<Pixels>,
    layout_size: Size<Pixels>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> Option<AnyElement> {
    window.set_view_id(entity_id);
    window.with_rendered_view(entity_id, |window| {
        if let Some(mut element) = element.take() {
            element.prepaint(window, cx);
            return Some(element);
        }

        window.with_element_state::<ViewElementState, _>(
            global_id.unwrap(),
            |element_state, window| {
                let content_mask = window.content_mask();
                let text_style = window.text_style();
                let opacity = window.element_opacity();

                // Opacity is compared by bits so that a NaN opacity still matches itself
                // and the view keeps using its cache.
                let scale_factor = window.scale_factor();
                // KarUI (M3 Task 13): the cached root, drawn again only in its holes.
                let is_root = window.karui.root == Some(entity_id);
                let element_state = match element_state {
                    Some(mut state)
                        if is_root
                            && window.karui.holes.is_some()
                            && state.cache_key.bounds == bounds
                            && state.cache_key.content_mask == content_mask
                            && state.cache_key.text_style == text_style
                            && state.cache_key.opacity.to_bits() == opacity.to_bits()
                            && state.cache_key.scale_factor.to_bits() == scale_factor.to_bits()
                            && state.frame == window.karui.rendered
                            && !window.refreshing =>
                    {
                        if let Some(holes) = window.karui_take_holes() {
                            let prepaint_start = window.prepaint_index();
                            window.karui_splice_prepaint(state.prepaint_range.clone(), holes, cx);
                            cx.entities.extend_accessed(state.accessed_entities.iter().copied());
                            state.prepaint_range = prepaint_start..window.prepaint_index();
                            state.frame = window.karui.frame;
                            state.moved = None;
                            return (None, state);
                        }
                        Some(state)
                    }
                    other => other,
                };
                // A planned splice that didn't run: the root renders (its holes' frames must
                // draw), never the whole-root replay below.
                if is_root && window.karui.holes.take().is_some() {
                    window.dirty_views.insert(entity_id);
                }
                // KarUI (M3 Task 12): a view that moved is replayed moved when it would draw the
                // same (`replay_offset`).
                if let Some(mut element_state) = element_state
                    && element_state.cache_key.text_style == text_style
                    && element_state.cache_key.opacity.to_bits() == opacity.to_bits()
                    && !window.dirty_views.contains(&entity_id)
                    && !window.refreshing
                    && element_state.frame == window.karui.rendered
                    && let Some(offset) = element_state.replay_offset(
                        bounds,
                        &content_mask,
                        window.paint_range_movable(&element_state.paint_range),
                        scale_factor,
                        window.mouse_position(),
                    )
                {
                    let prepaint_start = window.prepaint_index();
                    window.reuse_prepaint(
                        element_state.prepaint_range.clone(),
                        offset.map(|offset| offset.logical),
                    );
                    cx.entities
                        .extend_accessed(element_state.accessed_entities.iter().copied());
                    let prepaint_end = window.prepaint_index();
                    element_state.prepaint_range = prepaint_start..prepaint_end;
                    element_state.frame = window.karui.frame;
                    if let Some(offset) = offset {
                        element_state.cache_key.bounds = bounds;
                        element_state.cache_key.content_mask = content_mask;
                        element_state.hitboxes =
                            element_state.hitboxes.map(|hitboxes| hitboxes + offset.logical);
                    }
                    element_state.moved = offset;

                    return (None, element_state);
                }

                // KarUI (M3 Task 13): the cached root does not draw its cached children again
                // unless their recorded ranges are off (see `KaruiSplice`).
                let force = !is_root || window.karui.root_stale;
                let refresh = window.refreshing || force;
                let refreshing = mem::replace(&mut window.refreshing, refresh);
                if is_root {
                    window.karui.root_stale = false;
                    window.karui.in_root = true;
                }
                let prepaint_start = window.prepaint_index();
                let (element, accessed_entities) = cx.detect_accessed_entities(|cx| {
                    let mut element = render(window, cx);
                    element.layout_as_root(Size::<AvailableSpace>::from(layout_size), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                    element
                });

                let prepaint_end = window.prepaint_index();
                window.refreshing = refreshing;
                if is_root {
                    window.karui.in_root = false;
                }
                let prepaint_range = prepaint_start..prepaint_end;
                let (prepaint_movable, hitboxes) = window.prepaint_range_extent(&prepaint_range);
                let mouse = window.mouse_position();
                let pointer = hitboxes
                    .filter(|hitboxes| hitboxes.contains(&mouse))
                    .map(|_| mouse - bounds.origin);

                (
                    Some(element),
                    ViewElementState {
                        accessed_entities,
                        prepaint_range,
                        paint_range: PaintIndex::default()..PaintIndex::default(),
                        cache_key: ViewElementCacheKey {
                            bounds,
                            content_mask,
                            text_style,
                            opacity,
                            scale_factor,
                        },
                        extent: PaintExtent::default(),
                        hitboxes,
                        prepaint_movable,
                        pointer,
                        moved: None,
                        frame: window.karui.frame,
                    },
                )
            },
        )
    })
}

#[inline(never)]
fn prepaint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    window.with_id(ElementId::from(name), |window| {
        element.as_mut().unwrap().prepaint(window, cx);
    });
    Some(element.take().unwrap())
}

#[inline(never)]
fn paint_view(
    entity_id: EntityId,
    cached: bool,
    global_id: Option<&GlobalElementId>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        if cached && !caching_disabled {
            window.with_element_state::<ViewElementState, _>(
                global_id.unwrap(),
                |element_state, window| {
                    let mut element_state = element_state.unwrap();

                    let paint_start = window.paint_index();
                    let opacity = window.element_opacity();

                    // Prepaint can only predict the opacity paint applies: an ancestor's
                    // hover or drag-over style depends on this frame's hit test, which
                    // isn't known until prepaint finishes. The key records what was
                    // actually painted, and output replayed under a different opacity is
                    // redrawn on the next frame.
                    // KarUI (M3 Task 12): what it paints is collected for a moved replay.
                    let outer = window.begin_paint_extent();
                    let is_root = window.karui.root == Some(entity_id);
                    if let Some(element) = element {
                        // KarUI (M3 Task 13): see `prepaint_view`.
                        let refresh = window.refreshing || !is_root;
                        let refreshing = mem::replace(&mut window.refreshing, refresh);
                        if is_root {
                            window.karui.in_root = true;
                        }
                        let ((), accessed_entities) =
                            cx.detect_accessed_entities(|cx| element.paint(window, cx));
                        if is_root {
                            window.karui.in_root = false;
                        }
                        element_state.accessed_entities.extend(accessed_entities);
                        window.refreshing = refreshing;
                        element_state.cache_key.opacity = opacity;
                        element_state.extent = window.end_paint_extent(outer, None);
                    } else if is_root
                        && window.karui_splice_paint(element_state.paint_range.clone(), cx)
                    {
                        // KarUI (M3 Task 13): spliced around its holes.
                        window.end_paint_extent(outer, Some(&element_state.extent));
                    } else {
                        let moved = element_state.moved.take();
                        window.reuse_paint(
                            element_state.paint_range.clone(),
                            moved.map(|offset| (offset.logical, offset.device)),
                        );
                        if let Some(offset) = moved {
                            element_state.extent = element_state.extent.translated(offset.device);
                        }
                        // The replay re-inserts only what was kept; the stored extent also
                        // covers what was clipped away.
                        window.end_paint_extent(outer, Some(&element_state.extent));
                        if element_state.cache_key.opacity.to_bits() != opacity.to_bits() {
                            window.request_animation_frame();
                        }
                    }

                    let paint_end = window.paint_index();
                    element_state.paint_range = paint_start..paint_end;

                    ((), element_state)
                },
            )
        } else {
            element.as_mut().unwrap().paint(window, cx);
        }
    });
}

#[inline(never)]
fn paint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_id(ElementId::Name(name.into()), |window| {
        element.as_mut().unwrap().paint(window, cx);
    });
}

#[cfg(test)]
mod tests {
    use crate::{
        AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, Quad, Render,
        StatefulInteractiveElement, Styled, TestAppContext, Window, WindowHandle, div, point, px,
        size,
    };

    // KarUI (M3 Task 12): a cached view replayed at a new origin.

    struct Child {
        renders: usize,
        /// Has a line of text 150 px below its origin, outside its 100 px box.
        ghost: bool,
    }

    impl Render for Child {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            let mut frosted = div().size(px(20.));
            frosted.style().backdrop_blur = Some(px(4.));
            // Text 150 px below its origin. While the clip cuts it away its glyphs aren't
            // painted (`ShapedLine` paint culls them), but they still count towards its extent.
            let ghost = self
                .ghost
                .then(|| div().absolute().top(px(150.)).left(px(0.)).child("ghost text"));
            div()
                .id("child")
                .size_full()
                .bg(crate::rgb(0xff0000))
                .on_click(|_, _, _| {})
                .child(div().size(px(10.)).bg(crate::rgb(0x00ff00)))
                .child(frosted)
                .children(ghost)
        }
    }

    /// The child (100 px square, cached) below a spacer `top` tall, in a clip `clip` tall.
    struct Root {
        top: Pixels,
        clip: Pixels,
        child: Entity<Child>,
    }

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .h(self.clip)
                .overflow_hidden()
                .child(div().w(px(300.)).h(self.top).flex_shrink_0())
                .child(
                    self.child
                        .clone()
                        .cached(crate::StyleRefinement::default().size(px(100.))),
                )
        }
    }

    fn open(cx: &mut TestAppContext, top: f32, clip: f32) -> (WindowHandle<Root>, Entity<Child>) {
        open_with(cx, top, clip, false)
    }

    /// Opens the root with the pointer at its right edge, never over the child.
    fn open_with(
        cx: &mut TestAppContext,
        top: f32,
        clip: f32,
        ghost: bool,
    ) -> (WindowHandle<Root>, Entity<Child>) {
        let child = cx.new(|_| Child { renders: 0, ghost });
        let window = cx.add_window({
            let child = child.clone();
            move |_, _| Root {
                top: px(top),
                clip: px(clip),
                child,
            }
        });
        // The first frame (drawn when the window opened) had the pointer at 0, 0, over the
        // child. Render it again with the pointer away, and count from that render.
        point_at(window, cx, point(px(299.), px(1.)));
        child.update(cx, |_, cx| cx.notify());
        draw(window, cx, |_| {});
        child.update(cx, |child, _| child.renders = 1);
        (window, child)
    }

    /// Puts the pointer at `position` without an event (as when content scrolls under it).
    fn point_at(window: WindowHandle<Root>, cx: &mut TestAppContext, position: crate::Point<Pixels>) {
        window
            .update(cx, |_, window, _| window.mouse_position = position)
            .expect("pointer");
    }

    /// Updates the root, draws, and returns how many times the child has rendered.
    fn draw(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        update: impl FnOnce(&mut Root),
    ) -> usize {
        let child = window
            .update(cx, |root, _, cx| {
                update(root);
                cx.notify();
                root.child.clone()
            })
            .expect("update root");
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
            .expect("draw");
        child.read_with(cx, |child, _| child.renders)
    }

    /// The painted quads, each clipped to its mask (what is drawn), in paint order.
    fn drawn_quads(window: WindowHandle<Root>, cx: &mut TestAppContext) -> Vec<Quad> {
        window
            .update(cx, |_, window, _| {
                let mut quads = window.painted_quads();
                quads.sort_by_key(|quad| quad.order);
                quads
                    .into_iter()
                    .map(|mut quad| {
                        quad.content_mask.bounds = quad.bounds.intersect(&quad.content_mask.bounds);
                        quad.order = 0;
                        quad
                    })
                    .collect()
            })
            .expect("quads")
    }

    /// The painted backdrop blurs' bounds and masks.
    fn blurs(window: WindowHandle<Root>, cx: &mut TestAppContext) -> String {
        window
            .update(cx, |_, window, _| {
                let blurs = &window.rendered_frame.scene.backdrop_blurs;
                format!(
                    "{:?}",
                    blurs
                        .iter()
                        .map(|blur| (blur.bounds, blur.bounds.intersect(&blur.content_mask.bounds)))
                        .collect::<Vec<_>>()
                )
            })
            .expect("blurs")
    }

    fn child_hitbox(window: WindowHandle<Root>, cx: &mut TestAppContext) -> crate::Bounds<Pixels> {
        window
            .update(cx, |_, window, _| {
                window
                    .rendered_frame
                    .hitboxes
                    .iter()
                    .find(|hitbox| hitbox.size == size(px(100.), px(100.)))
                    .map(|hitbox| hitbox.bounds)
                    .expect("the child's hitbox")
            })
            .expect("hitboxes")
    }

    #[gpui::test]
    fn cached_view_reused_after_origin_moves(cx: &mut TestAppContext) {
        let (window, child) = open(cx, 0., 500.);
        assert_eq!(draw(window, cx, |_| {}), 1, "drawn once, then reused in place");
        assert_eq!(child_hitbox(window, cx).origin, point(px(0.), px(0.)));

        // Moved down 20 px (40 device pixels), still fully inside the clip.
        assert_eq!(draw(window, cx, |root| root.top = px(20.)), 1, "replayed, not rendered");
        assert_eq!(child_hitbox(window, cx).origin, point(px(0.), px(20.)), "the hitbox moved");
        let replayed = drawn_quads(window, cx);
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0].bounds.origin.y.0, 40., "the quads moved: {replayed:?}");
        assert_eq!(replayed[1].bounds.origin.y.0, 40.);
        let replayed_blurs = blurs(window, cx);
        // Below the 10 px square: 30 px, 60 device pixels.
        assert!(replayed_blurs.contains("y: 60px"), "the blur moved: {replayed_blurs}");

        // A fresh render at the same place paints the same.
        child.update(cx, |_, cx| cx.notify());
        assert_eq!(draw(window, cx, |_| {}), 2);
        assert_eq!(
            format!("{:?}", drawn_quads(window, cx)),
            format!("{replayed:?}"),
            "the replay draws what a render would"
        );
        assert_eq!(blurs(window, cx), replayed_blurs, "and blurs what a render would");
        assert_eq!(child_hitbox(window, cx).origin, point(px(0.), px(20.)));

        // Moved again by a replay of a replay.
        assert_eq!(draw(window, cx, |root| root.top = px(60.5)), 2);
        assert_eq!(child_hitbox(window, cx).origin, point(px(0.), px(60.5)));
        assert_eq!(drawn_quads(window, cx)[0].bounds.origin.y.0, 121.);
    }

    #[gpui::test]
    fn cached_view_rerendered_when_clipping_changes(cx: &mut TestAppContext) {
        // A 150 px clip: at 0 the child is inside it; at 100 the clip cuts it.
        let (window, _) = open(cx, 0., 150.);
        assert_eq!(draw(window, cx, |_| {}), 1);
        assert_eq!(draw(window, cx, |root| root.top = px(100.)), 2, "cut by the clip: rendered");
        let cut = drawn_quads(window, cx);
        assert_eq!(cut[0].content_mask.bounds.size.height.0, 100., "half of it shows: {cut:?}");
        // Out of the clip entirely: what shows changed again.
        assert_eq!(draw(window, cx, |root| root.top = px(200.)), 3);
        // Moved while out of it: nothing shows before or after, so it is replayed.
        assert_eq!(draw(window, cx, |root| root.top = px(220.)), 3);
        // Back in view: rendered, though nothing of it was painted while it was out.
        assert_eq!(draw(window, cx, |root| root.top = px(20.)), 4);
        assert_eq!(drawn_quads(window, cx).len(), 2, "both quads are drawn again");
    }

    #[gpui::test]
    fn cached_view_rerendered_when_culled_text_comes_into_view(cx: &mut TestAppContext) {
        // 40 px down in a 180 px clip: the child (40..140) shows whole, and its line of text
        // (from 190) is below the clip, so its glyphs are culled, not painted. Without them in
        // its extent, the move below shows the same of it before and after, and it would be
        // replayed with the text missing.
        let (window, _) = open_with(cx, 40., 180., true);
        assert_eq!(draw(window, cx, |_| {}), 1);
        // Moved to the top: the text (from 150) comes into view. What was culled there was
        // never painted, so it is rendered.
        assert_eq!(draw(window, cx, |root| root.top = px(0.)), 2, "rendered");
    }

    // KarUI (M3 Task 12b): a cached view whose parent moves by a fraction of a device pixel.

    /// A 300 x 400 px column: a spacer `top` of its height tall, then a wrapper holding the child,
    /// cached in a 100 px wide box 111.25 px (222.5 device pixels) tall.
    struct Shifted {
        top: f32,
        child: Entity<Child>,
    }

    impl Render for Shifted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut style = crate::StyleRefinement::default().w(px(100.));
            style.exact_height = Some(px(111.25));
            div()
                .w(px(300.))
                .h(px(400.))
                .flex()
                .flex_col()
                .child(div().w(px(300.)).h(crate::relative(self.top)).flex_shrink_0())
                .child(div().flex_shrink_0().child(self.child.clone().cached(style)))
        }
    }

    fn draw_shifted(window: WindowHandle<Shifted>, cx: &mut TestAppContext, top: f32) -> usize {
        let child = window
            .update(cx, |root, _, cx| {
                root.top = top;
                cx.notify();
                root.child.clone()
            })
            .expect("update root");
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
            .expect("draw");
        child.read_with(cx, |child, _| child.renders)
    }

    fn shifted_quads(window: WindowHandle<Shifted>, cx: &mut TestAppContext) -> Vec<Quad> {
        window
            .update(cx, |_, window, _| {
                let mut quads = window.painted_quads();
                quads.sort_by_key(|quad| quad.order);
                quads
                    .into_iter()
                    .map(|mut quad| {
                        quad.content_mask.bounds = quad.bounds.intersect(&quad.content_mask.bounds);
                        quad.order = 0;
                        quad
                    })
                    .collect()
            })
            .expect("quads")
    }

    #[gpui::test]
    fn cached_view_replayed_after_parent_moves_by_a_fraction_of_a_pixel(cx: &mut TestAppContext) {
        // The spacer is 20 device pixels tall, then 40.25 (5.03125% of 800). Snapped in window
        // coordinates, the child's box would be 20..242.5 → 20..242 (222 tall), then
        // 40.25..262.75 → 40..263 (223 tall): a different size, so it would render again.
        // Snapped from its parent's snapped origin, it is 222 tall at both places and moves by
        // the 20 device pixels its parent's snapped origin moved.
        let child = cx.new(|_| Child { renders: 0, ghost: false });
        let window = cx.add_window({
            let child = child.clone();
            move |_, _| Shifted { top: 0.025, child }
        });
        window
            .update(cx, |_, window, _| window.mouse_position = point(px(299.), px(399.)))
            .expect("pointer");
        child.update(cx, |_, cx| cx.notify());
        draw_shifted(window, cx, 0.025);
        child.update(cx, |child, _| child.renders = 1);
        let first = shifted_quads(window, cx);
        assert_eq!(first[0].bounds.origin.y.0, 20.);
        let height = first[0].bounds.size.height.0;

        assert_eq!(draw_shifted(window, cx, 0.050_312_5), 1, "replayed, not rendered");
        let replayed = shifted_quads(window, cx);
        assert_eq!(replayed[0].bounds.origin.y.0, 40., "moved by whole device pixels: {replayed:?}");
        assert_eq!(replayed[0].bounds.size.height.0, height, "at the same size");

        // A fresh render at the same place paints the same.
        child.update(cx, |_, cx| cx.notify());
        assert_eq!(draw_shifted(window, cx, 0.050_312_5), 2);
        assert_eq!(
            format!("{:?}", shifted_quads(window, cx)),
            format!("{replayed:?}"),
            "the replay draws what a render would"
        );
    }

    #[gpui::test]
    fn cached_view_rerendered_when_pointer_moves_relative_to_it(cx: &mut TestAppContext) {
        let (window, _) = open(cx, 0., 600.);
        // A still pointer 50 px down: over the child at 0, which then moves under it.
        point_at(window, cx, point(px(50.), px(50.)));
        assert_eq!(draw(window, cx, |_| {}), 1, "not moved: replayed in place, as in stock GPUI");
        assert_eq!(draw(window, cx, |root| root.top = px(20.)), 2, "over another spot: rendered");
        assert_eq!(draw(window, cx, |root| root.top = px(400.)), 3, "out from under it: rendered");
        assert_eq!(draw(window, cx, |root| root.top = px(420.)), 3, "away from it: replayed");
        // Under the pointer at the same spot relative to it: what is hovered is the same.
        point_at(window, cx, point(px(50.), px(470.)));
        assert_eq!(draw(window, cx, |root| root.top = px(400.)), 4, "came under it: rendered");
        point_at(window, cx, point(px(50.), px(450.)));
        assert_eq!(draw(window, cx, |root| root.top = px(380.)), 4, "same spot: replayed");
    }

    // KarUI (M3 Task 13): a paint-only frame splices the cached root.

    /// A 100 px square whose red channel follows `step`, asking for a paint-only frame each
    /// render; its inner square is green while the outer `group` is hovered.
    struct Pulse {
        step: u8,
        renders: usize,
    }

    impl Render for Pulse {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            window.request_paint_frame();
            div()
                .id("pulse")
                .size_full()
                .bg(crate::rgb(0x100000 * u32::from(self.step)))
                .on_click(|_, _, _| {})
                .child(div().size(px(10.)).bg(crate::rgb(0x0000ff)).group_hover("outer", |s| s.bg(crate::rgb(0x00ff00))))
        }
    }

    /// A still 100 px square with a listener and a line of text (its layout is replayed).
    struct Still;

    impl Render for Still {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("still")
                .size_full()
                .bg(crate::rgb(0x808080))
                .on_click(|_, _, _| {})
                .child(div().size(px(20.)).bg(crate::rgb(0x202020)))
                .child("still text")
        }
    }

    /// A hovered `group` holding the pulse, then the still square, each cached.
    struct SpliceRoot {
        pulse: Entity<Pulse>,
        still: Entity<Still>,
    }

    impl Render for SpliceRoot {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            window.karui_cache_root(true);
            div()
                .size_full()
                .flex()
                .bg(crate::rgb(0x000020))
                .child(
                    div()
                        .id("outer")
                        .group("outer")
                        .size(px(150.))
                        .on_click(|_, _, _| {})
                        .child(self.pulse.clone().cached(crate::StyleRefinement::default().size(px(100.)))),
                )
                .child(self.still.clone().cached(crate::StyleRefinement::default().size(px(100.))))
        }
    }

    /// What the last frame drew: its quads (clipped, in paint order), its hitboxes' bounds and
    /// masks, and how many mouse listeners and dispatch nodes it has.
    fn frame_of(window: WindowHandle<SpliceRoot>, cx: &mut TestAppContext) -> String {
        window
            .update(cx, |_, window, _| {
                let mut quads = window.painted_quads();
                quads.sort_by_key(|quad| quad.order);
                let quads: Vec<_> = quads
                    .into_iter()
                    .map(|mut quad| {
                        quad.content_mask.bounds = quad.bounds.intersect(&quad.content_mask.bounds);
                        quad.order = 0;
                        quad
                    })
                    .collect();
                let frame = &window.rendered_frame;
                let hitboxes: Vec<_> = frame.hitboxes.iter().map(|h| (h.bounds, h.content_mask.bounds)).collect();
                format!(
                    "quads {quads:?}\nhitboxes {hitboxes:?}\nlisteners {} nodes {}",
                    frame.mouse_listeners.len(),
                    frame.dispatch_tree.len()
                )
            })
            .expect("frame")
    }

    fn draw_splice_root(window: WindowHandle<SpliceRoot>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).expect("draw");
    }

    #[gpui::test]
    fn spliced_frame_draws_what_a_full_render_draws(cx: &mut TestAppContext) {
        let pulse = cx.new(|_| Pulse { step: 0, renders: 0 });
        let still = cx.new(|_| Still);
        let window = cx.add_window({
            let pulse = pulse.clone();
            move |_, _| SpliceRoot { pulse, still }
        });
        // The pointer over the pulse's inner square: the group is hovered.
        window.update(cx, |_, window, _| window.mouse_position = point(px(5.), px(5.))).expect("pointer");
        window.update(cx, |_, window, _| window.refresh()).expect("refresh");
        draw_splice_root(window, cx);
        draw_splice_root(window, cx);
        let splices = |cx: &mut TestAppContext| window.update(cx, |_, window, _| window.karui_draws().1).expect("draws");
        let before = splices(cx);
        for step in 1..=3u8 {
            // The pulse's paint-only frame: the root is spliced, the pulse drawn again alone.
            pulse.update(cx, |pulse, _| pulse.step = step);
            let renders = pulse.read_with(cx, |pulse, _| pulse.renders);
            // (The test platform draws the window as the callbacks' notifications flush.)
            window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).expect("next frame");
            draw_splice_root(window, cx);
            assert_eq!(pulse.read_with(cx, |pulse, _| pulse.renders), renders + 1, "the pulse rendered");
            assert_eq!(splices(cx), before + u64::from(step), "the root was spliced");
            let spliced = frame_of(window, cx);
            // The same state drawn by a full render.
            window.update(cx, |_, window, _| window.refresh()).expect("refresh");
            draw_splice_root(window, cx);
            let full = frame_of(window, cx);
            assert_eq!(spliced, full, "a spliced frame draws what a full render draws");
        }
        // The group-hover style was drawn (the comparison would miss it were both frames without).
        let green = window
            .update(cx, |_, window, _| {
                window.painted_quads().iter().any(|quad| quad.background.as_solid().is_some_and(|c| {
                    let c = c.to_rgb();
                    c.g > 0.99 && c.r < 0.01 && c.b < 0.01
                }))
            })
            .expect("quads");
        assert!(green, "the hovered group's style is drawn");
    }

    // KarUI (M3 CI fix): a cached view inside a deferred draw that was replayed.

    /// Renders a line of text and counts its renders (drawn cached in the overlay).
    struct Inner {
        renders: usize,
    }

    impl Render for Inner {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            div().size_full().child("inner text")
        }
    }

    /// A cached view holding a deferred overlay: a line of text, then `inner`, cached.
    struct Holder {
        inner: Entity<Inner>,
    }

    impl Render for Holder {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(crate::deferred(
                div()
                    .w(px(200.))
                    .h(px(100.))
                    .child("overlay text")
                    .child(self.inner.clone().cached(crate::StyleRefinement::default().size(px(50.)))),
            ))
        }
    }

    /// The holder, cached, then two lines of text (shaped before the holder prepaints).
    struct OverlayRoot {
        holder: Entity<Holder>,
    }

    impl Render for OverlayRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .h(px(400.))
                .child(self.holder.clone().cached(crate::StyleRefinement::default().size(px(200.))))
                .child(div().child("line 1"))
                .child(div().child("line 2"))
        }
    }

    /// A replayed range copies the output of the cached views inside it, not their recorded
    /// ranges. Here the holder is replayed in place (its overlay with it) earlier in the frame's
    /// line layouts than it was drawn (the root's text, which comes first, kept its measurement
    /// and isn't shaped again), so `inner`'s recorded range no longer points at its own line
    /// layouts. When the holder renders again, its overlay is prepainted outside its `refreshing`
    /// scope, and `inner` must render, not replay that range: replayed, it read other views' line
    /// layouts, or past the end of them (a panic in `reuse_layouts`: HML's edit menu over its
    /// Settings dialog with the CI runner's fonts).
    #[gpui::test]
    fn cached_view_in_a_replayed_overlay_renders_after_its_output_moved(cx: &mut TestAppContext) {
        let inner = cx.new(|_| Inner { renders: 0 });
        let holder = cx.new({
            let inner = inner.clone();
            move |_| Holder { inner }
        });
        let window = cx.add_window({
            let holder = holder.clone();
            move |_, _| OverlayRoot { holder }
        });
        // Draws once, the holder notified first when `holder_too` (in the same update, so the
        // test platform draws nothing in between), and returns inner's renders.
        let draw = |cx: &mut TestAppContext, holder_too: bool| {
            cx.update_window(window.into(), |_, window, cx| {
                if holder_too {
                    holder.update(cx, |_, cx| cx.notify());
                }
                window.draw(cx).clear(cx)
            })
            .expect("draw");
            inner.read_with(cx, |inner, _| inner.renders)
        };
        let first = draw(cx, true);
        assert!(first >= 1, "inner rendered");
        // The holder renders; inner, drawn last frame, is replayed.
        assert_eq!(draw(cx, true), first, "inner replayed");
        // The holder is replayed in place, its overlay with it: the root's text kept its
        // measurement and isn't shaped again, so they sit a line layout or two earlier.
        assert_eq!(draw(cx, false), first, "the holder replayed, inner in it");
        // The holder renders: inner's recorded range is from the frame before last.
        assert_eq!(draw(cx, true), first + 1, "inner rendered, its recorded range was stale");
        // Drawn last frame, its range is current again: replayed.
        assert_eq!(draw(cx, true), first + 1, "inner replayed");
    }

    // KarUI (M3 CI fix): a cached view lays its content out at its box's unsnapped size.

    /// Records the unsnapped width it is laid out at (the full width of its parent).
    struct WidthProbe(std::rc::Rc<std::cell::Cell<f32>>);

    impl crate::Element for WidthProbe {
        type RequestLayoutState = crate::LayoutId;
        type PrepaintState = ();

        fn id(&self) -> Option<crate::ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            window: &mut Window,
            cx: &mut crate::App,
        ) -> (crate::LayoutId, crate::LayoutId) {
            let mut style = crate::Style::default();
            style.size.width = crate::relative(1.).into();
            style.size.height = px(10.).into();
            let id = window.request_layout(style, None, cx);
            (id, id)
        }

        fn prepaint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            _: crate::Bounds<Pixels>,
            layout: &mut crate::LayoutId,
            window: &mut Window,
            _: &mut crate::App,
        ) {
            self.0.set(f32::from(window.unsnapped_layout_size(*layout).width));
        }

        fn paint(
            &mut self,
            _: Option<&crate::GlobalElementId>,
            _: Option<&crate::InspectorElementId>,
            _: crate::Bounds<Pixels>,
            _: &mut crate::LayoutId,
            _: &mut (),
            _: &mut Window,
            _: &mut crate::App,
        ) {
        }
    }

    struct Measured(std::rc::Rc<std::cell::Cell<f32>>);

    impl Render for Measured {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(WidthProbe(self.0.clone()))
        }
    }

    /// The measured view, cached in a box 100.3 px wide (`exact_width`, not snapped).
    struct ExactBox {
        measured: Entity<Measured>,
    }

    impl Render for ExactBox {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut style = crate::StyleRefinement::default().h(px(50.));
            style.size.width = Some(px(100.3).into());
            style.exact_width = Some(px(100.3));
            div().w(px(300.)).h(px(300.)).child(self.measured.clone().cached(style))
        }
    }

    /// A cached piece's box takes the unsnapped size it was measured at (`exact_width`), and its
    /// content must be laid out at that size too, as it was when measured in its parent. Laid out
    /// at the box's snapped size (100.5 px here), a line of text that just fit wrapped, the
    /// piece's image changed size, and the host measured it again: it flipped between the two
    /// every few frames (an HML card title with the CI runner's fonts).
    #[gpui::test]
    fn cached_view_lays_out_its_content_at_the_unsnapped_box_size(cx: &mut TestAppContext) {
        let width = std::rc::Rc::new(std::cell::Cell::new(0.));
        let measured = cx.new({
            let width = width.clone();
            move |_| Measured(width)
        });
        let window = cx.add_window(move |_, _| ExactBox { measured });
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).expect("draw");
        assert!((width.get() - 100.3).abs() < 0.01, "laid out at {}", width.get());
    }
}
