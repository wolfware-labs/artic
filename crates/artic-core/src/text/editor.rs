use super::history::History;
use super::{Affinity, Caret, EditAction, Motion, Vertical, VisualLines, segment};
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
    #[must_use]
    pub fn anchor(self) -> usize {
        self.anchor
    }

    /// The end that follows the caret.
    #[must_use]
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
    #[must_use]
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
    #[must_use]
    pub fn text(&self) -> String {
        self.text.get()
    }

    /// Returns the selection without subscribing to changes.
    #[must_use]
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
        let goal = self.goal_x.take();
        let active = self.selection.active;
        let resolve = |to, goal| {
            self.text
                .with_untracked(|text| destination(active, to, text, lines, goal))
        };
        match action {
            EditAction::Insert(inserted) => self.replace(range, inserted),
            EditAction::Move { to, extend } => {
                let collapse = !extend && !range.is_empty();
                let caret = match to {
                    Motion::GraphemeBackward if collapse => Caret::downstream(range.start),
                    Motion::GraphemeForward if collapse => Caret::downstream(range.end),
                    _ => {
                        let Some(target) = resolve(to, goal) else {
                            return;
                        };
                        self.goal_x = target.goal;
                        target.caret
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
                    let Some(target) = resolve(to, None) else {
                        return;
                    };
                    selection.active = target.caret;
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

/// The result of a motion, including the column to keep for the next vertical move.
struct Target {
    /// The next active end of the selection.
    caret: Caret,
    /// The horizontal position to aim for on another vertical move.
    goal: Option<f32>,
}

/// Resolves a motion or rejects a layout that excludes the current caret.
fn destination(
    from: Caret,
    to: Motion,
    text: &str,
    lines: &dyn VisualLines,
    goal: Option<f32>,
) -> Option<Target> {
    let at = from.offset;
    let caret = match to {
        Motion::GraphemeBackward => Caret::downstream(segment::prev_grapheme(text, at)),
        Motion::GraphemeForward => Caret::downstream(segment::next_grapheme(text, at)),
        Motion::WordBackward => Caret::downstream(segment::word_backward(text, at)),
        Motion::WordForward => Caret::downstream(segment::word_forward(text, at)),
        Motion::LineStart => Caret::downstream(segment::line_start(text, at)),
        Motion::LineEnd => Caret::downstream(segment::line_end(text, at)),
        Motion::DocumentStart => Caret::downstream(0),
        Motion::DocumentEnd => Caret::downstream(text.len()),
        Motion::VisualLineStart | Motion::VisualLineEnd => {
            let line = lines.line(from);
            if !(line.start..=line.end).contains(&at) {
                return None;
            }
            if to == Motion::VisualLineEnd {
                Caret {
                    offset: segment::snap_back(text, line.end),
                    affinity: Affinity::Upstream,
                }
            } else {
                Caret::downstream(segment::snap_back(text, line.start))
            }
        }
        Motion::VisualLineUp | Motion::VisualLineDown => {
            let x = goal.unwrap_or_else(|| lines.x(from));
            let (step, edge) = if to == Motion::VisualLineUp {
                (Vertical::Up, 0)
            } else {
                (Vertical::Down, text.len())
            };
            let caret = match lines.caret_at(from, step, x) {
                Some(target) => Caret {
                    offset: segment::snap_back(text, target.offset),
                    affinity: target.affinity,
                },
                None => Caret::downstream(edge),
            };
            return Some(Target {
                caret,
                goal: Some(x),
            });
        }
    };
    Some(Target { caret, goal: None })
}

impl Drop for TextEditor {
    fn drop(&mut self) {
        self.text.dispose_if_reachable();
    }
}
