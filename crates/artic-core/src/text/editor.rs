use super::history::History;
use super::{Caret, EditAction, Motion, VisualLines, segment};
use crate::reactive::Signal;
use std::ops::Range;

/// The two ends of a selection, in UTF-8 bytes at grapheme boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    anchor: usize,
    active: Caret,
}

impl Selection {
    /// Places both ends at the same position.
    fn collapsed(at: usize) -> Self {
        Self {
            anchor: at,
            active: Caret::downstream(at),
        }
    }

    /// The selected bytes, ordered regardless of which way the selection runs.
    fn range(self) -> Range<usize> {
        self.anchor.min(self.active.offset)..self.anchor.max(self.active.offset)
    }

    /// The end that stays put when extending a selection.
    pub fn anchor(self) -> usize {
        self.anchor
    }

    /// The end that follows the caret.
    pub fn active(self) -> Caret {
        self.active
    }
}

/// A text buffer and selection. The editor owns the signal that publishes text changes.
#[derive(Debug)]
pub struct TextEditor {
    text: Signal<String>,
    selection: Selection,
    goal_x: Option<f32>,
    history: History,
}

impl TextEditor {
    /// Creates an editor with the caret at the start of `text`.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: Signal::new_unowned(text.into()),
            selection: Selection::collapsed(0),
            goal_x: None,
            history: History::default(),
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
    /// Supply a layout of the current text for visual motions.
    pub fn apply(&mut self, action: EditAction, lines: &dyn VisualLines) {
        let range = self.selection.range();
        if !matches!(action, EditAction::Insert(_)) {
            self.history.close_group();
        }
        let mut goal = self.goal_x.take();
        let active = self.selection.active;
        let destination = |to, goal: &mut Option<f32>| {
            self.text
                .with_untracked(|text| active.destination(to, text, lines, goal))
        };
        match action {
            EditAction::Insert(inserted) => self.replace(range, inserted),
            EditAction::Move { to, extend } => {
                let collapse = !extend && !range.is_empty();
                let caret = match to {
                    Motion::GraphemeBackward if collapse => Caret::downstream(range.start),
                    Motion::GraphemeForward if collapse => Caret::downstream(range.end),
                    _ => {
                        let Some(target) = destination(to, &mut goal) else {
                            return;
                        };
                        self.goal_x = goal;
                        target
                    }
                };
                self.selection.active = caret;
                if !extend {
                    self.selection.anchor = caret.offset;
                }
            }
            EditAction::Delete(to) => {
                let mut selection = self.selection;
                if range.is_empty() {
                    let Some(target) = destination(to, &mut None) else {
                        return;
                    };
                    selection.active = target;
                }
                self.replace(selection.range(), String::new());
            }
            EditAction::Undo | EditAction::Redo => {
                let replay = if action == EditAction::Undo {
                    self.history.undo()
                } else {
                    self.history.redo()
                };
                if let Some(replay) = replay {
                    self.text
                        .update(|text| text.replace_range(replay.range, replay.text));
                    self.selection = replay.selection;
                }
            }
            EditAction::SelectAll => {
                self.selection = Selection {
                    anchor: 0,
                    active: Caret::downstream(self.text.with_untracked(String::len)),
                };
            }
        }
    }

    /// Replaces the selected bytes and puts the caret after the insertion.
    fn replace(&mut self, range: Range<usize>, inserted: String) {
        if self
            .text
            .with_untracked(|text| text[range.clone()] == inserted)
        {
            self.history.close_group();
            self.selection = Selection::collapsed(range.end);
            return;
        }
        self.text.update(|text| {
            let at = range.start;
            let removed = text[range.clone()].to_owned();
            let end = at + inserted.len();
            text.replace_range(range, &inserted);
            let offset = if inserted.is_empty() {
                segment::snap_back(text, end)
            } else {
                segment::snap_forward(text, end)
            };
            let after = Selection::collapsed(offset);
            self.history
                .record(at, removed, inserted, self.selection, after);
            self.selection = after;
        });
    }
}

impl Drop for TextEditor {
    fn drop(&mut self) {
        self.text.dispose_if_reachable();
    }
}
