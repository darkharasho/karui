//! Edits a text field sent to the page that the page has not answered yet.
//!
//! A fast typist is ahead of the page: by the time the page answers the `input` event of one edit
//! (with the value it keeps, which may be a rewrite of what it got, such as the text uppercased),
//! the field has had more edits. The field then shows the page's answer with those later edits
//! put on top of it, so nothing typed is lost and the caret does not jump.
//!
//! Every edit is kept as a [`Change`] in the frame of the text the field showed before it. An
//! answer replaces the text up to its edit, and the later edits are moved onto the answer (each
//! change is mapped through the difference between the old text and the answer).
//!
//! One `input` event can be answered more than once (a handler's `setState`, then a layout
//! effect's, each a commit of its own). The newest answered edit is remembered, and another answer
//! for it moves the later edits from the previous answer onto the new one.
//!
//! What any answer inserts where typing (or the caret) is goes before it: the page's value is
//! authoritative, and what was typed since follows it. So `12` answered with `12/` leaves the
//! caret after the `/`.

use std::collections::VecDeque;
use std::ops::Range;

use gpui::SharedString;

/// At most this many unanswered edits are kept; an answer to an older one is ignored.
const MAX: usize = 64;

/// One replacement in a text: bytes `at..at + removed` became `inserted`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) at: usize,
    pub(crate) removed: usize,
    pub(crate) inserted: String,
}

impl Change {
    /// The one replacement that turns `old` into `new` (their common start and end kept).
    pub(crate) fn between(old: &str, new: &str) -> Change {
        let (a, b) = (old.as_bytes(), new.as_bytes());
        let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        while !(old.is_char_boundary(start) && new.is_char_boundary(start)) {
            start -= 1;
        }
        let room = a.len().min(b.len()) - start;
        let mut end = a.iter().rev().zip(b.iter().rev()).take(room).take_while(|(x, y)| x == y).count();
        while !(old.is_char_boundary(a.len() - end) && new.is_char_boundary(b.len() - end)) {
            end -= 1;
        }
        Change { at: start, removed: a.len() - end - start, inserted: new[start..b.len() - end].to_owned() }
    }

    /// Where offset `at` of the text before the change is after it. An offset inside the replaced
    /// bytes goes to the end of what replaced them.
    pub(crate) fn map(&self, at: usize) -> usize {
        if at <= self.at {
            at
        } else if at >= self.at + self.removed {
            at - self.removed + self.inserted.len()
        } else {
            self.at + self.inserted.len()
        }
    }

    /// [`Change::map`], except that an offset where the change only inserts goes past what was
    /// inserted: where a caret, or the start of an edit, is after an answer.
    fn map_past(&self, at: usize) -> usize {
        if self.removed == 0 && at == self.at {
            at + self.inserted.len()
        } else {
            self.map(at)
        }
    }

    /// Where a selection (or a caret, an empty one) is after the change. A selection that ends
    /// where the change only inserts does not grow over what was inserted.
    pub(crate) fn map_selection(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.map_past(range.start);
        let end = if range.is_empty() { start } else { self.map(range.end).max(start) };
        start..end
    }

    /// `text` with the change made.
    fn apply(&self, text: &str) -> String {
        let at = self.at.min(text.len());
        let end = (self.at + self.removed).min(text.len());
        let mut out = String::with_capacity(text.len() - (end - at) + self.inserted.len());
        out.push_str(&text[..at]);
        out.push_str(&self.inserted);
        out.push_str(&text[end..]);
        out
    }

    /// The change moved through `by` (a change made before it in the same text): what it removes
    /// maps as a selection does, so a deletion that ends where `by` inserts keeps the insertion.
    fn rebase(&self, by: &Change) -> Change {
        let range = by.map_selection(&(self.at..self.at + self.removed));
        Change { at: range.start, removed: range.len(), inserted: self.inserted.clone() }
    }
}

/// One edit sent to the page: its number, its change, and the text after it.
struct Edit {
    seq: u64,
    change: Change,
    after: SharedString,
}

/// The unanswered edits of one text field, oldest first.
#[derive(Default)]
pub(crate) struct InFlight {
    next: u64,
    edits: VecDeque<Edit>,
    /// The newest answered edit and the value it was answered with: what the waiting edits are
    /// on top of. `None` when another answer for it could not be applied.
    last: Option<(u64, SharedString)>,
}

impl InFlight {
    /// The field went from `before` to `after` by the user's edit: returns the edit's number, for
    /// the `input` event that reports it.
    pub(crate) fn push(&mut self, before: &str, after: SharedString) -> u64 {
        self.next += 1;
        let change = Change::between(before, &after);
        self.edits.push_back(Edit { seq: self.next, change, after });
        if self.edits.len() > MAX {
            self.edits.pop_front();
            // The waiting edits no longer start at the last answer.
            self.last = None;
        }
        self.next
    }

