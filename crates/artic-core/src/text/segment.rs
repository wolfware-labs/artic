use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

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

/// Rounds a scalar boundary up to the next grapheme boundary if it falls inside a cluster.
pub(super) fn snap_forward(text: &str, at: usize) -> usize {
    if is_grapheme_boundary(text, at) {
        at
    } else {
        next_grapheme(text, at)
    }
}

/// Clamps an offset to the buffer and rounds down to an extended grapheme boundary.
pub(super) fn snap_back(text: &str, at: usize) -> usize {
    let at = text.floor_char_boundary(at);
    if is_grapheme_boundary(text, at) {
        at
    } else {
        prev_grapheme(text, at)
    }
}

/// Word motion skips segments without letters or numbers.
fn is_word(part: &str) -> bool {
    part.chars().any(char::is_alphanumeric)
}

/// Finds the next word end, including the rest of the current word.
pub(super) fn word_forward(text: &str, at: usize) -> usize {
    let end = text[at..]
        .split_word_bound_indices()
        .find(|(_, part)| is_word(part))
        .map_or(text.len(), |(start, part)| at + start + part.len());
    snap_forward(text, end)
}

/// Finds the previous word start, including the start of the current word.
pub(super) fn word_backward(text: &str, at: usize) -> usize {
    let start = text[..at]
        .split_word_bound_indices()
        .rev()
        .find(|(_, part)| is_word(part))
        .map_or(0, |(start, _)| start);
    snap_back(text, start)
}

/// The first byte after the previous newline.
pub(super) fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The start of the next newline, treating CRLF as one cluster.
pub(super) fn line_end(text: &str, at: usize) -> usize {
    text[at..]
        .find('\n')
        .map_or(text.len(), |i| snap_back(text, at + i))
}

/// Whether an insertion can take part in a typing group.
pub(super) fn one_grapheme(text: &str) -> bool {
    !text.is_empty() && next_grapheme(text, 0) == text.len()
}
