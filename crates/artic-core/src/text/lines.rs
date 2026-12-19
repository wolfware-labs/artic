use super::{Motion, segment};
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

    /// Finds the next position or rejects a layout that excludes the current caret.
    pub(super) fn destination(
        self,
        to: Motion,
        text: &str,
        lines: &dyn VisualLines,
        goal: &mut Option<f32>,
    ) -> Option<Self> {
        let at = self.offset;
        let previous = goal.take();
        let offset = match to {
            Motion::GraphemeBackward => segment::prev_grapheme(text, at),
            Motion::GraphemeForward => segment::next_grapheme(text, at),
            Motion::WordBackward => segment::word_backward(text, at),
            Motion::WordForward => segment::word_forward(text, at),
            Motion::LineStart => segment::line_start(text, at),
            Motion::LineEnd => segment::line_end(text, at),
            Motion::DocumentStart => 0,
            Motion::DocumentEnd => text.len(),
            Motion::VisualLineStart | Motion::VisualLineEnd => {
                let line = lines.line(self);
                if !(line.start..=line.end).contains(&at) {
                    return None;
                }
                if to == Motion::VisualLineEnd {
                    return Some(Self {
                        offset: segment::snap_back(text, line.end),
                        affinity: Affinity::Upstream,
                    });
                }
                segment::snap_back(text, line.start)
            }
            Motion::VisualLineUp | Motion::VisualLineDown => {
                let x = previous.unwrap_or_else(|| lines.x(self));
                *goal = Some(x);
                let (step, edge) = if to == Motion::VisualLineUp {
                    (Vertical::Up, 0)
                } else {
                    (Vertical::Down, text.len())
                };
                if let Some(target) = lines.caret_at(self, step, x) {
                    return Some(Self {
                        offset: segment::snap_back(text, target.offset),
                        affinity: target.affinity,
                    });
                }
                edge
            }
        };
        Some(Self::downstream(offset))
    }
}
