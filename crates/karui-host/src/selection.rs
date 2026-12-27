//! Text selection in selection blocks (Tailwind `select-text`; `select-all` too): drag,
//! double-click (word), triple-click (line) and Shift+click select within one block's text,
//! nested text nodes included, never across blocks. Copy (Ctrl/Cmd+C, `webContents.copy()`) takes
//! the selected text, and a left press anywhere else clears it (unless the page prevents the
//! `mousedown`, as a menu item does: then the selection is put back).
//!
//! The selection is (block, anchor, head): UTF-8 offsets into the block's text, which is its text
//! nodes' drawn text in tree order, with a line break between the runs that sit in different
//! block-level children. Nothing of it is copied while selecting: each frame lists the drawn text
//! nodes of every block (their shared strings and text layouts), and the highlight is painted
//! under the visible rows at paint time, so a 10,000-line `<pre>` neither reshapes nor grows when
//! selected.
//!
//! The block the last press went to is the focused text block of owner decision O1:
//! `window.getSelection()` reads the selection the host last sent in a
//! `{"type":"selectionchange","text":…}` event (`""` when cleared). It is sent when a press, a
//! drag's release, a command or a removed block changes what is selected.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    Keystroke, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString,
    StyledText, TextLayout, WeakEntity, Window, fill, point, px,
};
use gpui::Focusable as _;
use karui_electron::EditCommand;
use karui_tree::{Decl, Tag};
use serde_json::json;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::view::{Builder, WindowView};

/// Whether an element is a selection block: its style says `select-text` (or `select-all`).
/// A `karui-markdown` is one unless its style says `select-none`.
pub(crate) fn is_selection_block(tag: &Tag, decl: &Decl) -> bool {
    decl.select_text.unwrap_or(*tag == Tag::Markdown)
}

/// One text node drawn in a block this frame.
struct Piece {
    /// Its offset in the block's text.
    start: usize,
    /// A line break (one byte, `\n`) sits before it in the block's text.
    break_before: bool,
    text: SharedString,
    layout: TextLayout,
    /// Where it was drawn (set when it is laid out).
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Which text it is: the text node, and the address and length of the tree's string (a new
    /// text is a new string).
    source: Source,
}

/// A text node's identity and its tree string's address and length.
pub(crate) type Source = (u64, usize, usize);

/// Builds a text's runs from the text style it inherits, when it is laid out.
pub(crate) type RunsFor = Rc<dyn Fn(&gpui::TextStyle) -> Vec<gpui::TextRun>>;

impl Piece {
    fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

/// A selection block's text as drawn this frame.
#[derive(Default)]
struct Block {
    pieces: Vec<Piece>,
    len: usize,
    /// `select-all`: a press selects the whole text.
    select_all: bool,
}

impl Block {
    /// Whether this block's text is still the one `sources` were taken from.
    fn same_text(&self, sources: &[Source]) -> bool {
        self.pieces.iter().map(|p| p.source).eq(sources.iter().copied())
    }

    /// The text in `range`.
    fn text(&self, range: Range<usize>) -> String {
        let mut out = String::with_capacity(range.len());
        for piece in &self.pieces {
            if piece.break_before && range.start < piece.start && range.end >= piece.start {
                out.push('\n');
            }
            let (from, to) = (range.start.max(piece.start), range.end.min(piece.end()));
            if from < to {
                let text = piece.text.as_ref();
                out.push_str(&text[floor_char(text, from - piece.start)..floor_char(text, to - piece.start)]);
            }
        }
        out
    }

    /// The offset under (or nearest to) `pos`, among the text drawn last frame.
    fn hit(&self, pos: Point<Pixels>) -> usize {
        let drawn = || self.pieces.iter().filter_map(|p| Some((p, p.bounds.get()?)));
        if let Some((piece, b)) = drawn().find(|(_, b)| b.contains(&pos)) {
            return piece.start + index_at(&piece.layout, b, pos);
        }
        // Beside some text: the nearest point on its row.
        let beside = drawn()
            .filter(|(_, b)| b.top() <= pos.y && pos.y < b.bottom())
            .min_by(|(_, a), (_, b)| x_distance(a, pos.x).total_cmp(&x_distance(b, pos.x)));
        if let Some((piece, b)) = beside {
            return piece.start + index_at(&piece.layout, b, pos);
        }
        // Above or between: the start of the first text below; below it all: the end.
        drawn().find(|(_, b)| b.top() > pos.y).map_or(self.len, |(piece, _)| piece.start)
    }

