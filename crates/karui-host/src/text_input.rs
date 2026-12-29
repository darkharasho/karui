//! Text field with IME support, selection, undo, clipboard and mouse: one line for `<input>`
//! (types `text` and `search`, and in a [`Mode`] `password` and `number`), several for
//! `<textarea>` ([`TextInput::multi_line`]; its layout and vertical movement are in `multi_line`).
//!
//! Copied from sai-rs (`crates/ui/src/text_input.rs`, itself adapted from GPUI's `input`
//! example) without its Submit actions, `max_lines` and theme. Colours come from the page's style table: the text colour is the inherited text
//! style, the caret and selection use it too, and the placeholder colour is set by the view from
//! the `placeholder:` variant. Emits [`InputEvent::Changed`] on every edit the user makes (not on
//! [`TextInput::apply_value`], which the view uses to follow the `value` prop).

use std::borrow::Cow;
use std::ops::Range;

use karui_electron::EditCommand;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

mod multi_line;

pub use multi_line::DEFAULT_ROWS;
use multi_line::unix_breaks;

actions!(
    karui_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        Left,
        Right,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Undo,
        Redo,
        Paste,
        Cut,
        Copy,
    ]
);

/// Key context for text fields; bindings in [`key_bindings`] use it.
pub const CONTEXT: &str = "KarUITextInput";

/// The platform's shortcut modifier plus `$k`: Cmd on macOS, Ctrl elsewhere.
macro_rules! sec {
    ($k:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $k) } else { concat!("ctrl-", $k) }
    };
}

/// Binds the editing keys. Call once at start-up.
pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding as K;
    let c = Some(CONTEXT);
    cx.bind_keys([
        K::new("backspace", Backspace, c),
        K::new("delete", Delete, c),
        K::new("ctrl-backspace", DeleteWordLeft, c),
        K::new("alt-backspace", DeleteWordLeft, c),
        K::new("left", Left, c),
        K::new("right", Right, c),
        K::new("ctrl-left", WordLeft, c),
        K::new("ctrl-right", WordRight, c),
        K::new("alt-left", WordLeft, c),
        K::new("alt-right", WordRight, c),
        K::new("shift-left", SelectLeft, c),
        K::new("shift-right", SelectRight, c),
        K::new("ctrl-shift-left", SelectWordLeft, c),
        K::new("ctrl-shift-right", SelectWordRight, c),
        K::new("alt-shift-left", SelectWordLeft, c),
        K::new("alt-shift-right", SelectWordRight, c),
        K::new("shift-home", SelectHome, c),
        K::new("shift-end", SelectEnd, c),
        K::new(sec!("z"), Undo, c),
        K::new(sec!("shift-z"), Redo, c),
        K::new("ctrl-y", Redo, c),
        K::new(sec!("a"), SelectAll, c),
        K::new(sec!("v"), Paste, c),
        K::new(sec!("c"), Copy, c),
        K::new(sec!("x"), Cut, c),
        K::new("home", Home, c),
        K::new("end", End, c),
    ]);
    multi_line::bind_keys(cx);
}

/// What kind of field: plain text, a password (shown as one `•` per grapheme, no copy or cut)
/// or a number (typing keeps only digits, one leading `-` and one `.`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Text,
    Password,
    Number,
}

/// The mask character of a password field.
const MASK: &str = "\u{2022}";

pub enum InputEvent {
    /// The user changed the text.
    Changed,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    placeholder_color: Option<Hsla>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    history: History,
    /// The kind and cursor of the edit about to be made, when the caller
    /// knows better than the text does (deleting at the cursor).
    next_edit: Option<(EditKind, usize)>,
    /// The field is disabled or inert: a click does not focus it.
    blocked: bool,
    mode: Mode,
    /// `readOnly`: the text can be selected and copied, not changed by the user.
    read_only: bool,
    /// Several lines (a `<textarea>`).
    multi: Option<Box<multi_line::Multi>>,
}

/// What the field looked like before an edit.
#[derive(Clone)]
struct Snapshot {
    content: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    /// One grapheme typed at the cursor.
    Typing,
    /// One grapheme or word removed at the cursor.
    Deleting,
    /// Anything else (paste, cut, replacing a selection, set_text): its
    /// own undo step.
    Other,
    /// Committing IME text: the composition's start already saved a step.
    Composed,
}

/// Undo/redo snapshots. Runs of typing (up to a word boundary) or of
/// deleting at the cursor undo as one step.
#[derive(Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Option<EditKind>,
    /// Where the cursor ended after the last edit; moving it ends a run.
    last_cursor: usize,
}

