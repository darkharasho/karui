//! A [`TextInput`] over several lines (a `<textarea>`): the text wraps to the field's width, Enter
//! inserts a line break, Up/Down/PageUp/PageDown and Home/End move by visual (wrapped) line, and
//! the field scrolls inside itself to keep the caret in view. `rows` sets its minimum height.
//!
//! Ported from sai-rs (`crates/ui/src/text_input.rs`, its multi-line layout and vertical movement),
//! without its growing to `max_lines`: a textarea is as tall as its box, at least `rows` lines.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Div, ElementId, ElementInputHandler, Entity, GlobalElementId, Hsla, LayoutId,
    Axis, MouseMoveEvent, PaintQuad, Pixels, Point, ScrollEvent, ScrollbarMode, SharedString, Style, TextRun,
    UnderlineStyle, Window, WrappedLine, actions, fill, point, prelude::*, px, relative, size,
};

use gpui::EntityInputHandler as _;

use super::TextInput;
#[cfg(test)]
use super::CONTEXT;
use crate::scrollbar::{Extent, Scrolls};

actions!(
    karui_textarea,
    [
        Newline,
        Up,
        Down,
        SelectUp,
        SelectDown,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        TextStart,
        TextEnd,
        SelectTextStart,
        SelectTextEnd,
    ]
);

/// Key context of a multi-line field, on top of [`super::CONTEXT`] (whose bindings it keeps).
const TEXTAREA: &str = "KarUITextArea";

/// Both contexts, as the field's `key_context` (checked against the two names by a test).
pub(super) const CONTEXTS: &str = "KarUITextInput KarUITextArea";

/// `rows` a `<textarea>` has without the attribute (as in a browser).
pub const DEFAULT_ROWS: usize = 2;