    /// The piece holding `offset` (at its end counts).
    fn piece_at(&self, offset: usize) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.start <= offset && offset <= p.end())
    }

    /// The word (or run of spaces or punctuation) around `offset`, within its text node and line.
    fn word(&self, offset: usize) -> Range<usize> {
        let Some(piece) = self.piece_at(offset) else { return offset..offset };
        let text = piece.text.as_ref();
        let at = floor_char(text, offset - piece.start);
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        for (i, word) in text[line_start..line_end].split_word_bound_indices() {
            let (from, to) = (line_start + i, line_start + i + word.len());
            if at < to || to == line_end {
                return piece.start + from..piece.start + to;
            }
        }
        offset..offset
    }

    /// The line around `offset`: between the line breaks before and after it.
    fn line(&self, offset: usize) -> Range<usize> {
        let (mut start, mut end) = (0, self.len);
        for piece in &self.pieces {
            if piece.break_before && piece.start > 0 {
                let at = piece.start - 1;
                if at < offset {
                    start = start.max(piece.start);
                } else {
                    end = end.min(at);
                    break;
                }
            }
            let text = piece.text.as_ref();
            if piece.end() < offset {
                if let Some(i) = text.rfind('\n') {
                    start = start.max(piece.start + i + 1);
                }
            } else if piece.start > offset {
                if let Some(i) = text.find('\n') {
                    end = end.min(piece.start + i);
                    break;
                }
            } else {
                let at = floor_char(text, offset - piece.start);
                if let Some(i) = text[..at].rfind('\n') {
                    start = start.max(piece.start + i + 1);
                }
                if let Some(i) = text[at..].find('\n') {
                    end = end.min(piece.start + at + i);
                    break;
                }
            }
        }
        start..end.max(start)
    }
}

