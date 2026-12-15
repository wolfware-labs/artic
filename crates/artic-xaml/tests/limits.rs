use artic_diagnostics::{SourceMap, Span};
use artic_xaml::{Limits, parse, parse_with};

fn padded_root(size: usize) -> String {
    let root = r#"<Root xmlns="urn:ui"/>"#;
    let padding = " ".repeat(size - root.len() - "<!---->".len());
    format!("{root}<!--{padding}-->")
}

// Public limits have the defaults used by the parser.
#[test]
fn defaults_are_documented_values() {
    let limits = Limits::default();
    assert_eq!(limits.max_size(), 1_048_576);
    assert_eq!(limits.max_depth(), 256);
    assert_eq!(limits.max_attributes(), 256);
    assert_eq!(limits.max_markup_depth(), 32);
    assert_eq!(limits.max_errors(), 100);
}

// One byte over the default size returns one diagnostic at the start of the file.
#[test]
fn a_file_over_the_size_limit_is_refused() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", padded_root(1_048_577));
    let errors = parse(&sources, file).expect_err("one byte over the limit");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.span, Span::new(file, 0, 0));
    assert_eq!(
        error.message,
        "the file is 1048577 bytes, more than the limit of 1048576"
    );
    assert_eq!(
        error.help.as_deref(),
        Some("a caller that trusts the file raises `Limits::max_size`")
    );
}

// The last byte allowed by the default size can belong to a trailing comment.
#[test]
fn a_file_at_the_size_limit_parses() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", padded_root(1_048_576));
    parse(&sources, file).expect("exactly the size limit");
}

// A caller can choose a smaller limit, measured in bytes.
#[test]
fn with_max_size_sets_the_limit() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", "<LongRoot/>");
    let errors = parse_with(&sources, file, &Limits::default().with_max_size(10))
        .expect_err("eleven-byte root");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "the file is 11 bytes, more than the limit of 10"
    );
}
