use crate::{Diagnostic, Diagnostics, SourceMap, Span, escape_for_display, shows_as_is};
use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;

impl Diagnostic {
    /// Returns the first line of the formatted diagnostic. Line breaks in the path and
    /// message appear as escapes. See [`Self::render`] for the complete diagnostic.
    #[must_use]
    pub fn headline(&self, sources: &SourceMap) -> String {
        format!(
            "{}: {}: {}",
            position(sources, self.span),
            self.severity,
            escape_for_display(&self.message)
        )
    }

    /// Renders the diagnostic as plain text, with positions and source lines from `sources`.
    ///
    /// The first line is `path:line:col: severity: message`, the format build output and editors
    /// recognize. Then come the source line with the main place underlined by `^`, each secondary
    /// place underlined by `-` after a `:::` line naming its position, and the help text. A span
    /// that covers no bytes gets one `^`, and a span over several lines is underlined to the end of
    /// its first line. Lines over 240 characters show a window around each label.
    /// Characters that [`shows_as_is`] rejects appear as escapes in messages, labels, help
    /// and paths and as U+FFFD in source lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_diagnostics::{Diagnostic, SourceMap, Span};
    ///
    /// let mut sources = SourceMap::new();
    /// let file = sources.add("view.ui", "<Button Foo=\"1\"/>");
    /// let diagnostic =
    ///     Diagnostic::error(Span::new(file, 8, 11), "unknown property 'Foo' on Button");
    /// assert_eq!(
    ///     diagnostic.render(&sources),
    ///     "view.ui:1:9: error: unknown property 'Foo' on Button\n\
    ///       1 | <Button Foo=\"1\"/>\n  |         ^^^"
    /// );
    /// ```
    #[must_use]
    pub fn render(&self, sources: &SourceMap) -> String {
        let width = self
            .labels
            .iter()
            .map(|label| label.span)
            .chain([self.span])
            .map(|span| {
                sources
                    .get(span.source)
                    .line_col(span.start)
                    .line
                    .to_string()
                    .len()
            })
            .max()
            .unwrap_or(1);
        let mut output = self.headline(sources);
        snippet(
            &mut output,
            sources,
            self.span,
            '^',
            self.label.as_deref(),
            width,
        );
        for label in &self.labels {
            let _ = write!(
                output,
                "\n{:>width$} ::: {}",
                "",
                position(sources, label.span)
            );
            snippet(
                &mut output,
                sources,
                label.span,
                '-',
                Some(&label.message),
                width,
            );
        }
        if let Some(help) = &self.help {
            let _ = write!(output, "\nhelp: {}", escape_for_display(help));
        }
        output
    }
}

