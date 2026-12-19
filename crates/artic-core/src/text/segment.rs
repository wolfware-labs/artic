use unicode_segmentation::GraphemeCursor;

/// Advances one extended grapheme, stopping at the end.
pub(super) fn next_grapheme(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .expect("the cursor has the whole buffer")
        .unwrap_or(text.len())
}

/// Steps back one extended grapheme, stopping at the start.
pub(super) fn prev_grapheme(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .prev_boundary(text, 0)
        .expect("the cursor has the whole buffer")
        .unwrap_or(0)
}

/// Whether the scalar boundary at `at` also separates two graphemes.
fn is_grapheme_boundary(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true)
        .is_boundary(text, 0)
        .expect("the cursor has the whole buffer")
}

/// Skips the rest of a cluster that now spans the insertion point.
pub(super) fn snap_forward(text: &str, at: usize) -> usize {
    if is_grapheme_boundary(text, at) {
        at
    } else {
        next_grapheme(text, at)
    }
}