fn x_distance(b: &Bounds<Pixels>, x: Pixels) -> f32 {
    if x < b.left() {
        f32::from(b.left() - x)
    } else if x > b.right() {
        f32::from(x - b.right())
    } else {
        0.0
    }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The offset in a laid-out text nearest to `pos` (clamped into its rows).
fn index_at(layout: &TextLayout, bounds: Bounds<Pixels>, pos: Point<Pixels>) -> usize {
    let line_height = layout.line_height();
    let lines = layout.line_layouts();
    let (mut top, mut start) = (bounds.top(), 0);
    for (i, line) in lines.iter().enumerate() {
        let height = line.size(line_height).height;
        if pos.y < top + height || i + 1 == lines.len() {
            let y = (pos.y - top).clamp(px(0.), (height - px(0.5)).max(px(0.)));
            let local = point(pos.x - bounds.left(), y);
            let index = line.closest_index_for_position(local, line_height).unwrap_or_else(|i| i);
            return start + index.min(line.len());
        }
        top += height;
        start += line.len() + 1;
    }
    0
}

/// Paints the selection under the rows of `range` (offsets into the layout's text) that are in
/// view, and says how many. A selected line break shows as a little space past its line's end.
///
/// Selected lines the clip hides are skipped, and noted as unpainted (`note_unpainted`), so a
/// cached view holding them isn't replayed at a new origin that would show them (M3 Task 12).
/// A piece that opens a selection block is built inline from its next frame, so this is only a
/// guard.
fn paint_highlight(layout: &TextLayout, bounds: Bounds<Pixels>, range: Range<usize>, color: Hsla, window: &mut Window) -> usize {
    let mut painted = 0;
    let clip = window.content_mask().bounds;
    let line_height = layout.line_height();
    let (mut top, mut line_start) = (bounds.top(), 0);
    let mut culled = false;
    for line in layout.line_layouts() {
        let height = line.size(line_height).height;
        let line_end = line_start + line.len();
        if line_start > range.end {
            break;
        }
        if top > clip.bottom() {
            culled = true;
            break;
        }
        if range.start <= line_end && top + height < clip.top() {
            culled = true;
        }
        if range.start <= line_end && top + height >= clip.top() {
            let unwrapped = &line.unwrapped_layout;
            let mut row_starts: Vec<usize> = vec![0];
            row_starts.extend(line.wrap_boundaries.iter().map(|b| unwrapped.runs[b.run_ix].glyphs[b.glyph_ix].index));
            for (row, &row_start) in row_starts.iter().enumerate() {
                let last_row = row + 1 == row_starts.len();
                let row_end = row_starts.get(row + 1).copied().unwrap_or(line.len());
                let from = range.start.saturating_sub(line_start).max(row_start);
                let to = range.end.saturating_sub(line_start).min(row_end);
                let through_break = last_row && range.end > line_end;
                if from > to || (from == to && !through_break) {
                    continue;
                }
                let origin_x = unwrapped.x_for_index(row_start);
                let x0 = unwrapped.x_for_index(from) - origin_x;
                let mut x1 = unwrapped.x_for_index(to) - origin_x;
                if through_break {
                    x1 += line_height / 4.;
                }
                let y = top + line_height * row as f32;
                window.paint_quad(fill(
                    Bounds::from_corners(point(bounds.left() + x0, y), point(bounds.left() + x1, y + line_height)),
                    color,
                ));
                painted += 1;
            }
        }
        top += height;
        line_start = line_end + 1;
    }
    if culled {
        // All of the text's box, and the line-break space past it: no need to be exact.
        let right = bounds.right() + line_height / 4.;
        window.note_unpainted(Bounds::from_corners(bounds.origin, point(right, bounds.bottom())));
    }
    painted
}

/// A text node in a selection block: its text, with the selection painted under it.
pub(crate) struct SelectableText {
    text: StyledText,
    /// Styled runs, made from the inherited text style at layout.
    runs: Option<RunsFor>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The selected part of this text.
    highlight: Option<Range<usize>>,
    /// Counts the highlighted rows painted this frame (for tests).
    painted: Rc<Cell<usize>>,
}

impl Element for SelectableText {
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
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if let Some(runs) = self.runs.take() {
            let runs = runs(&window.text_style());
            // `with_runs` keeps the text's layout handle (which the selection holds).
            let text = std::mem::replace(&mut self.text, StyledText::new(""));
            self.text = text.with_runs(runs);
        }
        self.text.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspector_id, bounds, state, window, cx);
        self.bounds.set(Some(bounds));
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(range) = self.highlight.clone() {
            // As a text field's selection: the text colour, faint.
            let color = Hsla { a: 0.35, ..window.text_style().color };
            let rows = paint_highlight(self.text.layout(), bounds, range, color, window);
            self.painted.set(self.painted.get() + rows);
        }
        self.text.paint(id, inspector_id, bounds, state, prepaint, window, cx);
    }
}

/// The window's text selection, and the blocks drawn in the last frame.
#[derive(Default)]
pub(crate) struct Selection {
    blocks: HashMap<u64, Block>,
    /// The focused text block: the one the last left press in a block went to.
    block: Option<u64>,
    anchor: usize,
    head: usize,
    /// A press in the block is extending the selection.
    dragging: bool,
    /// A block took the press being routed (else the press clears the selection).
    claimed: bool,
    /// The press being routed is on `select-none` content inside a block: no block takes it.
    excluded_press: bool,
    /// The focused block's text when the selection was made (see `Block::same_text`).
    sources: Vec<Source>,
    /// The selection the page last heard of (`None`: nothing selected).
    sent: Option<(u64, Range<usize>)>,
    /// Highlighted rows painted in the last frame (for tests).
    painted: Rc<Cell<usize>>,
    /// What was selected when the last press began: what a prevented `mousedown` keeps.
    before_press: Option<Held>,
}

/// A selection as it was: its block, its ends and the texts it was made in.
struct Held {
    block: u64,
    anchor: usize,
    head: usize,
    sources: Vec<Source>,
}

impl Selection {
    /// The start of a frame: its blocks are listed afresh.
    pub(crate) fn begin_frame(&mut self) {
        self.blocks.clear();
        self.painted.set(0);
    }

    /// The highlighted rows painted in the last frame.
    pub(crate) fn painted_rows(&self) -> usize {
        self.painted.get()
    }

    /// The selected range as last set, unclamped (this frame's text may be shorter).
    fn raw_range(&self) -> Option<(u64, Range<usize>)> {
        let (block, a, h) = (self.block?, self.anchor, self.head);
        (a != h).then(|| (block, a.min(h)..a.max(h)))
    }

