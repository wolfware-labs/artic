use super::{Selection, segment};
use std::ops::Range;

/// Edits on either side of the current document state.
#[derive(Debug, Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    typing: bool,
}

/// The exact bytes and selections on both sides of one undo step.
#[derive(Debug)]
struct Step {
    at: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

/// The part of a step to apply in one direction.
pub(super) struct Replay<'a> {
    pub range: Range<usize>,
    pub text: &'a str,
    pub selection: Selection,
}

impl History {
    /// Keeps the next keystroke separate from the preceding group.
    pub fn close_group(&mut self) {
        self.typing = false;
    }

    /// Records an edit, joining adjacent single-grapheme inserts until a new word starts.
    pub fn record(
        &mut self,
        at: usize,
        removed: String,
        inserted: String,
        before: Selection,
        after: Selection,
    ) {
        self.redo.clear();
        let typing = removed.is_empty() && segment::one_grapheme(&inserted);
        if typing
            && self.typing
            && let Some(last) = self.undo.last_mut()
            && last.at + last.inserted.len() == at
            && (!last.inserted.ends_with(char::is_whitespace)
                || inserted.starts_with(char::is_whitespace))
        {
            last.inserted.push_str(&inserted);
            last.after = after;
            return;
        }
        self.typing = typing;
        self.undo.push(Step {
            at,
            removed,
            inserted,
            before,
            after,
        });
    }

    /// Moves the latest edit to redo and returns its inverse.
    pub fn undo(&mut self) -> Option<Replay<'_>> {
        self.redo.push(self.undo.pop()?);
        let step = self.redo.last()?;
        Some(Replay {
            range: step.at..step.at + step.inserted.len(),
            text: &step.removed,
            selection: step.before,
        })
    }

    /// Moves the next edit back to undo and returns the original replacement.
    pub fn redo(&mut self) -> Option<Replay<'_>> {
        self.undo.push(self.redo.pop()?);
        let step = self.undo.last()?;
        Some(Replay {
            range: step.at..step.at + step.removed.len(),
            text: &step.inserted,
            selection: step.after,
        })
    }
}
