/// One operation on a [text editor](super::TextEditor).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditAction {
    /// Replaces the selection or inserts text at the caret.
    Insert(String),
    /// Moves the caret in logical order.
    Move {
        /// Where to move.
        to: Motion,
        /// Keeps the anchor in place when true.
        extend: bool,
    },
    /// Deletes the selection or, when empty, the text from the caret to the destination.
    Delete(Motion),
    /// Selects the entire document from start to end.
    SelectAll,
    /// Reverses the last edit or group of typing.
    Undo,
    /// Restores the most recently undone edit or group.
    Redo,
}

/// A destination relative to the active end of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Motion {
    /// One extended grapheme cluster toward the start.
    GraphemeBackward,
    /// One extended grapheme cluster toward the end.
    GraphemeForward,
    /// The start of the word before the caret.
    WordBackward,
    /// The end of the word after the caret.
    WordForward,
    /// The start of the logical line.
    LineStart,
    /// The end of the logical line before its newline.
    LineEnd,
    /// The visual line above, keeping the goal column.
    VisualLineUp,
    /// The visual line below, keeping the goal column.
    VisualLineDown,
    /// The start of the current visual line.
    VisualLineStart,
    /// The end of the current visual line.
    VisualLineEnd,
    /// The start of the buffer.
    DocumentStart,
    /// The end of the buffer.
    DocumentEnd,
}
