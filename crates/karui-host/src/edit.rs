//! Editing commands from the main process (`webContents.cut()`, `copy()`, `paste()` and
//! `selectAll()`, what HML's context menu calls), and the selection that events about a text field
//! carry to the page.

use std::ops::Range;

use gpui::{App, Context, Entity, Focusable as _, Window};
use karui_electron::EditCommand;

use crate::text_input::TextInput;
use crate::view::WindowView;

impl WindowView {
    /// Runs `command` on the focused text field, exactly as its keyboard shortcut would (so a
    /// password field gives nothing away, a number field filters what is pasted and a read-only
    /// one does not change). With no field focused, Copy and SelectAll go to the focused text
    /// block's selection; otherwise nothing happens.
    pub fn edit(&mut self, command: EditCommand, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .interact
            .inputs
            .values()
            .find(|state| state.entity.read(cx).focus_handle(cx).is_focused(window));
        // With no field focused, Copy and SelectAll act on the focused text block (see `selection`).
        let Some(field) = focused.map(|state| state.entity.clone()) else {
            self.selection_command(command, cx);
            return;
        };
        field.update(cx, |field, cx| field.run_command(command, window, cx));
    }
}

/// `json` (an event about a text field) with the field's `selectionStart` and `selectionEnd`
/// (UTF-16 offsets, as in the DOM). Unchanged for an event about anything else.
pub(crate) fn with_selection(json: String, selection: Option<Range<usize>>) -> String {
    let (Some(selection), Some(body)) = (selection, json.strip_suffix('}')) else { return json };
    format!(r#"{body},"selectionStart":{},"selectionEnd":{}}}"#, selection.start, selection.end)
}

/// The selection of `field`, when the event is about one.
pub(crate) fn selection_of(field: Option<&Entity<TextInput>>, cx: &App) -> Option<Range<usize>> {
    field.map(|field| field.read(cx).selection_utf16())
}
