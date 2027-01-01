//! Text excerpts and editing in logical order. Editor positions count UTF-8 bytes at grapheme
//! boundaries.

use std::fmt;

mod action;
mod editor;
mod history;
mod keymap;
mod lines;
mod segment;
#[cfg(test)]
mod tests;

pub use action::{EditAction, Motion};
pub use editor::{Selection, TextEditor};
pub use lines::{Affinity, Caret, Vertical, VisualLines};

/// Displays the first 64 Unicode scalar values, followed by an ellipsis if more remain.
#[derive(Debug, Clone, Copy)]
pub struct Excerpt<'a>(pub &'a str);

impl fmt::Display for Excerpt<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.char_indices().nth(64) {
            Some((end, _)) => write!(f, "{}…", &self.0[..end]),
            None => f.write_str(self.0),
        }
    }
}