const HISTORY_MAX: usize = 200;

impl EventEmitter<InputEvent> for TextInput {}


impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            blocked: false,
            mode: Mode::Text,
            read_only: false,
            multi: None,
            content: SharedString::default(),
            placeholder: placeholder.into(),
            placeholder_color: None,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            history: History::default(),
            next_edit: None,
        }
    }

    /// Save the state before an edit of `kind` made with the cursor at
    /// `cursor`, unless it continues the current run of typing or deleting.
    fn record(&mut self, kind: EditKind, text: &str, cursor: usize) {
        // A space after a word starts a new step, so undo goes word by word.
        let word_break = kind == EditKind::Typing
            && text.chars().all(char::is_whitespace)
            && !self.content[..cursor.min(self.content.len())]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        let h = &self.history;
        let continues = kind != EditKind::Other
            && h.last == Some(kind)
            && cursor == h.last_cursor
            && !word_break;
        if !continues {
            let snap = self.snapshot();
            let h = &mut self.history;
            h.undo.push(snap);
            if h.undo.len() > HISTORY_MAX {
                h.undo.remove(0);
            }
        }
        self.history.redo.clear();
        self.history.last = Some(kind);
    }

    /// Replace `range` with `text` as one edit: records history, moves the
    /// cursor after the text, and tells listeners.
    fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.locked() {
            self.next_edit = None;
            return;
        }
        let text = self.clean(text);
        let text = text.as_ref();
        let filtered;
        let text = if self.mode == Mode::Number {
            filtered = number_filter(&self.content, &range, text);
            // A rejected key (a letter) changes nothing, not even the selection. (A number field
            // keeps no marked text, see `replace_and_mark_text_in_range`; should one be there, the
            // rejected commit still removes it.)
            if filtered.is_empty() && !text.is_empty() && self.marked_range.is_none() {
                self.next_edit = None;
                return;
            }
            filtered.as_str()
        } else {
            text
        };
        let (kind, cursor) = self.next_edit.take().unwrap_or_else(|| {
            let typing = range.is_empty() && text.graphemes(true).count() == 1 && text != "\n";
            (
                if typing {
                    EditKind::Typing
                } else {
                    EditKind::Other
                },
                range.start,
            )
        });
        if kind == EditKind::Composed {
            self.history.last = None;
        } else {
            self.record(kind, text, cursor);
        }
        self.content =
            (self.content[0..range.start].to_owned() + text + &self.content[range.end..]).into();
        let end = range.start + text.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.history.last_cursor = end;
        self.caret_moved();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Delete the selection, or (with none) up to `to` from the cursor.
    fn delete_to(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.select_to(to, cx);
            self.next_edit = Some((EditKind::Deleting, cursor));
            if self.selected_range.is_empty() {
                self.next_edit = None;
                return;
            }
        } else {
            self.next_edit = Some((EditKind::Other, 0));
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            content: self.content.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        }
    }

    fn restore(&mut self, s: Snapshot, cx: &mut Context<Self>) {
        self.content = s.content;
        self.selected_range = s.selected_range;
        self.selection_reversed = s.selection_reversed;
        self.marked_range = None;
        self.history.last = None;
        self.caret_moved();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.locked() && let Some(s) = self.history.undo.pop() {
            let now = self.snapshot();
            self.history.redo.push(now);
            self.restore(s, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.locked() && let Some(s) = self.history.redo.pop() {
            let now = self.snapshot();
            self.history.undo.push(now);
            self.restore(s, cx);
        }
    }

    /// The user cannot change the text: it is read-only, or the field takes no input at all.
    fn locked(&self) -> bool {
        self.read_only || self.blocked
    }

    /// `text` as it may go into the field: a multi-line one has only `\n` line breaks, a
    /// single-line one none (paste turns them into spaces first).
    fn clean<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.multi.is_some() {
            unix_breaks(text)
        } else if text.contains(['\r', '\n']) {
            Cow::Owned(text.replace(['\r', '\n'], ""))
        } else {
            Cow::Borrowed(text)
        }
    }

    /// The page's `value` as the field holds it.
    pub(crate) fn as_shown<'a>(&self, value: &'a str) -> Cow<'a, str> {
        if self.multi.is_some() { unix_breaks(value) } else { Cow::Borrowed(value) }
    }

    /// The caret moved, or the text changed under it.
    fn caret_moved(&mut self) {
        if let Some(multi) = &mut self.multi {
            multi.caret_moved();
        }
    }

    /// The word (or run of spaces/punctuation) around `offset`.
    fn word_range(&self, offset: usize) -> Range<usize> {
        let span = self.line_span(offset);
        for (idx, w) in self.content[span.clone()].split_word_bound_indices() {
            let (idx, end) = (span.start + idx, span.start + idx + w.len());
            if offset < end || end == span.end {
                return idx..end;
            }
        }
        offset..offset
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub(crate) fn content(&self) -> SharedString {
        self.content.clone()
    }

    /// The text as drawn: in a password field, one mask character per grapheme.
    pub fn display_text(&self) -> SharedString {
        match self.mode {
            Mode::Password => MASK.repeat(self.content.graphemes(true).count()).into(),
            _ => self.content.clone(),
        }
    }

    /// Where the caret is (a byte offset into [`TextInput::text`]).
    pub fn caret(&self) -> usize {
        self.cursor_offset()
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            cx.notify();
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// The selection as the DOM counts it: `selectionStart..selectionEnd` in UTF-16 units.
    pub fn selection_utf16(&self) -> Range<usize> {
        self.range_to_utf16(&self.selected_range)
    }

    /// Runs an editing command through the handler its keyboard shortcut runs.
    pub fn run_command(&mut self, command: EditCommand, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked {
            return;
        }
        match command {
            EditCommand::Cut => self.cut(&Cut, window, cx),
            EditCommand::Copy => self.copy(&Copy, window, cx),
            EditCommand::Paste => self.paste(&Paste, window, cx),
            EditCommand::SelectAll => self.select_all(&SelectAll, window, cx),
        }
    }

    /// Replaces the whole text as a user edit (an undo step; listeners hear it): what a number
    /// field's arrow keys do.
    pub fn replace_all(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.content.as_ref() == text {
            return;
        }
        self.next_edit = Some((EditKind::Other, 0));
        self.edit(0..self.content.len(), text, cx);
    }

    /// A text offset as an offset into the drawn text (they differ in a password field).
    fn to_display(&self, offset: usize) -> usize {
        match self.mode {
            Mode::Password => self.content[..offset.min(self.content.len())].graphemes(true).count() * MASK.len(),
            _ => offset,
        }
    }

    /// An offset into the drawn text as a text offset.
    fn from_display(&self, offset: usize) -> usize {
        match self.mode {
            Mode::Password => {
                let n = offset / MASK.len();
                self.content.grapheme_indices(true).nth(n).map_or(self.content.len(), |(i, _)| i)
            }
            _ => offset,
        }
    }

    /// Follows the page's `value` prop: replaces the text without telling listeners and without
    /// an undo step, cursor at the end. Does nothing when the text is already `text`.
    pub fn apply_value(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = self.as_shown(text);
        if self.content.as_ref() == text {
            return;
        }
        self.content = text.into_owned().into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.history.last = None;
        if let Some(multi) = &mut self.multi {
            // As in a browser, a value the page sets does not scroll the field.
            multi.caret_moved();
            multi.keep_scroll();
        }
        cx.notify();
    }

    /// Follows the page's answer to what was typed: `text` replaces the text, without telling
    /// listeners and without an undo step, and `map` says where a range of the old text is in it
    /// (the caret or selection, and what an input method is composing).
    pub(crate) fn follow(&mut self, text: SharedString, map: impl Fn(&Range<usize>) -> Range<usize>, cx: &mut Context<Self>) {
        if self.content == text {
            return;
        }
        self.selected_range = map(&self.selected_range);
        self.marked_range = self.marked_range.as_ref().map(&map).filter(|m| !m.is_empty());
        self.content = text;
        self.history.last = None;
        self.caret_moved();
        cx.notify();
    }

    /// A disabled or inert field takes no clicks (the view blurs it when it is focused).
    pub fn set_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            cx.notify();
        }
    }

    /// Selects everything (what `input.select()` does).
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    /// Type `text` at the cursor, replacing any selection.
    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self
            .marked_range
            .take()
            .unwrap_or(self.selected_range.clone());
        self.edit(range, text, cx);
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, color: Option<Hsla>, cx: &mut Context<Self>) {
        let text = text.into();
        if self.placeholder != text || self.placeholder_color != color {
            self.placeholder = text;
            self.placeholder_color = color;
            cx.notify();
        }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.previous_word(self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_word(self.cursor_offset()), cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
        if let Some(multi) = &mut self.multi {
            multi.keep_scroll();
        }
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_word(self.cursor_offset()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_word(self.cursor_offset()), cx);
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.to_row_edge(false, false, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.to_row_edge(true, false, cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.to_row_edge(false, true, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.to_row_edge(true, true, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.previous_boundary(self.cursor_offset()), window, cx)
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(self.previous_word(self.cursor_offset()), window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next_boundary(self.cursor_offset()), window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked {
            return;
        }
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        let ix = self.index_at(event.position);
        match event.click_count {
            2 => {
                let word = self.word_range(ix);
                self.move_to(word.start, cx);
                self.select_to(word.end, cx);
                self.is_selecting = false;
            }
            n if n >= 3 => {
                let line = self.line_span(ix);
                self.move_to(line.start, cx);
                self.select_to(line.end, cx);
                self.is_selecting = false;
            }
            _ => self.point_at(event.position, event.modifiers.shift, cx),
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // (A multi-line field follows the drag outside itself too, see `multi_line`.)
        if self.is_selecting && self.multi.is_none() {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = unix_breaks(&text);
            let text = if self.multi.is_some() { text } else { Cow::Owned(text.replace('\n', " ")) };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && self.mode != Mode::Password {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked() && !self.selected_range.is_empty() && self.mode != Mode::Password {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.caret_moved();
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.from_display(line.closest_index_for_x(position.x - bounds.left()))
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.caret_moved();
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        let span = self.line_span(offset);
        self.content[span.clone()]
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (span.start + idx < offset).then_some(span.start + idx))
            // At a line's start: over the line break before it.
            .unwrap_or(span.start.saturating_sub(1))
    }

    fn next_boundary(&self, offset: usize) -> usize {
        let span = self.line_span(offset);
        self.content[span.clone()]
            .grapheme_indices(true)
            .find_map(|(idx, _)| (span.start + idx > offset).then_some(span.start + idx))
            .unwrap_or(if offset < span.end { span.end } else { (span.end + 1).min(self.content.len()) })
    }

    fn previous_word(&self, offset: usize) -> usize {
        let mut offset = offset;
        loop {
            let span = self.line_span(offset);
            let word = self.content[span.clone()]
                .split_word_bound_indices()
                .rev()
                .find_map(|(idx, w)| (span.start + idx < offset && !w.trim().is_empty()).then_some(span.start + idx));
            match word {
                Some(word) => return word,
                None if span.start == 0 => return 0,
                None => offset = span.start - 1,
            }
        }
    }

    fn next_word(&self, offset: usize) -> usize {
        let mut offset = offset;
        loop {
            let span = self.line_span(offset);
            let word = self.content[span.clone()].split_word_bound_indices().find_map(|(idx, w)| {
                let end = span.start + idx + w.len();
                (end > offset && !w.trim().is_empty()).then_some(end)
            });
            match word {
                Some(word) => return word,
                None if span.end == self.content.len() => return span.end,
                None => offset = span.end + 1,
            }
        }
    }
}

/// What of `text` a number field keeps when it replaces `range` of `content`: digits, a `-` only
/// at the very start (when the rest has none), a `.` only when the rest has none. Nothing goes
/// before a leading `-`. Full-width digits, `．` and `－` (what a CJK IME commits) count as their
/// ASCII forms, as a browser's number field takes them.
fn number_filter(content: &str, range: &Range<usize>, text: &str) -> String {
    let (before, after) = (&content[..range.start], &content[range.end..]);
    if before.is_empty() && after.starts_with('-') {
        return String::new();
    }
    let mut minus = before.contains('-') || after.contains('-');
    let mut point = before.contains('.') || after.contains('.');
    let mut out = String::new();
    for c in text.chars() {
        let c = match c {
            '\u{ff10}'..='\u{ff19}' => char::from(b'0' + (c as u32 - 0xff10) as u8),
            '\u{ff0e}' => '.',
            '\u{ff0d}' | '\u{2212}' => '-',
            c => c,
        };
        match c {
            '0'..='9' => out.push(c),
            '-' if !minus && before.is_empty() && out.is_empty() => {
                minus = true;
                out.push(c);
            }
            '.' if !point => {
                point = true;
                out.push(c);
            }
            _ => {}
        }
    }
    out
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        if self.mode == Mode::Password {
            // OS text services (IME, accessibility) get what the field displays, never the secret.
            return Some(MASK.repeat(self.content[range].graphemes(true).count()));
        }
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        self.caret_moved();
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        // Committing IME text continues the step its composition started.
        if self.marked_range.is_some() && self.next_edit.is_none() {
            self.next_edit = Some((EditKind::Composed, 0));
        }
        self.edit(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked() {
            return;
        }
        let new_text = self.clean(new_text);
        let new_text = new_text.as_ref();
        if self.mode == Mode::Password {
            // A password field takes only committed text: a composition would show (and offer to
            // the IME) the plaintext. Committing arrives through `replace_text_in_range`.
            return;
        }
        if self.mode == Mode::Number {
            // A number field shows no composition: what would the page do with a half-composed
            // `あ`? Only the committed text arrives (`replace_text_in_range`), and is filtered.
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        if self.marked_range.is_none() {
            // A composition starts: undo takes it back as one step.
            self.record(EditKind::Other, new_text, range.start);
        }
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|sel| {
                self.range_from_utf16(
                    &(start16 + sel.start.min(len16)..start16 + sel.end.min(len16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        self.caret_moved();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.multi.is_some() {
            return self.wrapped_bounds(self.range_from_utf16(&range_utf16), bounds);
        }
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.display_text() {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(self.to_display(range.start)),
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(self.to_display(range.end)),
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.multi.is_some() {
            return Some(self.offset_to_utf16(self.place(point)));
        }
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.display_text() {
            return None;
        }
        Some(self.offset_to_utf16(self.from_display(last_layout.closest_index_for_x(line_point.x))))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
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
    ) -> PrepaintState {
        let input = self.input.read(cx);
        let content = input.display_text();
        let selected_range = input.to_display(input.selected_range.start)..input.to_display(input.selected_range.end);
        let cursor = input.to_display(input.cursor_offset());
        let style = window.text_style();
        let caret = style.color;

        let (display_text, text_color) = if content.is_empty() {
            let hint = input.placeholder_color.unwrap_or(Hsla { a: caret.a * 0.5, ..caret });
            (input.placeholder.clone(), hint)
        } else {
            (content, style.color)
        };
        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let marked = input.marked_range.as_ref().map(|m| input.to_display(m.start)..input.to_display(m.end));
        let runs = if let Some(marked) = marked.as_ref() {
            vec![
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else {
            vec![run]
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let (selection, cursor) = if selected_range.is_empty() {
            let x = if input.content.is_empty() {
                px(0.)
            } else {
                line.x_for_index(cursor)
            };
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + x, bounds.top()),
                        size(px(1.), bounds.size.height),
                    ),
                    caret,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end),
                            bounds.bottom(),
                        ),
                    ),
                    Hsla { a: 0.35, ..caret },
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            bounds.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .ok();
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let is_placeholder = self.input.read(cx).content.is_empty();
        self.input.update(cx, |input, _| {
            input.last_layout = (!is_placeholder).then_some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .key_context(if self.multi.is_some() { multi_line::CONTEXTS } else { CONTEXT })
            // A blocked field is not tracked, or the element would focus itself on a click.
            .when(!self.blocked, |field| field.track_focus(&self.focus_handle))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            // As in a browser, a press outside the focused field blurs it, unless the press
            // focused something else (checked once its dispatch is done) or the page prevents
            // the mousedown (`interact::Press` then holds the change for the page's answer), or the
            // press was on a scrollbar.
            .on_mouse_down_out({
                let handle = self.focus_handle.clone();
                move |_, window, cx| {
                    if handle.is_focused(window) {
                        let handle = handle.clone();
                        window.defer(cx, move |window, cx| {
                            if handle.is_focused(window) && !window.default_prevented() {
                                window.blur(cx);
                            }
                        });
                    }
                }
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .map(|field| match self.multi {
                Some(_) => self.render_multi(field, cx),
                None => field.w_full().child(TextElement { input: cx.entity() }),
            })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::number_filter;

    fn typed(content: &str, at: usize, text: &str) -> String {
        number_filter(content, &(at..at), text)
    }

    #[test]
    fn number_filter_keeps_digits_one_leading_minus_one_point() {
        assert_eq!(typed("", 0, "1a2"), "12");
        assert_eq!(typed("12", 2, "-"), "", "a minus only at the start");
        assert_eq!(typed("12", 0, "-"), "-");
        assert_eq!(typed("1.2", 3, "."), "", "one point");
        assert_eq!(typed("", 0, "-1.5.3-"), "-1.53");
    }

    #[test]
    fn nothing_goes_before_a_leading_minus() {
        assert_eq!(typed("-5", 0, "."), "");
        assert_eq!(typed("-5", 0, "3"), "");
        assert_eq!(typed("-5", 1, "."), ".");
        // Replacing the minus itself is fine.
        assert_eq!(number_filter("-5", &(0..1), "7"), "7");
    }

    #[test]
    fn full_width_digits_are_normalised() {
        assert_eq!(typed("", 0, "\u{ff11}\u{ff12}\u{ff0e}\u{ff15}"), "12.5");
        assert_eq!(typed("", 0, "\u{3042}"), "", "kana is rejected");
    }
}
