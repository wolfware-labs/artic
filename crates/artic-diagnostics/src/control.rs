use std::borrow::Cow;

/// Returns whether a diagnostic escapes this character. This includes every control
/// character except tab, plus bidirectional embeddings, overrides, isolates and their terminators.
#[must_use]
pub fn is_display_control(character: char) -> bool {
    (character != '\t' && character.is_control())
        || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Escapes control characters in diagnostic text, borrowing unchanged text.
pub(crate) fn escaped(text: &str) -> Cow<'_, str> {
    let Some(first) = text.find(is_display_control) else {
        return Cow::Borrowed(text);
    };
    let mut escaped = String::with_capacity(text.len());
    escaped.push_str(&text[..first]);
    for character in text[first..].chars() {
        if is_display_control(character) {
            escaped.extend(character.escape_debug());
        } else {
            escaped.push(character);
        }
    }
    Cow::Owned(escaped)
}