    /// The selected range, when something is selected.
    fn range(&self) -> Option<(u64, Range<usize>)> {
        let block = self.block?;
        let len = self.blocks.get(&block).map_or(0, |b| b.len);
        let (a, h) = (self.anchor.min(len), self.head.min(len));
        (a != h).then(|| (block, a.min(h)..a.max(h)))
    }

    /// The selected text, when something is selected.
    fn text(&self) -> Option<String> {
        let (block, range) = self.range()?;
        Some(self.blocks.get(&block)?.text(range))
    }

    fn set(&mut self, block: u64, anchor: usize, head: usize, dragging: bool) {
        // The text as drawn now (the last frame's): what a later frame's text is checked against.
        self.sources = self.blocks.get(&block).map(|b| b.pieces.iter().map(|p| p.source).collect()).unwrap_or_default();
        self.block = Some(block);
        (self.anchor, self.head, self.dragging) = (anchor, head, dragging);
    }

    /// A press begins: keeps what is selected now.
    fn hold(&mut self) {
        let (anchor, head) = (self.anchor, self.head);
        self.before_press = self.block.map(|block| Held { block, anchor, head, sources: self.sources.clone() });
    }

    /// Puts back what was selected when the last press began, unless there was nothing.
    fn restore(&mut self) -> bool {
        let Some(held) = self.before_press.take() else { return false };
        (self.block, self.anchor, self.head, self.dragging) = (Some(held.block), held.anchor, held.head, false);
        self.sources = held.sources;
        true
    }

    fn clear(&mut self) {
        self.block = None;
        self.sources.clear();
        (self.anchor, self.head, self.dragging) = (0, 0, false);
    }

    /// The `selectionchange` to send, when what is selected is not what the page last heard.
    fn change(&mut self) -> Option<String> {
        let now = self.range();
        if now == self.sent {
            return None;
        }
        let text = self.text().unwrap_or_default();
        self.sent = now;
        Some(json!({"type": "selectionchange", "text": text}).to_string())
    }
}

/// While a block is built: where its text has got to.
pub(crate) struct Cursor {
    block: u64,
    offset: usize,
    /// The next text follows a block-level child: a line break goes before it.
    pending_break: bool,
    pieces: Vec<Piece>,
    select_all: bool,
    /// The block's selected range, for the highlight.
    selected: Option<Range<usize>>,
    /// Inside a `select-none` element of the block: its text is not the block's.
    excluded: bool,
}

/// What [`Builder::open_block`] did for an element; [`Builder::close_block`] undoes it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BlockScope {
    /// Nothing (outside a block, or a plain element inside one).
    None,
    /// The element is a selection block.
    Opened,
    /// An element inside a block that sets `user-select` itself: `select-none` leaves its text
    /// out of the block (as browsers do), `select-text` brings it back. `was` is the setting
    /// around it.
    Nested { was: bool, excluded: bool },
}

impl Builder<'_, '_> {
    /// Starts block `id` when it is a selection block and not inside one; inside one, an element
    /// that sets `user-select` changes whether its text is the block's.
    pub(crate) fn open_block(&mut self, id: u64, tag: &Tag, decl: &Decl) -> BlockScope {
        if let Some(cursor) = &mut self.select {
            return match decl.select_text {
                Some(selectable) => {
                    let was = std::mem::replace(&mut cursor.excluded, !selectable);
                    BlockScope::Nested { was, excluded: !selectable }
                }
                None => BlockScope::None,
            };
        }
        if !is_selection_block(tag, decl) {
            return BlockScope::None;
        }
        // (This frame's blocks are not listed yet: the range is clamped by each text's length.)
        let selected = self.shared.selection.borrow().raw_range().filter(|(b, _)| *b == id).map(|(_, r)| r);
        self.select = Some(Cursor {
            block: id,
            offset: 0,
            pending_break: false,
            pieces: Vec::new(),
            select_all: decl.select_all == Some(true),
            selected,
            excluded: false,
        });
        BlockScope::Opened
    }

    /// Undoes [`Builder::open_block`]: an opened block's text is listed for this frame.
    pub(crate) fn close_block(&mut self, scope: BlockScope) {
        match scope {
            BlockScope::None => return,
            BlockScope::Nested { was, .. } => {
                if let Some(cursor) = &mut self.select {
                    cursor.excluded = was;
                }
                return;
            }
            BlockScope::Opened => {}
        }
        let Some(cursor) = self.select.take() else { return };
        let block = Block { pieces: cursor.pieces, len: cursor.offset, select_all: cursor.select_all };
        self.shared.selection.borrow_mut().blocks.insert(cursor.block, block);
    }

