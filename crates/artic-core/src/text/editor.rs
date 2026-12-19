use super::{EditAction, Motion, segment};
use crate::reactive::Signal;
use std::ops::Range;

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

    /// The selected bytes, ordered regardless of which way the selection runs.
    fn range(self) -> Range<usize> {
        self.anchor.min(self.active)..self.anchor.max(self.active)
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
        let range = self.selection.range();
        match action {
            EditAction::Insert(inserted) => self.replace(range, inserted),
            EditAction::Move { to, extend } => {
                let collapse = !extend && !range.is_empty();
                let offset = match to {
                    Motion::GraphemeBackward if collapse => range.start,
                    Motion::GraphemeForward if collapse => range.end,
                    _ => self.destination(to),
                };
                self.selection.active = offset;
                if !extend {
                    self.selection.anchor = offset;
                }
            }
            EditAction::Delete(to) => {
                let mut selection = self.selection;
                if range.is_empty() {
                    selection.active = self.destination(to);
                }
                self.replace(selection.range(), String::new());
            }
            EditAction::SelectAll => {
                self.selection = Selection {
                    anchor: 0,
                    active: self.text.with_untracked(String::len),
                };
            }
        }
    }

    /// Finds a destination starting at the active end.
    fn destination(&self, to: Motion) -> usize {
        let at = self.selection.active;
        self.text.with_untracked(|text| match to {
            Motion::GraphemeBackward => segment::prev_grapheme(text, at),
            Motion::GraphemeForward => segment::next_grapheme(text, at),
            Motion::WordBackward => segment::word_backward(text, at),
            Motion::WordForward => segment::word_forward(text, at),
        })
    }

    /// Replaces the selected bytes and puts the caret after the insertion.
    fn replace(&mut self, range: Range<usize>, inserted: String) {
        if self
            .text
            .with_untracked(|text| text[range.clone()] == inserted)
        {
            self.selection = Selection::collapsed(range.end);
            return;
        }
        self.text.update(|text| {
            let end = range.start + inserted.len();
            text.replace_range(range, &inserted);
            let offset = if inserted.is_empty() {
                segment::snap_back(text, end)
            } else {
                segment::snap_forward(text, end)
            };
            self.selection = Selection::collapsed(offset);
        });
    }
}

impl Drop for TextEditor {
    fn drop(&mut self) {
        self.text.dispose_if_reachable();
    }
}
