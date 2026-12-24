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

use std::collections::VecDeque;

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

    /// The change moved through `by` (a change made before it in the same text).
    fn rebase(&self, by: &Change) -> Change {
        let at = by.map(self.at);
        let end = by.map(self.at + self.removed).max(at);
        Change { at, removed: end - at, inserted: self.inserted.clone() }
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
        }
        self.next
    }

    /// The page set the value on its own: no edit is waiting any more.
    pub(crate) fn clear(&mut self) {
        self.edits.clear();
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
    /// later edits on top), or `None` when that edit is not waiting (answered already, or
    /// dropped).
    pub(crate) fn answer(&mut self, seq: u64, value: &str) -> Option<SharedString> {
        let i = self.edits.iter().position(|e| e.seq == seq)?;
        let answered = self.edits.drain(..=i).last().expect("position is in range");
        let mut old: SharedString = answered.after;
        let mut new: SharedString = SharedString::from(value.to_owned());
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
        assert_eq!(f.answer(d, "ABCD"), None, "answered already");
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