    /// A block-level child starts or ends inside the block being built.
    pub(crate) fn select_break(&mut self) {
        if let Some(cursor) = &mut self.select {
            cursor.pending_break = true;
        }
    }

    /// The element of text node `id` (`source` is its text in the tree, `text` as drawn):
    /// selectable inside a selection block.
    pub(crate) fn text_element(&mut self, id: u64, source: &str, text: SharedString) -> AnyElement {
        let Some(cursor) = self.select.as_mut().filter(|c| !c.excluded) else { return text.into_any_element() };
        let break_before = std::mem::take(&mut cursor.pending_break) && cursor.offset > 0;
        if break_before {
            cursor.offset += 1;
        }
        let start = cursor.offset;
        cursor.offset += text.len();
        let highlight = cursor
            .selected
            .as_ref()
            .filter(|r| r.start < cursor.offset && r.end > start)
            .map(|r| r.start.max(start) - start..r.end.min(cursor.offset) - start);
        let styled = StyledText::new(text.clone());
        let bounds = Rc::default();
        let source = (id, source.as_ptr() as usize, source.len());
        let layout = styled.layout().clone();
        cursor.pieces.push(Piece { start, break_before, text, layout, bounds: Rc::clone(&bounds), source });
        let painted = self.shared.selection.borrow().painted.clone();
        SelectableText { text: styled, runs: None, highlight, painted, bounds }.into_any_element()
    }

    /// A text with styled `runs` (a Markdown paragraph), selectable inside a selection block.
    /// `source` names it for the selection (a new text must be a new source). Returns the element
    /// with its layout and where it is drawn (known once it is laid out), for hit tests.
    pub(crate) fn rich_text_element(
        &mut self,
        source: Source,
        text: SharedString,
        runs: RunsFor,
    ) -> (AnyElement, TextLayout, Rc<Cell<Option<Bounds<Pixels>>>>) {
        let styled = StyledText::new(text.clone());
        let layout = styled.layout().clone();
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let mut highlight = None;
        if let Some(cursor) = self.select.as_mut().filter(|c| !c.excluded) {
            let break_before = std::mem::take(&mut cursor.pending_break) && cursor.offset > 0;
            if break_before {
                cursor.offset += 1;
            }
            let start = cursor.offset;
            cursor.offset += text.len();
            highlight = cursor
                .selected
                .as_ref()
                .filter(|r| r.start < cursor.offset && r.end > start)
                .map(|r| r.start.max(start) - start..r.end.min(cursor.offset) - start);
            cursor.pieces.push(Piece { start, break_before, text, layout: layout.clone(), bounds: Rc::clone(&bounds), source });
        }
        let painted = self.shared.selection.borrow().painted.clone();
        let el = SelectableText { text: styled, runs: Some(runs), highlight, painted, bounds: Rc::clone(&bounds) };
        (el.into_any_element(), layout, bounds)
    }

    /// The press listener of selection block `id`, and the text cursor over it.
    pub(crate) fn block_listeners(&mut self, mut el: gpui::Stateful<gpui::Div>, id: u64) -> gpui::Stateful<gpui::Div> {
        if el.style().mouse_cursor.is_none() {
            el = el.cursor_text();
        }
        el.on_mouse_down(MouseButton::Left, self.cx.listener(move |this, ev, window, cx| this.select_press(id, ev, window, cx)))
    }

    /// The press listener of a `select-none` element inside a block: a press on it is not the
    /// block's (it clears the selection, as a press outside does).
    pub(crate) fn excluded_listener(&self, el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
        let selection = self.shared.selection.clone();
        el.on_mouse_down(MouseButton::Left, move |_, _, _| selection.borrow_mut().excluded_press = true)
    }
}

