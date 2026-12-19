use std::borrow::Cow;

/// Whether to show a character unchanged. Keep tabs, quotes, backslashes and every character
/// that `char::escape_debug` leaves as it is.
#[must_use]
pub fn shows_as_is(character: char) -> bool {
    character == '\t'
        || matches!(character, '"' | '\'' | '\\')
        || character.escape_debug().len() == 1
}

/// Escapes characters that [`shows_as_is`] rejects and borrows text that needs no escapes.
#[must_use]
pub fn escape_for_display(text: &str) -> Cow<'_, str> {
    let Some(first) = text.find(|character| !shows_as_is(character)) else {
        return Cow::Borrowed(text);
    };
    let mut escaped = String::with_capacity(text.len());
    escaped.push_str(&text[..first]);
    for character in text[first..].chars() {
        if !shows_as_is(character) {
            escaped.extend(character.escape_debug());
        } else {
            escaped.push(character);
        }
    }
    Cow::Owned(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Keep printable text and tabs, and escape invisible characters even outside control ranges.
    #[test]
    fn characters_shown_as_written() {
        let shown = [
            '\t',
            'a',
            ' ',
            '"',
            '\'',
            '\\',
            'é',
            '…',
            '中',
            '\u{1f600}',
            '\u{fffd}',
        ];
        let hidden = [
            '\x1b',
            '\x07',
            '\x7f',
            '\u{85}',
            '\n',
            '\r',
            '\0',
            '\u{a0}',
            '\u{ad}',
            '\u{301}',
            '\u{61c}',
            '\u{200b}',
            '\u{200d}',
            '\u{200e}',
            '\u{200f}',
            '\u{2060}',
            '\u{3000}',
            '\u{e000}',
            '\u{feff}',
            '\u{e0041}',
            '\u{10ffff}',
            '\u{378}',
        ];
        for character in shown {
            assert!(shows_as_is(character), "{character:?}");
        }
        for character in hidden
            .into_iter()
            .chain('\u{2028}'..='\u{202f}')
            .chain('\u{2065}'..='\u{206a}')
        {
            assert!(!shows_as_is(character), "{character:?}");
        }
    }
}
