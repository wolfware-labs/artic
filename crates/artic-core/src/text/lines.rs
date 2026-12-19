use std::ops::Range;

/// Which line owns a caret at a soft wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinity {
    /// The end of the preceding line.
    Upstream,
    /// The start of the following line.
    Downstream,
}

/// A byte offset and its side of a soft wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    /// A UTF-8 byte offset at a grapheme boundary.
    pub offset: usize,
    /// Which line to use when the offset belongs to two lines.
    pub affinity: Affinity,
}

/// Direction of a move between visual lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vertical {
    /// The previous line.
    Up,
    /// The next line.
    Down,
}

/// The layout of the editor's current text. Refresh it when the text or wrapping changes.
pub trait VisualLines {
    /// The bytes of the line containing the caret, excluding any line break.
    /// Both endpoints are valid caret positions.
    fn line(&self, caret: Caret) -> Range<usize>;

    /// The horizontal position of the caret on its line.
    fn x(&self, caret: Caret) -> f32;

    /// The nearest caret to `x` on the adjacent line, or `None` if that line does not exist.
    /// At a soft wrap, return the affinity that keeps the caret on the target line.
    fn caret_at(&self, from: Caret, step: Vertical, x: f32) -> Option<Caret>;
}

impl Caret {
    /// Places a caret on the following line at a wrap.
    pub(super) fn downstream(offset: usize) -> Self {
        Self {
            offset,
            affinity: Affinity::Downstream,
        }
    }
}