impl WindowView {
    /// A left press in selection block `id`: a caret (and the start of a drag), the word, the
    /// line, an extension (Shift) or, in a `select-all` block, everything.
    fn select_press(&mut self, id: u64, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A press in a text field inside the block is the field's.
        if self.shared.down.target().is_some_and(|t| self.interact.inputs.contains_key(&t)) {
            return;
        }
        {
            let mut sel = self.shared.selection.borrow_mut();
            if sel.excluded_press {
                return;
            }
            sel.claimed = true;
            let Some(block) = sel.blocks.get(&id) else { return };
            let at = block.hit(ev.position);
            let picked = match ev.click_count {
                _ if block.select_all => Some(0..block.len),
                2 => Some(block.word(at)),
                n if n >= 3 => Some(block.line(at)),
                _ => None,
            };
            match picked {
                Some(range) => sel.set(id, range.start, range.end, false),
                None if ev.modifiers.shift && sel.block == Some(id) => {
                    sel.head = at;
                    sel.dragging = true;
                }
                None => sel.set(id, at, at, true),
            }
        }
        // As in a browser, a press on text that takes no focus moves focus out of a text field,
        // so the keyboard's copy is the block's.
        if self.text_field_focused(window, cx) {
            window.blur(cx);
        }
        self.send_selection_change();
        cx.notify();
    }

    fn text_field_focused(&self, window: &Window, cx: &App) -> bool {
        self.interact.inputs.values().any(|state| state.entity.read(cx).focus_handle(cx).is_focused(window))
    }

    fn send_selection_change(&self) {
        let change = self.shared.selection.borrow_mut().change();
        if let Some(json) = change {
            (self.sink)(json);
        }
    }

    /// The page prevented the last `mousedown`: as in a browser, the press changed no selection.
    pub(crate) fn keep_selection(&mut self, cx: &mut Context<Self>) {
        if self.shared.selection.borrow_mut().restore() {
            self.send_selection_change();
            cx.notify();
        }
    }

    /// Clears the selection (a press outside the block, or the block is gone).
    fn select_clear(&mut self, cx: &mut Context<Self>) {
        self.shared.selection.borrow_mut().clear();
        self.send_selection_change();
        cx.notify();
    }

    /// The end of a drag: the page hears what it selected.
    fn select_release(&mut self, cx: &mut Context<Self>) {
        self.shared.selection.borrow_mut().dragging = false;
        self.send_selection_change();
        cx.notify();
    }

    /// `webContents.copy()` / `selectAll()` (or their keys) with no text field focused: on the
    /// focused text block. False when there is none.
    pub(crate) fn selection_command(&mut self, command: EditCommand, cx: &mut Context<Self>) -> bool {
        match command {
            EditCommand::Copy => {
                let text = self.shared.selection.borrow().text();
                let Some(text) = text else { return false };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            EditCommand::SelectAll => {
                {
                    let mut sel = self.shared.selection.borrow_mut();
                    let Some(block) = sel.block else { return false };
                    let Some(len) = sel.blocks.get(&block).map(|b| b.len) else { return false };
                    sel.set(block, 0, len, false);
                }
                self.send_selection_change();
                cx.notify();
            }
            EditCommand::Cut | EditCommand::Paste => return false,
        }
        true
    }

    /// Ctrl/Cmd+C and Ctrl/Cmd+A with no text field focused (a field's own bindings take them
    /// otherwise).
    fn selection_key(&mut self, keystroke: &Keystroke, window: &Window, cx: &mut Context<Self>) {
        let m = &keystroke.modifiers;
        let secondary = if cfg!(target_os = "macos") { m.platform && !m.control } else { m.control && !m.platform };
        if !secondary || m.alt || m.shift {
            return;
        }
        let command = match keystroke.key.as_str() {
            "c" => EditCommand::Copy,
            "a" => EditCommand::SelectAll,
            _ => return,
        };
        if !self.text_field_focused(window, cx) {
            self.selection_command(command, cx);
        }
    }

    /// After a frame is built: a selection whose block is no longer drawn, or whose text changed
    /// (a text node replaced, added or removed), is cleared, as a browser collapses a selection in
    /// text that is replaced. A caret in changed text just keeps its block. Costs a look at the
    /// focused block's pieces.
    pub(crate) fn selection_after_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clear = {
            let mut sel = self.shared.selection.borrow_mut();
            let Some(block) = sel.block else { return };
            match sel.blocks.get(&block) {
                None => true,
                Some(b) if b.same_text(&sel.sources) => false,
                Some(b) => {
                    let sources = b.pieces.iter().map(|p| p.source).collect();
                    sel.sources = sources;
                    sel.raw_range().is_some()
                }
            }
        };
        if clear {
            self.shared.selection.borrow_mut().clear();
            self.send_selection_change();
            // The frame being built still has the highlight; a notify mid-render draws nothing.
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
    }

    /// The key listener for the selection's keys. Call once, when the window opens.
    pub(crate) fn attach_selection_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this_window = window.window_handle().window_id();
        let view = cx.entity().downgrade();
        self._subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() == this_window {
                view.update(cx, |this, cx| this.selection_key(&event.keystroke, window, cx)).ok();
            }
        }));
    }
}

