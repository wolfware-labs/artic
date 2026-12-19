//! Text editing in logical order. Positions count UTF-8 bytes at grapheme boundaries.

mod action;
mod editor;
mod history;
mod lines;
mod segment;
#[cfg(test)]
mod tests;

pub use action::{EditAction, Motion};
pub use editor::{Selection, TextEditor};
pub use lines::{Affinity, Caret, Vertical, VisualLines};
