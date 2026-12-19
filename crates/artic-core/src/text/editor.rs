use super::{EditAction, Motion, segment};
use crate::reactive::Signal;

/// The two ends of a selection, in UTF-8 bytes at grapheme boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    anchor: usize,
    active: usize,
}

impl Selection {
    /// Places both ends at the same position.
    fn collapsed(at: usize) -> Self {
        Self {
            anchor: at,
            active: at,
        }
    }

    /// The end that stays put when extending a selection.
    pub fn anchor(self) -> usize {
        self.anchor
    }

    /// The end that follows the caret.
    pub fn active(self) -> usize {
        self.active
    }
}

/// A text buffer and selection. The editor owns the signal that publishes text changes.
#[derive(Debug)]
pub struct TextEditor {
    text: Signal<String>,
    selection: Selection,
}

impl TextEditor {
    /// Creates an editor with the caret at the start of `text`.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: Signal::new_unowned(text.into()),
            selection: Selection::collapsed(0),
        }
    }

    /// Borrows the text, subscribing the running observer to changes.
    pub fn with_text<R>(&self, read: impl FnOnce(&str) -> R) -> R {
        self.text.with(|text| read(text))
    }

    /// Copies the text, subscribing the running observer to changes.
    pub fn text(&self) -> String {
        self.text.get()
    }

    /// Returns the selection without subscribing to changes.
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Applies an action, notifying readers only if the text changes.
    pub fn apply(&mut self, action: EditAction) {
        let at = self.selection.active;
        match action {
            EditAction::Insert(inserted) => {
                if !inserted.is_empty() {
                    self.text.update(|text| {
                        text.insert_str(at, &inserted);
                        self.selection =
                            Selection::collapsed(segment::snap_forward(text, at + inserted.len()));
                    });
                }
            }
            EditAction::Move { to } => {
                let offset = self.text.with_untracked(|text| match to {
                    Motion::GraphemeBackward => segment::prev_grapheme(text, at),
                    Motion::GraphemeForward => segment::next_grapheme(text, at),
                });
                self.selection = Selection::collapsed(offset);
            }
        }
    }
}

impl Drop for TextEditor {
    fn drop(&mut self) {
        self.text.dispose_if_reachable();
    }
}