/// The window-level listeners a frame registers while it paints (from the root, before any
/// node's): a left press no block took clears the selection; a drag follows the pointer, inside
/// the window and out of the block; the release ends it.
pub(crate) fn paint_listeners(selection: &Rc<RefCell<Selection>>, view: WeakEntity<WindowView>, window: &mut Window) {
    let (sel, on_press) = (selection.clone(), view.clone());
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
        if phase.capture() {
            let mut s = sel.borrow_mut();
            (s.claimed, s.excluded_press) = (false, false);
            s.hold();
            return;
        }
        // Registered first, so this bubble listener runs after every node's.
        let unclaimed = { let s = sel.borrow(); !s.claimed && s.block.is_some() };
        if ev.button == MouseButton::Left && unclaimed {
            on_press.update(cx, |this, cx| this.select_clear(cx)).ok();
        }
    });
    let (sel, on_move) = (selection.clone(), view.clone());
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if !phase.bubble() || !sel.borrow().dragging {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            // Released where the window could not see it.
            on_move.update(cx, |this, cx| this.select_release(cx)).ok();
            return;
        }
        let moved = {
            let mut s = sel.borrow_mut();
            let at = s.block.and_then(|b| s.blocks.get(&b)).map(|block| block.hit(ev.position));
            match at {
                Some(at) if at != s.head => {
                    s.head = at;
                    true
                }
                _ => false,
            }
        };
        if moved {
            on_move.update(cx, |_, cx| cx.notify()).ok();
        }
    });
    let sel = selection.clone();
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
        if phase.bubble() && ev.button == MouseButton::Left && sel.borrow().dragging {
            view.update(cx, |this, cx| this.select_release(cx)).ok();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(texts: &[(&'static str, bool)]) -> Block {
        let mut block = Block::default();
        for (text, break_before) in texts {
            let break_before = *break_before && block.len > 0;
            if break_before {
                block.len += 1;
            }
            let start = block.len;
            block.len += text.len();
            block.pieces.push(Piece {
                start,
                break_before,
                text: SharedString::new_static(text),
                layout: TextLayout::default(),
                bounds: Rc::default(),
                source: (block.pieces.len() as u64, text.as_ptr() as usize, text.len()),
            });
        }
        block
    }

    #[test]
    fn text_joins_nested_pieces_and_block_breaks() {
        let b = block(&[("second ", false), ("block", false), ("next para", true)]);
        assert_eq!(b.len, 22);
        assert_eq!(b.text(0..b.len), "second block\nnext para");
        assert_eq!(b.text(3..9), "ond bl");
        assert_eq!(b.text(10..14), "ck\nn");
        assert_eq!(b.text(12..13), "\n");
    }

    #[test]
    fn word_and_line() {
        let b = block(&[("one two\nthree four", false), ("five", true)]);
        assert_eq!(b.text(b.word(5)), "two");
        assert_eq!(b.text(b.word(0)), "one");
        assert_eq!(b.text(b.line(2)), "one two");
        assert_eq!(b.text(b.line(10)), "three four");
        assert_eq!(b.text(b.line(b.len)), "five");
    }

    #[test]
    fn change_is_sent_once_per_selection() {
        let mut sel = Selection::default();
        sel.blocks.insert(3, block(&[("hello world", false)]));
        let text = |json: Option<String>| {
            let event: serde_json::Value = serde_json::from_str(&json.expect("a change")).unwrap();
            assert_eq!(event["type"], "selectionchange");
            event["text"].as_str().unwrap().to_owned()
        };
        assert_eq!(sel.change(), None, "nothing selected, nothing new");
        sel.set(3, 0, 5, false);
        assert_eq!(text(sel.change()), "hello");
        assert_eq!(sel.change(), None);
        sel.clear();
        assert_eq!(text(sel.change()), "");
    }
}