/// Binds the keys only a multi-line field has. Called from [`super::bind_keys`].
pub(super) fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding as K;
    let c = Some(TEXTAREA);
    cx.bind_keys([
        K::new("enter", Newline, c),
        K::new("shift-enter", Newline, c),
        K::new("up", Up, c),
        K::new("down", Down, c),
        K::new("shift-up", SelectUp, c),
        K::new("shift-down", SelectDown, c),
        K::new("pageup", PageUp, c),
        K::new("pagedown", PageDown, c),
        K::new("shift-pageup", SelectPageUp, c),
        K::new("shift-pagedown", SelectPageDown, c),
        K::new(if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" }, TextStart, c),
        K::new(if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" }, TextEnd, c),
        K::new(if cfg!(target_os = "macos") { "cmd-shift-up" } else { "ctrl-shift-home" }, SelectTextStart, c),
        K::new(if cfg!(target_os = "macos") { "cmd-shift-down" } else { "ctrl-shift-end" }, SelectTextEnd, c),
    ]);
}

/// `text` with every `\r\n` and lone `\r` turned into `\n` (a Windows clipboard, a page's value).
pub(crate) fn unix_breaks(text: &str) -> Cow<'_, str> {
    if text.contains('\r') { Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n")) } else { Cow::Borrowed(text) }
}

/// Where a multi-line field is scrolled to, shared with its scrollbar.
#[derive(Default)]
pub(crate) struct TextScroll {
    /// How far the content is scrolled up.
    top: Cell<Pixels>,
    content_h: Cell<Pixels>,
    /// How much of the content shows.
    view_h: Cell<Pixels>,
    /// The space beside the text for the scrollbar, as last laid out.
    gutter: Cell<Pixels>,
}

impl Scrolls for TextScroll {
    fn extent(&self, axis: Axis) -> Extent {
        match axis {
            Axis::Vertical => Extent {
                client: self.view_h.get().into(),
                content: self.content_h.get().into(),
                offset: self.top.get().into(),
                gutter: self.gutter.get().into(),
            },
            Axis::Horizontal => Extent::default(),
        }
    }

    fn scroll_to(&self, _: Axis, offset: f32) {
        self.top.set(px(offset));
    }
}

/// What a multi-line field keeps between frames.
pub(super) struct Multi {
    /// Minimum height, in lines.
    rows: usize,
    /// The laid-out lines of the last frame: each logical line's start byte, its top (in the
    /// content, before scrolling) and its wrapped layout. Empty while the placeholder shows.
    lines: Vec<(usize, Pixels, WrappedLine)>,
    line_height: Pixels,
    scroll: Rc<TextScroll>,
    /// When the scrollbar takes space, and how much.
    scrollbar: (ScrollbarMode, Pixels),
    /// Scroll the caret into view at the next frame (it moved, or the text changed).
    autoscroll: bool,
    /// The x Up/Down keep to while moving through shorter lines.
    goal_x: Option<Pixels>,
    /// The caret sits at a soft wrap and is drawn at the end of the row it ends (End, or a click
    /// or Up/Down past the end of a row), not at the start of the next. Any other move clears it.
    upstream: bool,
}

impl Multi {
    fn new() -> Self {
        Multi {
            rows: DEFAULT_ROWS,
            lines: Vec::new(),
            line_height: px(16.),
            scroll: Rc::default(),
            scrollbar: (ScrollbarMode::Never, px(0.)),
            autoscroll: false,
            goal_x: None,
            upstream: false,
        }
    }

    /// The caret moved, or the text changed under it: bring it into view, forget the goal column.
    pub(super) fn caret_moved(&mut self) {
        self.autoscroll = true;
        self.goal_x = None;
        self.upstream = false;
    }

    /// Leave the scroll where it is at the next frame.
    pub(super) fn keep_scroll(&mut self) {
        self.autoscroll = false;
    }

    /// Where byte `offset` is drawn, in the content (before scrolling); `upstream`: at a soft
    /// wrap, at the end of the row it ends.
    fn position(&self, offset: usize, upstream: bool) -> Point<Pixels> {
        locate(&self.lines, offset, self.line_height, upstream)
    }

    /// The byte offset closest to `pos` (in the content, before scrolling), and whether it is the
    /// end of a soft-wrapped row (the caret then stays on that row: see `upstream`). Below the
    /// last line: the end of the text.
    fn index(&self, pos: Point<Pixels>, len: usize) -> (usize, bool) {
        let Some(first) = self.lines.first() else { return (0, false) };
        if pos.y >= self.scroll.content_h.get() {
            return (len, false);
        }
        let lh = self.line_height;
        let (start, y, line) = self.lines.iter().rev().find(|(_, y, _)| *y <= pos.y).unwrap_or(first);
        let ends = row_ends(line);
        let i = (((pos.y - *y).max(px(0.)) / lh) as usize).min(ends.len() - 1);
        let row_start = if i == 0 { 0 } else { ends[i - 1] };
        let layout = &line.unwrapped_layout;
        let x = pos.x.max(px(0.)) + layout.x_for_index(row_start);
        let ix = layout.closest_index_for_x(x).clamp(row_start, ends[i]);
        let upstream = ix == ends[i] && i + 1 < ends.len();
        ((start + ix).min(len), upstream)
    }

    /// The visual row holding `offset` (see `upstream`), as byte offsets, and whether it ends at a
    /// soft wrap (not at a line break or the end of the text).
    fn row(&self, offset: usize, upstream: bool) -> Option<(Range<usize>, bool)> {
        let (start, _, line) = self.lines.iter().rev().find(|(start, _, _)| *start <= offset)?;
        let ends = row_ends(line);
        let i = row_of(&ends, offset - start, upstream);
        let row_start = if i == 0 { 0 } else { ends[i - 1] };
        Some((start + row_start..start + ends[i], i + 1 < ends.len()))
    }

    /// Lines that fit in the field (at least one).
    fn page(&self, view_h: Pixels) -> f32 {
        (view_h / self.line_height).floor().max(1.)
    }
}

impl TextInput {
    /// Make the field a multi-line one (a `<textarea>`), or a single-line one.
    pub fn multi_line(mut self, on: bool) -> Self {
        self.multi = on.then(|| Box::new(Multi::new()));
        self
    }

    pub fn is_multi_line(&self) -> bool {
        self.multi.is_some()
    }

    /// A `<textarea>`'s `rows`: its minimum height in lines.
    pub fn set_rows(&mut self, rows: usize, cx: &mut Context<Self>) {
        if let Some(multi) = &mut self.multi
            && multi.rows != rows.max(1)
        {
            multi.rows = rows.max(1);
            cx.notify();
        }
    }

    /// When a `<textarea>`'s scrollbar takes space beside the text, and how much.
    pub(crate) fn set_scrollbar(&mut self, mode: ScrollbarMode, width: Pixels, cx: &mut Context<Self>) {
        if let Some(multi) = &mut self.multi
            && multi.scrollbar != (mode, width)
        {
            multi.scrollbar = (mode, width);
            cx.notify();
        }
    }

    /// What a multi-line field's scrollbar shows and moves.
    pub(crate) fn text_scroll(&self) -> Option<Rc<TextScroll>> {
        self.multi.as_ref().map(|m| m.scroll.clone())
    }

    /// How far the field's text is scrolled up (0 for a single-line field).
    pub fn scroll_top(&self) -> Pixels {
        self.multi.as_ref().map_or(px(0.), |m| m.scroll.top.get())
    }

    /// How tall the field's wrapped text is (0 for a single-line field).
    #[doc(hidden)]
    pub fn content_height(&self) -> Pixels {
        self.multi.as_ref().map_or(px(0.), |m| m.scroll.content_h.get())
    }

    /// The logical line holding `offset` (without its `\n`); the whole text in a single-line field.
    pub(super) fn line_span(&self, offset: usize) -> Range<usize> {
        if self.multi.is_none() {
            return 0..self.content.len();
        }
        let offset = offset.min(self.content.len());
        let start = self.content[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = self.content[offset..].find('\n').map_or(self.content.len(), |i| offset + i);
        start..end
    }

    /// Home/End: to the start or end of the visual row (of the text, in a single-line field).
    pub(super) fn to_row_edge(&mut self, end: bool, select: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let row = self.multi.as_ref().and_then(|m| m.row(cursor, m.upstream));
        // End of a soft-wrapped row: its true end, drawn at the end of that row.
        let upstream = end && matches!(row, Some((_, true)));
        let target = match row {
            Some((row, _)) => if end { row.end } else { row.start },
            None if self.multi.is_some() => {
                let line = self.line_span(cursor);
                if end { line.end } else { line.start }
            }
            None => if end { self.content.len() } else { 0 },
        };
        self.go(target, select, upstream, cx);
    }

    /// Moves the caret to `target` (or, `select`, the selection's moving end), drawn at the end of
    /// the row before when it is a soft wrap and `upstream`.
    fn go(&mut self, target: usize, select: bool, upstream: bool, cx: &mut Context<Self>) {
        if select { self.select_to(target, cx) } else { self.move_to(target, cx) }
        if let Some(multi) = &mut self.multi {
            multi.upstream = upstream;
        }
    }

    /// The byte offset under window position `position` in a multi-line field.
    pub(super) fn place(&self, position: Point<Pixels>) -> usize {
        self.hit(position).0
    }

    /// The byte offset under window position `position` in a multi-line field, and whether it is
    /// the end of a soft-wrapped row.
    fn hit(&self, position: Point<Pixels>) -> (usize, bool) {
        let (Some(multi), Some(bounds)) = (self.multi.as_ref(), self.last_bounds) else { return (0, false) };
        if self.content.is_empty() {
            return (0, false);
        }
        let local = point(position.x - bounds.left(), position.y - bounds.top() + multi.scroll.top.get());
        multi.index(local, self.content.len())
    }

    /// A click at `position`: the caret goes there, or (`extend`) the selection grows to it.
    pub(super) fn point_at(&mut self, position: Point<Pixels>, extend: bool, cx: &mut Context<Self>) {
        match self.multi {
            Some(_) => {
                let (ix, upstream) = self.hit(position);
                self.go(ix, extend, upstream, cx);
            }
            None => {
                let ix = self.index_for_mouse_position(position);
                if extend { self.select_to(ix, cx) } else { self.move_to(ix, cx) }
            }
        }
    }

    /// The byte offset under window position `position`.
    pub(super) fn index_at(&self, position: Point<Pixels>) -> usize {
        match self.multi {
            Some(_) => self.place(position),
            None => self.index_for_mouse_position(position),
        }
    }

    /// Where `range` is drawn (for an input method's candidate window), in a multi-line field.
    pub(super) fn wrapped_bounds(&self, range: Range<usize>, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let multi = self.multi.as_ref()?;
        let lh = multi.line_height;
        let origin = bounds.origin - point(px(0.), multi.scroll.top.get());
        let (a, b) = (multi.position(range.start, false), multi.position(range.end, false));
        let end = if b.y > a.y { point(bounds.size.width, a.y + lh) } else { point(b.x, b.y + lh) };
        Some(Bounds::from_corners(origin + a, origin + end))
    }

    /// Moves the caret `rows` visual rows down (up when negative), keeping to its column. Past the
    /// first or last row it goes to the start or end of the text, as in a browser.
    fn vertical(&mut self, rows: f32, select: bool, cx: &mut Context<Self>) {
        let Some(multi) = self.multi.as_ref() else { return };
        let len = self.content.len();
        let (target, upstream, goal) = if multi.lines.is_empty() {
            (if rows < 0. { 0 } else { len }, false, None)
        } else {
            let p = multi.position(self.cursor_offset(), multi.upstream);
            let goal = multi.goal_x.unwrap_or(p.x);
            let lh = multi.line_height;
            let y = p.y + lh * rows + lh / 2.;
            let (target, upstream) = if y < px(0.) { (0, false) } else { multi.index(point(goal, y), len) };
            (target, upstream, Some(goal))
        };
        self.go(target, select, upstream, cx);
        if let Some(multi) = &mut self.multi {
            multi.goal_x = goal;
        }
    }

    /// One page of rows: what fits in the field.
    fn page_rows(&self) -> f32 {
        match (self.multi.as_ref(), self.last_bounds) {
            (Some(multi), Some(b)) => multi.page(b.size.height),
            _ => 1.,
        }
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, "\n", window, cx);
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1., false, cx);
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1., false, cx);
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1., true, cx);
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1., true, cx);
    }
    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-self.page_rows(), false, cx);
    }
    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(self.page_rows(), false, cx);
    }
    fn select_page_up(&mut self, _: &SelectPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-self.page_rows(), true, cx);
    }
    fn select_page_down(&mut self, _: &SelectPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(self.page_rows(), true, cx);
    }
    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }
    fn text_end(&mut self, _: &TextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }
    fn select_text_start(&mut self, _: &SelectTextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }
    fn select_text_end(&mut self, _: &SelectTextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    /// The wheel over the field's box.
    pub(crate) fn on_scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(multi) = self.multi.as_mut() else { return };
        let (top, max) = (multi.scroll.top.get(), (multi.scroll.content_h.get() - multi.scroll.view_h.get()).max(px(0.)));
        if max <= px(0.) {
            // Nothing to scroll: the page behind scrolls.
            return;
        }
        let dy = event.delta.pixel_delta(multi.line_height).y;
        let next = (top - dy).max(px(0.)).min(max);
        if next == top {
            // At the end already: let the page behind scroll.
            return;
        }
        multi.scroll.top.set(next);
        multi.autoscroll = false;
        cx.stop_propagation();
        cx.notify();
    }

    /// The multi-line field's actions and its text element, on the field's root `div`.
    pub(super) fn render_multi(&self, field: Div, cx: &mut Context<Self>) -> Div {
        field
            .flex_col()
            .w_full()
            .h_full()
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::select_text_start))
            .on_action(cx.listener(Self::select_text_end))
            .child(MultiLineElement { input: cx.entity() })
    }
}