impl Diagnostics {
    /// Renders every diagnostic as [`Diagnostic::render`] does, separated by blank lines.
    #[must_use]
    pub fn render(&self, sources: &SourceMap) -> String {
        self.iter()
            .map(|diagnostic| diagnostic.render(sources))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// `path:line:col` for the start of `span`.
fn position(sources: &SourceMap, span: Span) -> String {
    let file = sources.get(span.source);
    let start = file.line_col(span.start);
    format!(
        "{}:{}:{}",
        escape_for_display(&file.path().to_string_lossy()),
        start.line,
        start.column
    )
}

/// Appends the source line `span` starts on and a line underlining the span with `mark`.
fn snippet(
    output: &mut String,
    sources: &SourceMap,
    span: Span,
    mark: char,
    label: Option<&str>,
    width: usize,
) {
    let file = sources.get(span.source);
    let line = file.line_col(span.start).line;
    let offset = file
        .line_start(line)
        .expect("the line contains the span start");
    let text = file.line_text(line);
    let start = span.start - offset;
    let end = span.end.checked_sub(offset).unwrap_or(usize::MAX);
    let (shown, marked) = window(text, start, end);
    let indent: String = shown
        .chars()
        .take(marked.start)
        .map(|character| if character == '\t' { '\t' } else { ' ' })
        .collect();
    let marks = mark.to_string().repeat(marked.len().max(1));
    let _ = write!(output, "\n{line:>width$} | {shown}");
    let _ = write!(output, "\n{:>width$} | {indent}{marks}", "");
    if let Some(label) = label {
        let _ = write!(output, " {}", escape_for_display(label));
    }
}

/// Keeps one source column per character, even when it cannot be shown directly.
fn source_character(character: char) -> char {
    if shows_as_is(character) {
        character
    } else {
        char::REPLACEMENT_CHARACTER
    }
}

/// Tests whether the line fits by reading at most the available number of characters.
fn fits(text: &str, width: usize) -> bool {
    if text.len() > 4 * width {
        return false;
    }
    let mut chars = text.chars();
    chars.nth(width - 1);
    chars.as_str().is_empty()
}

/// Returns the byte where the last few characters begin, or zero for a shorter prefix.
fn suffix_start(text: &str, count: usize) -> usize {
    let mut chars = text.chars();
    if count > 0 {
        chars.nth_back(count - 1);
    }
    chars.as_str().len()
}

/// Returns a line window and the range to underline within it, in characters.
/// Both input offsets count bytes from the beginning of the line.
fn window(text: &str, start: usize, end: usize) -> (Cow<'_, str>, Range<usize>) {
    const WIDTH: usize = 240;
    let start = text.floor_char_boundary(start);
    let end = text.floor_char_boundary(end).max(start);
    if fits(text, WIDTH) {
        let shown = if text.chars().all(shows_as_is) {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(text.chars().map(source_character).collect())
        };
        return (
            shown,
            text[..start].chars().count()..text[..end].chars().count(),
        );
    }

    let length = text[start..end].chars().take(WIDTH).count();
    let marked_len = length.clamp(1, WIDTH - 2);
    let context = (WIDTH - 2 - marked_len) / 2;
    let mut first = suffix_start(&text[..start], context);
    let leading = usize::from(first > 0);
    let trailing = !fits(&text[first..], WIDTH - leading);
    if !trailing {
        first = suffix_start(text, WIDTH - 1);
    }
    let count = WIDTH - leading - usize::from(trailing);

    let mut shown = String::new();
    if first > 0 {
        shown.push('…');
    }
    shown.extend(text[first..].chars().take(count).map(source_character));
    if trailing {
        shown.push('…');
    }
    let offset = text[first..start].chars().count() + leading;
    let marked = offset..(offset + length).min(count + leading);
    (Cow::Owned(shown), marked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    /// Returns a source map with `text` as `views/login.ui`, and that file's id.
    fn login(text: &str) -> (SourceMap, crate::SourceId) {
        let mut sources = SourceMap::new();
        let file = sources.add("views/login.ui", text);
        (sources, file)
    }

    // The first line is `path:line:col: severity: message`.
    #[test]
    fn renders_path_line_col() {
        let text = format!("{}<Button Foo=\"1\"/>\n", "\n".repeat(11));
        let (sources, file) = login(&text);
        let start = text.find("Foo").expect("has Foo");

        let rendered = Diagnostic::error(
            Span::new(file, start, start + 3),
            "unknown property 'Foo' on Button",
        )
        .render(&sources);

        assert_eq!(
            rendered.lines().next(),
            Some("views/login.ui:12:9: error: unknown property 'Foo' on Button")
        );
    }

    // An empty span at the very end of the file renders one caret after the last character.
    #[test]
    fn span_at_end_of_file() {
        let (sources, file) = login("<A>");

        let rendered = Diagnostic::error(Span::new(file, 3, 3), "expected '</A>'").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:4: error: expected '</A>'\n1 | <A>\n  |    ^"
        );
    }

    // An empty file renders line 1, column 1, with an empty source line.
    #[test]
    fn empty_file() {
        let (sources, file) = login("");

        let rendered =
            Diagnostic::error(Span::new(file, 0, 0), "expected a root element").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:1: error: expected a root element\n1 | \n  | ^"
        );
    }

    // A mark wider than the window fills the space between the ellipses.
    #[test]
    fn window_clips_a_long_mark_from_its_start() {
        let text = format!("{}{}{}", "a".repeat(200), "X".repeat(300), "b".repeat(200));
        let (shown, marked) = window(&text, 200, 500);

        assert_eq!(shown, format!("…{}…", "X".repeat(238)));
        assert_eq!(marked, 1..239);
    }

    // One extra character beyond the window calls for a trailing ellipsis.
    #[test]
    fn window_centers_a_short_mark_in_characters() {
        let text = format!("{}HERE{}", "é".repeat(200), "b".repeat(119));
        let start = text.find("HERE").unwrap();
        let (shown, marked) = window(&text, start, start + 4);

        assert_eq!(
            shown,
            format!("…{}HERE{}…", "é".repeat(117), "b".repeat(117))
        );
        assert_eq!(marked, 118..122);
    }

    // A mark at the end leaves room for more context on the left.
    #[test]
    fn window_ends_at_the_last_character() {
        let text = format!("{}!", "a".repeat(299));
        let (shown, marked) = window(&text, 299, 300);

        assert_eq!(shown, format!("…{}!", "a".repeat(238)));
        assert_eq!(marked, 239..240);
    }

    // Multibyte characters keep one column at each edge and on both sides of a centered mark.
    #[test]
    fn multibyte_windows() {
        let line = format!("{}水{}", "é".repeat(260), "😀".repeat(260));
        let (sources, file) = login(&format!("{line}\nnext"));
        let middle = line.find('水').unwrap();
        let end = line.len();
        let first = format!("{}…", "é".repeat(239));
        let centered = format!("…{}水{}…", "é".repeat(118), "😀".repeat(119));
        let last = format!("…{}", "😀".repeat(239));
        for (range, column, shown, indent, marks) in [
            (0..2, 1, &first, 0, "^"),
            (middle..middle + 3, 261, &centered, 119, "^"),
            (end - 4..end, 521, &last, 239, "^"),
            (end..end, 522, &last, 240, "^"),
            (end - 8..end + 3, 520, &last, 238, "^^"),
        ] {
            let span = Span::new(file, range.start, range.end);
            let rendered = Diagnostic::error(span, "bad").render(&sources);
            assert_eq!(
                rendered,
                format!(
                    "views/login.ui:1:{column}: error: bad\n1 | {shown}\n  | {}{marks}",
                    " ".repeat(indent)
                )
            );
        }
    }

    // A line that fits exactly has no ellipses, even when each character takes several bytes.
    #[test]
    fn window_at_exact_width() {
        for (character, bytes) in [("é", 2), ("\u{1F600}", 4)] {
            let line = character.repeat(240);
            let (sources, file) = login(&line);
            let rendered = Diagnostic::error(Span::new(file, 0, bytes), "bad").render(&sources);
            assert_eq!(
                rendered,
                format!("views/login.ui:1:1: error: bad\n1 | {line}\n  | ^")
            );
        }
    }

    // A span over several lines is underlined to the end of its first line.
    #[test]
    fn multi_line_span_underlines_its_first_line() {
        let (sources, file) = login("<A b=\"x\ny\"/>");

        let rendered = Diagnostic::error(Span::new(file, 3, 10), "bad value").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:4: error: bad value\n1 | <A b=\"x\n  |    ^^^^"
        );
    }