    /// The page set the value on its own: no edit is waiting any more.
    pub(crate) fn clear(&mut self) {
        self.edits.clear();
        self.last = None;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// The newest edit whose text is `value`: a page that does not number its answers caught up
    /// with it.
    pub(crate) fn echoed(&self, value: &str) -> Option<u64> {
        self.edits.iter().rev().find(|e| e.after.as_ref() == value).map(|e| e.seq)
    }

    /// The page kept `value` for edit `seq`: returns what the field shows now (`value` with the
    /// later edits on top). `seq` may be the newest answered edit again: `value` then replaces
    /// the earlier answer. `None` for any other edit that is not waiting (answered before that
    /// one, or dropped).
    pub(crate) fn answer(&mut self, seq: u64, value: &str) -> Option<SharedString> {
        // The text the waiting edits were made on top of, which `value` replaces.
        let mut old: SharedString = match &self.last {
            Some((last, previous)) if *last == seq => previous.clone(),
            _ => {
                let i = self.edits.iter().position(|e| e.seq == seq)?;
                self.edits.drain(..=i).last().expect("position is in range").after
            }
        };
        let mut new: SharedString = SharedString::from(value.to_owned());
        self.last = Some((seq, new.clone()));
        for edit in self.edits.iter_mut() {
            let by = Change::between(&old, &new);
            let change = edit.change.rebase(&by);
            let text = SharedString::from(change.apply(&new));
            old = std::mem::replace(&mut edit.after, text.clone());
            edit.change = change;
            new = text;
        }
        Some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_finds_the_one_replacement() {
        assert_eq!(Change::between("abc", "abXc"), Change { at: 2, removed: 0, inserted: "X".into() });
        assert_eq!(Change::between("aaa", "aa"), Change { at: 2, removed: 1, inserted: String::new() });
        assert_eq!(Change::between("ab", "AB"), Change { at: 0, removed: 2, inserted: "AB".into() });
        // Multi-byte characters are never split.
        assert_eq!(Change::between("é", "è"), Change { at: 0, removed: 2, inserted: "è".into() });
    }

    #[test]
    fn a_rewritten_answer_keeps_later_typing() {
        let mut f = InFlight::default();
        let mut shown = SharedString::from("");
        let mut seqs = Vec::new();
        for c in ["a", "b", "c"] {
            let next = SharedString::from(format!("{shown}{c}"));
            seqs.push(f.push(&shown, next.clone()));
            shown = next;
        }
        // The page uppercases what each event carried.
        assert_eq!(f.answer(seqs[0], "A").as_deref(), Some("Abc"));
        // More typing on top of the rebased text.
        let next = SharedString::from("Abcd");
        let d = f.push("Abc", next);
        assert_eq!(f.answer(seqs[1], "AB").as_deref(), Some("ABcd"));
        assert_eq!(f.answer(seqs[2], "ABC").as_deref(), Some("ABCd"));
        assert_eq!(f.answer(d, "ABCD").as_deref(), Some("ABCD"));
        assert!(f.is_empty());
        assert_eq!(f.answer(seqs[2], "ABC"), None, "a later edit has been answered since");
    }

    #[test]
    fn second_answer_for_the_same_edit_replaces_the_first_keeping_later_typing() {
        let mut f = InFlight::default();
        let one = f.push("", "a".into());
        f.push("a", "ab".into());
        f.push("ab", "abc".into());
        assert_eq!(f.answer(one, "A").as_deref(), Some("Abc"));
        assert_eq!(f.answer(one, "a!").as_deref(), Some("a!bc"));
        // A value the page sets on its own ends that edit's answers.
        f.clear();
        assert_eq!(f.answer(one, "a"), None);
    }

    #[test]
    fn what_a_second_answer_appends_goes_before_later_typing() {
        let mut f = InFlight::default();
        let one = f.push("", "x".into());
        f.push("x", "xa".into());
        f.push("xa", "xab".into());
        assert_eq!(f.answer(one, "X").as_deref(), Some("Xab"));
        assert_eq!(f.answer(one, "Xy").as_deref(), Some("Xyab"));
    }

    #[test]
    fn first_answer_appending_text_goes_before_later_typing() {
        let mut f = InFlight::default();
        let one = f.push("", "x".into());
        f.push("x", "xa".into());
        f.push("xa", "xab".into());
        assert_eq!(f.answer(one, "x-").as_deref(), Some("x-ab"));
    }

    #[test]
    fn selection_ending_at_insertion_point_does_not_grow() {
        let by = Change::between("12", "12/");
        assert_eq!(by.map_selection(&(0..2)), 0..2);
        // A caret there, and a selection starting there, go past what was inserted.
        assert_eq!(by.map_selection(&(2..2)), 3..3);
        assert_eq!(Change::between("1234", "12/34").map_selection(&(2..4)), 3..5);
    }

    #[test]
    fn max_eviction_resets_last() {
        let mut f = InFlight::default();
        let one = f.push("", "x".into());
        assert_eq!(f.answer(one, "x").as_deref(), Some("x"));
        let mut shown = String::from("x");
        for _ in 0..=MAX {
            let next = format!("{shown}a");
            f.push(&shown, next.clone().into());
            shown = next;
        }
        // The oldest waiting edit is gone: the others no longer start at that answer.
        assert_eq!(f.answer(one, "X"), None);
    }

    #[test]
    fn a_second_answer_keeps_a_later_backspace() {
        let mut f = InFlight::default();
        let one = f.push("", "x".into());
        f.push("x", "".into());
        assert_eq!(f.answer(one, "x").as_deref(), Some(""));
        // What it appends stays; the backspace removes only what it removed before.
        let mut f = InFlight::default();
        let one = f.push("a", "ax".into());
        f.push("ax", "a".into());
        assert_eq!(f.answer(one, "aX").as_deref(), Some("a"));
        assert_eq!(f.answer(one, "aXy").as_deref(), Some("ay"));
    }

    #[test]
    fn a_rejected_edit_drops_only_itself() {
        let mut f = InFlight::default();
        let one = f.push("12", "12x".into());
        let _two = f.push("12x", "12x3".into());
        // The page refused the letter: it keeps "12"; the later digit stays.
        assert_eq!(f.answer(one, "12").as_deref(), Some("123"));
    }
}
