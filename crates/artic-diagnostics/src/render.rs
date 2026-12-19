use crate::control::escaped;
use crate::{Diagnostic, Diagnostics, SourceMap, Span, is_display_control};
use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;

impl Diagnostic {
    /// Renders the diagnostic as plain text, with positions and source lines from `sources`.
    ///
    /// The first line is `path:line:col: severity: message`, the format build output and editors
    /// recognize. Then come the source line with the main place underlined by `^`, each secondary
    /// place underlined by `-` after a `:::` line naming its position, and the help text. A span
    /// that covers no bytes gets one `^`, and a span over several lines is underlined to the end of
    /// its first line. Lines over 240 characters show a window around each label.
    /// Control characters and bidirectional controls except tabs appear as escapes in messages,
    /// labels, help and paths and as U+FFFD in source lines.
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
        let mut output = String::new();
        let _ = write!(
            output,
            "{}: {}: {}",
            position(sources, self.span),
            self.severity,
            escaped(&self.message)
        );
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
            let _ = write!(output, "\nhelp: {}", escaped(help));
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
        escaped(&file.path().to_string_lossy()),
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
    let start = file.line_col(span.start);
    let end = file.line_col(span.end);
    let text = file.line_text(start.line);
    let end_column = if end.line == start.line {
        end.column - 1
    } else {
        usize::MAX
    };
    let (shown, marked) = window(text, start.column - 1, end_column);
    let indent: String = shown
        .chars()
        .take(marked.start)
        .map(|character| if character == '\t' { '\t' } else { ' ' })
        .collect();
    let marks = mark.to_string().repeat(marked.len().max(1));
    let _ = write!(output, "\n{:>width$} | {shown}", start.line);
    let _ = write!(output, "\n{:>width$} | {indent}{marks}", "");
    if let Some(label) = label {
        let _ = write!(output, " {}", escaped(label));
    }
}

/// Keeps one source column per character, even when it cannot be shown directly.
fn source_character(character: char) -> char {
    if is_display_control(character) {
        char::REPLACEMENT_CHARACTER
    } else {
        character
    }
}

/// Returns a line window and the range to underline within it, in characters.
fn window(text: &str, start: usize, end: usize) -> (Cow<'_, str>, Range<usize>) {
    const WIDTH: usize = 240;
    let len = text.chars().count();
    let start = start.min(len);
    let end = end.clamp(start, len);
    if len <= WIDTH {
        let shown = if text.contains(is_display_control) {
            Cow::Owned(text.chars().map(source_character).collect())
        } else {
            Cow::Borrowed(text)
        };
        return (shown, start..end);
    }

    let marked_len = (end - start).clamp(1, WIDTH - 2);
    let context = (WIDTH - 2 - marked_len) / 2;
    let first = start.saturating_sub(context).min(len - (WIDTH - 1));
    let leading = usize::from(first > 0);
    let trailing = len - first > WIDTH - leading;
    let count = WIDTH - leading - usize::from(trailing);

    let mut shown = String::new();
    if first > 0 {
        shown.push('…');
    }
    shown.extend(text.chars().skip(first).take(count).map(source_character));
    if trailing {
        shown.push('…');
    }
    let marked = (start - first + leading)..((end - first).min(count) + leading);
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
        let (shown, marked) = window(&text, 200, 204);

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

    // Underlines line up under text that has tabs and multi-byte characters before them.
    #[test]
    fn underline_aligns_after_tabs_and_wide_characters() {
        let (sources, file) = login("\t<A é=\"1\" b=\"2\"/>");
        let start = "\t<A é=\"1\" ".len();

        let rendered = Diagnostic::error(Span::new(file, start, start + 1), "x").render(&sources);

        assert_eq!(rendered.lines().nth(2), Some("  | \t         ^"));
    }

    // Tabs stay in diagnostics, and both bidirectional ranges stop at their boundaries.
    #[test]
    fn display_control_boundaries() {
        for character in ['\x1b', '\x7f', '\u{85}'] {
            assert!(is_display_control(character));
        }
        assert!(!is_display_control('\t'));
        for (before, after) in [('\u{2029}', '\u{202f}'), ('\u{2065}', '\u{206a}')] {
            assert!(!is_display_control(before));
            assert!(!is_display_control(after));
            assert!((before..after).skip(1).all(is_display_control));
        }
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