/// Where each visual row of `line` ends (byte offsets in the line); the last is its length.
fn row_ends(line: &WrappedLine) -> Vec<usize> {
    line.wrap_boundaries()
        .iter()
        .map(|b| line.runs()[b.run_ix].glyphs[b.glyph_ix].index)
        .chain([line.len()])
        .collect()
}

/// The row of `offset` (in the line) given the rows' `ends`. An offset at a soft wrap is at the
/// start of the next row, as a browser draws the caret, unless `upstream`: then it ends the row.
fn row_of(ends: &[usize], offset: usize, upstream: bool) -> usize {
    let i = ends.iter().position(|end| offset < *end).unwrap_or(ends.len() - 1);
    if upstream && i > 0 && offset == ends[i - 1] { i - 1 } else { i }
}

/// Where byte `offset` of the text laid out as `lines` is drawn, in the content.
fn locate(lines: &[(usize, Pixels, WrappedLine)], offset: usize, lh: Pixels, upstream: bool) -> Point<Pixels> {
    let Some((start, y, line)) = lines.iter().rev().find(|(start, _, _)| *start <= offset) else {
        return point(px(0.), px(0.));
    };
    let at = (offset - start).min(line.len());
    let ends = row_ends(line);
    let i = row_of(&ends, at, upstream);
    let row_start = if i == 0 { 0 } else { ends[i - 1] };
    let layout = &line.unwrapped_layout;
    let x = layout.x_for_index(at) - layout.x_for_index(row_start);
    point(x, *y + lh * i as f32)
}

