use artic_diagnostics::{Diagnostic, SourceMap, Span};

/// Returns the source or marker text after the line number column.
fn displayed_line(line: &str) -> &str {
    line.split_once(" | ").expect("a source or marker line").1
}

// An ellipsis replaces the last column only when the line exceeds 240 characters.
#[test]
fn a_line_of_240_characters_is_shown_whole_and_241_is_cut() {
    for width in [240, 241] {
        let text = "a".repeat(width);
        let mut sources = SourceMap::new();
        let file = sources.add("view.ui", text.clone());
        let rendered = Diagnostic::error(Span::new(file, 0, width), "value").render(&sources);
        let lines: Vec<_> = rendered.lines().collect();
        let shown = displayed_line(lines[1]);
        let marks = displayed_line(lines[2]);
        assert_eq!(shown.chars().count(), 240);
        if width == 240 {
            assert_eq!(shown, text);
            assert_eq!(marks, "^".repeat(240));
        } else {
            assert!(shown.ends_with('…'));
            assert_eq!(marks, "^".repeat(239));
        }
    }
}

// A clipped line keeps the carets under the same characters after a tab and Unicode text.
#[test]
fn a_middle_window_keeps_unicode_tabs_and_marks_aligned() {
    let text = format!("{}\téX{}", "à".repeat(149), "ù".repeat(149));
    let start = text.find('é').unwrap();
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", text);
    let rendered =
        Diagnostic::error(Span::new(file, start, start + "éX".len()), "value").render(&sources);
    let lines: Vec<_> = rendered.lines().collect();
    let shown = displayed_line(lines[1]);
    assert!(shown.starts_with('…') && shown.ends_with('…'));
    assert!(shown.chars().count() <= 240);
    let before = shown.split_once('é').unwrap().0;
    let indent: String = before
        .chars()
        .map(|ch| if ch == '\t' { '\t' } else { ' ' })
        .collect();
    assert_eq!(displayed_line(lines[2]), format!("{indent}^^"));
}

// Labels far apart on one line each show the text and marks at their own location.
#[test]
fn a_secondary_label_gets_its_own_window_on_the_same_line() {
    let text = format!("ONE{}TWO", "x".repeat(244));
    let start = text.find("TWO").unwrap();
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", text);
    let rendered = Diagnostic::error(Span::new(file, start, start + 3), "repeated")
        .with_secondary(Span::new(file, 0, 3), "first")
        .render(&sources);
    let lines: Vec<_> = rendered.lines().collect();
    let primary = displayed_line(lines[1]);
    let secondary = displayed_line(lines[4]);
    assert!(primary.starts_with('…') && primary.ends_with("TWO"));
    assert!(secondary.starts_with("ONE") && secondary.ends_with('…'));
    assert_eq!(displayed_line(lines[2]).trim_start(), "^^^");
    assert_eq!(displayed_line(lines[5]), "--- first");
}

// The headline keeps the position, severity and message without the labels, source lines or help.
#[test]
fn headline_matches_the_first_rendered_line() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", "first\nsecond");
    let diagnostic = Diagnostic::error(Span::new(file, 6, 12), "duplicate name")
        .with_label("duplicate")
        .with_secondary(Span::new(file, 0, 5), "first use")
        .with_help("choose another name");

    let headline = diagnostic.headline(&sources);

    assert_eq!(headline, "view.ui:2:1: error: duplicate name");
    assert_eq!(
        diagnostic.render(&sources).lines().next(),
        Some(headline.as_str())
    );
}

// Both the headline and the full rendering escape line breaks in the message.
#[test]
fn multiline_message_stays_on_one_display_line() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", "x");
    let diagnostic = Diagnostic::error(Span::new(file, 0, 1), "first\r\nsecond");

    let headline = r"view.ui:1:1: error: first\r\nsecond";
    assert_eq!(diagnostic.headline(&sources), headline);
    assert_eq!(
        diagnostic.render(&sources),
        format!("{headline}\n1 | x\n  | ^")
    );
}
