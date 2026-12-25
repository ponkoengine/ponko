//! Clipboard shortcuts for the focused retained text field.
#![deny(missing_docs)]
use crate::ui::{Ui, UiEvent, UiWidget};
impl Ui {
    /// Selected UTF-8 text, only when a text input has focus and is not composing.
    pub fn selected_text(&self) -> Option<&str> {
        let n = self.node(self.focus()?)?;
        if n.widget != UiWidget::TextInput || !n.preedit.is_empty() {
            return None;
        }
        Some(&n.text[n.caret.min(n.anchor)..n.caret.max(n.anchor)])
    }
    /// Delete a focused field's selection after a successful clipboard copy.
    pub fn cut_selection(&mut self) {
        let Some(id) = self.focus() else {
            return;
        };
        if self.selected_text().is_none_or(str::is_empty) {
            return;
        }
        let n = self.node_mut(id).unwrap();
        let start = n.caret.min(n.anchor);
        n.text.replace_range(start..n.caret.max(n.anchor), "");
        n.caret = start;
        n.anchor = start;
        self.events.push(UiEvent::Changed(id));
    }
}