    // A span ending on an earlier line underlines the rest of its starting line.
    #[test]
    fn inverted_span_ends_on_an_earlier_line() {
        let (sources, file) = login("ab\ncdef");
        let rendered = Diagnostic::error(Span::new(file, 4, 1), "bad").render(&sources);
        assert_eq!(
            rendered,
            "views/login.ui:2:2: error: bad\n2 | cdef\n  |  ^^^"
        );
    }

    // Underlines line up under text that has tabs and multi-byte characters before them.
    #[test]
    fn underline_aligns_after_tabs_and_wide_characters() {
        let (sources, file) = login("\t<A é=\"1\" b=\"2\"/>");
        let start = "\t<A é=\"1\" ".len();

        let rendered = Diagnostic::error(Span::new(file, start, start + 1), "x").render(&sources);

        assert_eq!(rendered.lines().nth(2), Some("  | \t         ^"));
    }

    // A line separator takes one source column and cannot split the message.
    #[test]
    fn line_separator_keeps_the_mark_under_the_value() {
        let (sources, file) = login("a\u{2028}b");
        let rendered = Diagnostic::error(Span::new(file, 4, 5), "bad '\u{2028}'").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:3: error: bad '\\u{2028}'\n1 | a\u{fffd}b\n  |   ^"
        );
    }

    // A control takes one source column, and a quoted value shows the escape in the message.
    #[test]
    fn controls_keep_the_mark_under_the_value() {
        let (sources, file) = login("\x1b\x07ab");
        let rendered = Diagnostic::error(Span::new(file, 2, 4), "bad '\x1b'").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:3: error: bad '\\u{1b}'\n1 | \u{fffd}\u{fffd}ab\n  |   ^^"
        );
        assert!(!rendered.contains(['\x1b', '\x07']));
    }

    // The path, both labels and help show controls as escapes.
    #[test]
    fn controls_in_paths_labels_and_help() {
        let mut sources = SourceMap::new();
        let file = sources.add("bad\r.ui", "ab");
        let rendered = Diagnostic::error(Span::new(file, 0, 1), "bad")
            .with_label("here\u{202e}")
            .with_secondary(Span::new(file, 1, 2), "there\x07")
            .with_help("try\u{202e}")
            .render(&sources);

        assert_eq!(
            rendered,
            concat!(
                "bad\\r.ui:1:1: error: bad\n1 | ab\n  | ^ here\\u{202e}\n",
                "  ::: bad\\r.ui:1:2\n1 | ab\n  |  - there\\u{7}\nhelp: try\\u{202e}"
            )
        );
    }

    // A tab stays in the borrowed line and the underline even beside a replaced character.
    #[test]
    fn tabs_keep_their_columns() {
        assert!(matches!(window("\ta", 1, 2).0, Cow::Borrowed(_)));
        let (sources, file) = login("\t\x07a");
        let rendered = Diagnostic::error(Span::new(file, 2, 3), "a\tb").render(&sources);

        assert_eq!(
            rendered,
            "views/login.ui:1:3: error: a\tb\n1 | \t\u{fffd}a\n  | \t ^"
        );
    }

    // A replacement in a clipped line leaves the marked range and both ellipses in place.
    #[test]
    fn controls_in_long_lines() {
        let text = format!("{}\x1b{}", "a".repeat(150), "b".repeat(150));
        let (shown, marked) = window(&text, 150, 151);

        assert_eq!(shown.chars().count(), 240);
        assert_eq!(marked, 119..120);
        assert_eq!(shown.chars().nth(marked.start), Some('\u{fffd}'));
        assert!(shown.starts_with('…') && shown.ends_with('…'));
    }

    // A diagnostic with a primary label, a secondary label on another line and help text.
    #[test]
    fn renders_labels_and_help() {
        let text = "<StackPanel>\n  <TextBox name=\"email\"/>\n  <TextBox name=\"email\"/>\n</StackPanel>\n";
        let (sources, file) = login(text);
        let first = text.find("name=").expect("first name");
        let second = text.rfind("name=").expect("second name");
        let length = "name=\"email\"".len();

        let rendered = Diagnostic::error(
            Span::new(file, second, second + length),
            "duplicate name 'email'",
        )
        .with_label("duplicate")
        .with_secondary(Span::new(file, first, first + length), "first defined here")
        .with_help("rename one of the two elements")
        .render(&sources);

        insta::assert_snapshot!(rendered);
    }
}