/// The wrapped, scrolled text of a multi-line field.
struct MultiLineElement {
    input: Entity<TextInput>,
}

struct MultiPrepaint {
    lines: Vec<(usize, Pixels, WrappedLine)>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    scroll: Pixels,
    line_height: Pixels,
}

/// The runs of `len` bytes of text in `color`, with `marked` (what an input method is composing)
/// underlined.
fn runs(len: usize, font: gpui::Font, color: Hsla, marked: Option<&Range<usize>>) -> Vec<TextRun> {
    let run = TextRun { len, font, color, background_color: None, underline: None, strikethrough: None };
    let Some(marked) = marked.filter(|m| m.end <= len) else { return vec![run] };
    let underline = UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false };
    [
        TextRun { len: marked.start, ..run.clone() },
        TextRun { len: marked.end - marked.start, underline: Some(underline), ..run.clone() },
        TextRun { len: len - marked.end, ..run },
    ]
    .into_iter()
    .filter(|r| r.len > 0)
    .collect()
}

impl Element for MultiLineElement {
    type RequestLayoutState = ();
    type PrepaintState = MultiPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // `rows` lines tall unless the box makes it taller (or shorter): the text scrolls inside.
        let rows = self.input.read(cx).multi.as_ref().map_or(DEFAULT_ROWS, |m| m.rows);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_basis = (window.line_height() * rows as f32).into();
        style.flex_grow = 1.;
        style.flex_shrink = 1.;
        style.min_size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> MultiPrepaint {
        let style = window.text_style();
        let lh = window.line_height();
        let caret = style.color;
        let input = self.input.read(cx);
        let Some(multi) = input.multi.as_ref() else {
            return MultiPrepaint { lines: Vec::new(), cursor: None, selection: Vec::new(), scroll: px(0.), line_height: lh };
        };
        let placeholder = input.content.is_empty();
        let (text, color): (SharedString, Hsla) = if placeholder {
            (input.placeholder.clone(), input.placeholder_color.unwrap_or(Hsla { a: caret.a * 0.5, ..caret }))
        } else {
            (input.content.clone(), caret)
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let marked = if placeholder { None } else { input.marked_range.as_ref() };
        let runs = runs(text.len(), style.font(), color, marked);
        let view_h = bounds.size.height;
        let lay_out = |width: Pixels| {
            let shaped = window.text_system().shape_text(text.clone(), font_size, &runs, Some(width), None).unwrap_or_default();
            let mut lines = Vec::with_capacity(shaped.len());
            let (mut y, mut start) = (px(0.), 0);
            for line in shaped {
                let h = line.size(lh).height.max(lh);
                let len = line.len();
                lines.push((start, y, line));
                y += h;
                // The `\n` shape_text split on.
                start += len + 1;
            }
            (lines, y.max(lh))
        };
        // As for a box (`docs/notes/vendor-gpui.md`): the scrollbar takes its space once the text
        // overflows by 1 px without it.
        let overflows = |content_h: Pixels| content_h >= view_h + px(1.);
        let (mode, thickness) = multi.scrollbar;
        let beside = (bounds.size.width - thickness).max(px(1.));
        // Text with too many line breaks needs no layout without it.
        let known = match mode {
            ScrollbarMode::Never => false,
            ScrollbarMode::Auto => overflows(lh * text.split('\n').count() as f32),
            ScrollbarMode::Always => true,
        };
        let (mut gutter, mut width) = if known { (thickness, beside) } else { (px(0.), bounds.size.width) };
        let (mut lines, mut content_h) = lay_out(width);
        if !known && mode == ScrollbarMode::Auto && overflows(content_h) {
            (gutter, width) = (thickness, beside);
            (lines, content_h) = lay_out(width);
        }
        // Positions in the content, from this frame's layout.
        let pos = |offset: usize| locate(&lines, offset, lh, false);
        // The caret keeps to the row it ends at a soft wrap when it went there that way.
        let caret_at = locate(&lines, input.cursor_offset(), lh, multi.upstream);
        let mut scroll = multi.scroll.top.get();
        if multi.autoscroll && !placeholder {
            let c = caret_at.y;
            if c < scroll {
                scroll = c;
            } else if c + lh > scroll + view_h {
                scroll = c + lh - view_h;
            }
        }
        let scroll = scroll.min((content_h - view_h).max(px(0.))).max(px(0.));
        // Before the scrollbar is laid out: the box around the field does that after it.
        multi.scroll.top.set(scroll);
        multi.scroll.content_h.set(content_h);
        multi.scroll.view_h.set(view_h);
        multi.scroll.gutter.set(gutter);
        let origin = bounds.origin - point(px(0.), scroll);
        let sel = input.selected_range.clone();
        let mut selection = Vec::new();
        let mut cursor = None;
        if placeholder || sel.is_empty() {
            let p = if placeholder { point(px(0.), px(0.)) } else { caret_at };
            cursor = Some(fill(Bounds::new(origin + p, size(px(1.), lh)), caret));
        } else {
            let (a, b) = (pos(sel.start), pos(sel.end));
            let color = Hsla { a: 0.35, ..caret };
            let right = width;
            if a.y == b.y {
                selection.push(fill(Bounds::from_corners(origin + a, origin + point(b.x, b.y + lh)), color));
            } else {
                selection.push(fill(Bounds::from_corners(origin + a, origin + point(right, a.y + lh)), color));
                if b.y > a.y + lh {
                    selection.push(fill(Bounds::from_corners(origin + point(px(0.), a.y + lh), origin + point(right, b.y)), color));
                }
                selection.push(fill(Bounds::from_corners(origin + point(px(0.), b.y), origin + point(b.x, b.y + lh)), color));
            }
        }
        MultiPrepaint { lines, cursor, selection, scroll, line_height: lh }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut MultiPrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let lh = prepaint.line_height;
        let origin = bounds.origin - point(px(0.), prepaint.scroll);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for q in prepaint.selection.drain(..) {
                window.paint_quad(q);
            }
            // Only the lines in view are painted: a config file can be thousands of lines.
            for (_, y, line) in &prepaint.lines {
                let top = origin.y + *y;
                let h = line.size(lh).height.max(lh);
                if top + h < bounds.top() || top > bounds.bottom() {
                    continue;
                }
                line.paint(point(origin.x, top), lh, gpui::TextAlign::Left, Some(bounds), window, cx).ok();
            }
            if focus_handle.is_focused(window)
                && let Some(c) = prepaint.cursor.take()
            {
                window.paint_quad(c);
            }
        });
        // A drag that leaves the field keeps selecting (and scrolls it, see `autoscroll`).
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() && event.dragging() {
                input.update(cx, |input, cx| {
                    if input.is_selecting {
                        let (ix, upstream) = input.hit(event.position);
                        input.go(ix, true, upstream, cx);
                    }
                });
            }
        });
        let placeholder = self.input.read(cx).content.is_empty();
        let lines = std::mem::take(&mut prepaint.lines);
        self.input.update(cx, |input, _| {
            input.last_bounds = Some(bounds);
            input.last_layout = None;
            if let Some(multi) = &mut input.multi {
                multi.lines = if placeholder { Vec::new() } else { lines };
                multi.line_height = lh;
                multi.autoscroll = false;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contexts_name_both() {
        assert_eq!(CONTEXTS, format!("{CONTEXT} {TEXTAREA}"));
    }

    #[test]
    fn breaks_become_unix() {
        assert_eq!(unix_breaks("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert!(matches!(unix_breaks("a\nb"), Cow::Borrowed(_)));
    }
}
