use artic_diagnostics::{Severity, SourceMap, Span};
use artic_xaml::{Limits, parse, parse_with};
use std::time::{Duration, Instant};

/// Pads a root with a trailing comment to reach `size` bytes.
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
    assert_eq!(limits.max_depth(), 64);
    assert_eq!(limits.max_elements(), 4_096);
    assert_eq!(limits.max_attributes(), 256);
    assert_eq!(limits.max_markup_depth(), 32);
    assert_eq!(limits.max_errors(), 100);
    assert_eq!(limits.max_namespace_len(), 256);
}

// Each input limit rejects this view at zero and accepts it at the exact count and usize::MAX.
#[test]
fn zero_and_unlimited_limits() {
    type Setter = fn(Limits, usize) -> Limits;
    let source = r#"<R xmlns="urn:ui" A="{X}"/>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let defaults = Limits::default();
    let cases: [(Setter, usize, &str); 6] = [
        (
            Limits::with_max_size,
            source.len(),
            "the file is more than the limit of 0 bytes",
        ),
        (
            Limits::with_max_depth,
            1,
            "elements are nested more than 0 deep",
        ),
        (
            Limits::with_max_elements,
            1,
            "this file has more than 0 elements",
        ),
        (
            Limits::with_max_attributes,
            2,
            "this element has more than 0 attributes",
        ),
        (
            Limits::with_max_markup_depth,
            1,
            "markup extensions are nested more than 0 deep",
        ),
        (
            Limits::with_max_namespace_len,
            6,
            "this namespace is 6 bytes, more than the limit of 0",
        ),
    ];
    for (set, count, message) in cases {
        let errors = parse_with(&sources, file, &set(defaults, 0)).expect_err(message);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors.iter().next().unwrap().message, message);
        for limit in [count, usize::MAX] {
            parse_with(&sources, file, &set(defaults, limit)).expect("within the limit");
        }
    }

    let bare = sources.add("bare.xaml", "<R/>");
    let errors = parse_with(&sources, bare, &defaults.with_max_attributes(0))
        .expect_err("the name still needs a namespace");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "no default namespace is declared"
    );
    let plain = sources.add("plain.xaml", r#"<R xmlns="urn:ui" A="text"/>"#);
    parse_with(&sources, plain, &defaults.with_max_markup_depth(0)).expect("no extensions");
}

// The shared size error uses the chosen limit and the caller's span.
#[test]
fn size_error_keeps_the_span_and_explains_the_limit() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", "<LongRoot/>");
    let span = Span::new(file, 1, 9);
    let error = artic_xaml::size_error(&Limits::default().with_max_size(10), span);
    assert_eq!(error.span, span);
    assert_eq!(error.message, "the file is more than the limit of 10 bytes");
    assert_eq!(
        error.help.as_deref(),
        Some("a caller that trusts the file raises `Limits::max_size`")
    );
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
        "the file is more than the limit of 1048576 bytes"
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
        "the file is more than the limit of 10 bytes"
    );
}

/// Checks the message and source text of each error in order.
fn assert_capped_errors(source: &str, limits: Limits, expected: &[(&str, &str)]) {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let errors = parse_with(&sources, file, &limits).expect_err("invalid input");
    let entries: Vec<_> = errors
        .iter()
        .map(|error| {
            assert_eq!(error.severity, Severity::Error);
            (
                error.message.as_str(),
                &source[error.span.start..error.span.end],
            )
        })
        .collect();
    assert_eq!(entries, expected);
}

// The parser keeps the first two errors and places its summary at the second.
#[test]
fn parsing_stops_after_max_errors() {
    let source =
        r#"<R xmlns="urn:ui"><A xml:space="one"/><B xml:space="two"/><C xml:space="three"/></R>"#;

    assert_capped_errors(
        source,
        Limits::default().with_max_errors(2),
        &[
            ("`xml:space` must be `default` or `preserve`", "one"),
            ("`xml:space` must be `default` or `preserve`", "two"),
            ("too many errors; parsing stopped after 2", "two"),
        ],
    );
}

// At zero the recoverable stop ends the parse before it can notice the unclosed root.
#[test]
fn a_zero_cap_stops_before_a_later_fatal_error() {
    assert_capped_errors(
        r#"<R xmlns="urn:ui" xml:space="bad">"#,
        Limits::default().with_max_errors(0),
        &[("too many errors; parsing stopped after 0", "bad")],
    );
}

// A one-error cap keeps the first undeclared prefix and a summary.
#[test]
fn with_max_errors_sets_the_cap() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        r#"<R xmlns="urn:ui" a:One="1" b:Two="2" c:Three="3"/>"#,
    );
    let errors = parse_with(&sources, file, &Limits::default().with_max_errors(1))
        .expect_err("undeclared prefixes");
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "prefix `a` is not declared",
            "too many errors; parsing stopped after 1",
        ]
    );
}

// A zero cap accepts a valid view and preserves the location of a failure.
#[test]
fn a_zero_error_limit_reports_only_the_first_error_location() {
    let mut sources = SourceMap::new();
    let valid = sources.add("valid.xaml", r#"<R xmlns="urn:ui"/>"#);
    let source = r#"<R xmlns="urn:ui" xml:space="bad"/>"#;
    let invalid = sources.add("invalid.xaml", source);
    let limits = Limits::default().with_max_errors(0);
    parse_with(&sources, valid, &limits).expect("no errors");
    let errors = parse_with(&sources, invalid, &limits).expect_err("invalid whitespace mode");
    let messages: Vec<_> = errors
        .iter()
        .map(|error| {
            (
                error.message.as_str(),
                &source[error.span.start..error.span.end],
            )
        })
        .collect();
    assert_eq!(
        messages,
        [("too many errors; parsing stopped after 0", "bad")]
    );

    let empty = sources.add("empty.xaml", "");
    let errors = parse_with(&sources, empty, &limits).expect_err("missing root");
    let messages: Vec<_> = errors
        .iter()
        .map(|error| (error.message.as_str(), error.span))
        .collect();
    assert_eq!(
        messages,
        [("expected one root element", Span::new(empty, 0, 0))]
    );
}

// The namespace limit reports the original value span and decoded length before binding it.
#[test]
fn a_namespace_over_the_limit_is_refused() {
    let value = "a".repeat(17);
    let source = format!(r#"<R xmlns="{value}"/>"#);
    let start = source.find(&value).unwrap();
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let errors = parse_with(
        &sources,
        file,
        &Limits::default().with_max_namespace_len(16),
    )
    .expect_err("seventeen bytes");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.span, Span::new(file, start, start + value.len()));
    assert_eq!(
        error.message,
        "this namespace is 17 bytes, more than the limit of 16"
    );
    assert_eq!(
        error.help.as_deref(),
        Some("a caller that trusts the file raises `Limits::max_namespace_len`")
    );
}

/// Parses `declaration` with a namespace limit of `size` bytes.
fn namespace_at_limit(
    declaration: &str,
    size: usize,
) -> Result<(), artic_diagnostics::Diagnostics> {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", declaration);
    parse_with(
        &sources,
        file,
        &Limits::default().with_max_namespace_len(size),
    )
    .map(|_| ())
}

// The last byte permitted by a configured limit is usable.
#[test]
fn a_namespace_at_the_limit_parses() {
    namespace_at_limit(r#"<R xmlns="abcdefghijklmnop"/>"#, 16).expect("sixteen bytes");
}

// Character references count the length of their decoded value.
#[test]
fn a_character_reference_counts_one_byte() {
    namespace_at_limit(r#"<R xmlns="abcdefghijklmno&#97;"/>"#, 16).expect("sixteen decoded bytes");
}

// Prefix declarations observe the same byte boundary as the default declaration.
#[test]
fn the_default_and_a_prefixed_namespace_count_the_same() {
    for (tag, attribute) in [("R", "xmlns"), ("p:R", "xmlns:p")] {
        let xml = format!(r#"<{tag} {attribute}="abcdefghijklmnoé"/>"#);
        let errors = namespace_at_limit(&xml, 16).expect_err("seventeen UTF-8 bytes");
        assert_eq!(
            errors.iter().next().unwrap().message,
            "this namespace is 17 bytes, more than the limit of 16"
        );
    }
}

// The full using declaration and a vocabulary URI are both measured before classification.
#[test]
fn using_and_uri_count_the_same() {
    for uri in ["using:module_name", "urn:thirteenchars"] {
        let xml = format!(r#"<R xmlns="{uri}"/>"#);
        let errors = namespace_at_limit(&xml, 16).expect_err("seventeen bytes");
        assert_eq!(
            errors.iter().next().unwrap().message,
            "this namespace is 17 bytes, more than the limit of 16"
        );
    }
}

// A caller can raise the namespace limit for a trusted vocabulary.
#[test]
fn with_max_namespace_len_sets_the_limit() {
    assert_eq!(
        Limits::default()
            .with_max_namespace_len(17)
            .max_namespace_len(),
        17
    );
    namespace_at_limit(r#"<R xmlns="abcdefghijklmnopq"/>"#, 17).expect("the raised limit");
}

/// Builds a document `depth` levels deep with a root, nested panels and a leaf.
fn nested_elements(depth: usize) -> String {
    let mut source = String::from(r#"<Root xmlns="urn:ui">"#);
    for _ in 2..depth {
        source.push_str("<Panel>");
    }
    source.push_str("<Leaf/>");
    for _ in 2..depth {
        source.push_str("</Panel>");
    }
    source.push_str("</Root>");
    source
}

// The first element past the default depth is reported at its tag name.
#[test]
fn elements_nested_past_the_limit_are_refused() {
    let mut sources = SourceMap::new();
    let max = Limits::default().max_depth();
    let source = nested_elements(max + 1);
    let start = source.find("<Leaf/>").unwrap() + 1;
    let file = sources.add("view.xaml", source);
    let errors = parse(&sources, file)
        .map(|_| ())
        .expect_err("nesting past the limit");
    let error = errors.iter().next().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(error.span, Span::new(file, start, start + "Leaf".len()));
    assert_eq!(
        error.message,
        format!("elements are nested more than {max} deep")
    );
}

// The element at the default depth is accepted.
#[test]
fn elements_at_the_depth_limit_parse() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", nested_elements(Limits::default().max_depth()));
    parse(&sources, file).expect("exactly the depth limit");
}

// A property element uses a level while it is open.
#[test]
fn property_elements_count_as_levels() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        r#"<Root xmlns="urn:ui"><Root.Value><Leaf/></Root.Value></Root>"#,
    );
    let errors = parse_with(&sources, file, &Limits::default().with_max_depth(2))
        .expect_err("the property element occupies the second level");
    assert_eq!(
        errors.iter().next().unwrap().message,
        "elements are nested more than 2 deep"
    );
}

// A property element counts even after it closes, and the first excess name gets the error.
#[test]
fn the_element_limit_counts_property_elements_and_siblings() {
    let limits = Limits::default().with_max_elements(4);
    let max = limits.max_elements();
    assert_eq!(max, 4);
    let mut sources = SourceMap::new();
    let body = r#"<R xmlns="urn:ui"><R.Value><Leaf/></R.Value><A/>"#;
    let at = sources.add("at.xaml", format!("{body}</R>"));
    parse_with(&sources, at, &limits).expect("four elements");
    let over = sources.add("over.xaml", format!("{body}<Extra/></R>"));
    let errors = parse_with(&sources, over, &limits).expect_err("five elements");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.span, Span::new(over, body.len() + 1, body.len() + 6));
    assert_eq!(
        error.message,
        format!("this file has more than {max} elements")
    );
    assert_eq!(
        error.help.as_deref(),
        Some("a caller that trusts the file raises `Limits::max_elements`")
    );
}

// The element limit stops a property tag before its attributes or later content are checked.
#[test]
fn the_element_limit_fires_before_later_errors() {
    let mut sources = SourceMap::new();
    let source = r#"<R xmlns="urn:ui"><A/><R.Value Bad="1"/><Unknown:Child/></R>"#;
    let file = sources.add("view.xaml", source);
    let limits = Limits::default().with_max_elements(2);
    let errors = parse_with(&sources, file, &limits).expect_err("property past the limit");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.message, "this file has more than 2 elements");
    assert_eq!(&source[error.span.start..error.span.end], "R.Value");
}

// A caller can choose a smaller depth and still use every allowed level.
#[test]
fn with_max_depth_sets_the_limit() {
    let limits = Limits::default().with_max_depth(8);
    let mut sources = SourceMap::new();
    let at = sources.add("at.xaml", nested_elements(8));
    let over = sources.add("over.xaml", nested_elements(9));
    parse_with(&sources, at, &limits).expect("eight levels");
    let errors = parse_with(&sources, over, &limits).expect_err("nine levels");
    assert_eq!(
        errors.iter().next().unwrap().message,
        "elements are nested more than 8 deep"
    );
}

/// Builds a root with `count` attributes, including the namespace declaration.
fn element_with_attributes(count: usize) -> String {
    use std::fmt::Write;
    let mut source = String::from(r#"<p:Root xmlns:p="urn:ui""#);
    for i in 1..count {
        write!(source, " Prop{i}=\"value\"").unwrap();
    }
    source.push_str("/>");
    source
}

// A prefixed element over the default limit gets one error at its qualified name.
#[test]
fn attributes_past_the_limit_are_refused() {
    let mut sources = SourceMap::new();
    let file = sources.add("over.xaml", element_with_attributes(257));
    let errors = parse(&sources, file)
        .map(|_| ())
        .expect_err("257 attributes");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.span, Span::new(file, 1, 7));
    assert_eq!(error.message, "this element has more than 256 attributes");
}

// The namespace declaration and all regular attributes fit at the exact limit.
#[test]
fn attributes_at_the_limit_parse() {
    let mut sources = SourceMap::new();
    let file = sources.add("at.xaml", element_with_attributes(256));
    parse(&sources, file).expect("256 attributes");
}

// The configured limit counts namespace declarations along with property values.
#[test]
fn with_max_attributes_sets_the_limit() {
    let mut sources = SourceMap::new();
    let at = sources.add("at.xaml", element_with_attributes(4));
    let over = sources.add("over.xaml", element_with_attributes(5));
    let limits = Limits::default().with_max_attributes(4);
    parse_with(&sources, at, &limits).expect("four attributes");
    let errors = parse_with(&sources, over, &limits).expect_err("five attributes");
    assert_eq!(
        errors.iter().next().unwrap().message,
        "this element has more than 4 attributes"
    );
}

// A rejected nested extension leaves later attribute diagnostics intact.
#[test]
fn with_max_markup_depth_sets_the_limit() {
    let limits = Limits::default().with_max_markup_depth(4);
    let mut sources = SourceMap::new();
    let at = sources.add("at.xaml", r#"<R xmlns="urn:ui" A="{A {B {C {D}}}}"/>"#);
    let over = sources.add(
        "over.xaml",
        r#"<R xmlns="urn:ui" A="{A {B {C {D {E}}}}}" B="&unknown;"/>"#,
    );
    parse_with(&sources, at, &limits).expect("four extensions");
    let errors = parse_with(&sources, over, &limits).expect_err("five extensions");
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0], "markup extensions are nested more than 4 deep");
    assert!(messages[1].starts_with("unknown entity"));
}

// A duplicate deeper in a refused extension produces only the nesting diagnostic.
#[test]
fn the_markup_depth_limit_fires_before_later_errors() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        r#"<R xmlns="urn:ui" A="{A {B {C {D {E {F {G M=1, M=2}}}}}}}"/>"#,
    );
    let limits = Limits::default().with_max_markup_depth(4);
    let errors = parse_with(&sources, file, &limits).expect_err("too many nested extensions");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "markup extensions are nested more than 4 deep"
    );
}

// The size check precedes tokenizing even when the file contains an unknown entity.
#[test]
fn the_size_limit_fires_before_tokenizing() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", "<a>&q;</a> ");
    let errors = parse_with(&sources, file, &Limits::default().with_max_size(10))
        .expect_err("eleven-byte input");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "the file is more than the limit of 10 bytes"
    );
}

// An invalid property below the first refused element never reaches the parser.
#[test]
fn the_depth_limit_fires_before_later_errors() {
    let source = format!(
        r#"<R xmlns="urn:ui">{}<Panel xml:space="bad"><Leaf/></Panel>{}</R>"#,
        "<Panel>".repeat(9),
        "</Panel>".repeat(9)
    );
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let errors = parse_with(&sources, file, &Limits::default().with_max_depth(8))
        .expect_err("more than eight levels");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "elements are nested more than 8 deep"
    );
}

// Only the limit is reported when a later attribute would repeat the first.
#[test]
fn the_attribute_limit_fires_before_later_errors() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        r#"<R A="1" xmlns="urn:ui" B="2" C="3" D="4" A="5"/>"#,
    );
    let errors = parse_with(&sources, file, &Limits::default().with_max_attributes(4))
        .expect_err("more than four attributes");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "this element has more than 4 attributes"
    );
}

/// Returns the messages and spans after checking that the parser refuses the file in time.
fn refused_in_time(source: String) -> Vec<(String, Span)> {
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let mut sources = SourceMap::new();
            let file = sources.add("view.xaml", source);
            let started = Instant::now();
            let result = parse(&sources, file).map(|_| ());
            let elapsed = started.elapsed();
            assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
            let errors = result.expect_err("a limit refuses the file");
            errors
                .iter()
                .map(|error| (error.message.clone(), error.span))
                .collect()
        })
        .unwrap();
    handle.join().unwrap()
}

// A file of 100,000 nested elements is refused at the 65th level within two seconds.
#[test]
fn a_hundred_thousand_nested_elements_are_refused_in_time() {
    let source = format!(
        r#"<A xmlns="urn:ui">{}{}</A>"#,
        "<A>".repeat(99_999),
        "</A>".repeat(99_999)
    );
    let (start, _) = source.match_indices("<A").nth(64).unwrap();
    let errors = refused_in_time(source);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, "elements are nested more than 64 deep");
    assert_eq!((errors[0].1.start, errors[0].1.end), (start + 1, start + 2));
}

// A file of 100,000 attributes on one element is refused at the 257th within two seconds.
#[test]
fn a_hundred_thousand_attributes_are_refused_in_time() {
    use std::fmt::Write;
    let name = "ElementWithAllAttrs";
    let mut source = format!(r#"<{name} xmlns="urn:ui""#);
    for i in 0..100_000 {
        write!(source, r#" a{i}="""#).unwrap();
    }
    source.push_str("/>");
    assert_eq!(source.len(), 988_927);
    let errors = refused_in_time(source);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, "this element has more than 256 attributes");
    assert_eq!((errors[0].1.start, errors[0].1.end), (1, 1 + name.len()));
}

// A file within the size limit but over the element limit is refused within two seconds.
#[test]
fn a_file_of_siblings_at_the_size_limit_is_refused_in_time() {
    let (head, tail, child) = (r#"<A xmlns="urn:ui">"#, "</A>", "<A/>");
    let limits = Limits::default();
    let count = (limits.max_size() - head.len() - tail.len()) / child.len();
    let source = format!("{head}{}{tail}", child.repeat(count));
    let start = head.len() + (limits.max_elements() - 1) * child.len() + 1;

    let errors = refused_in_time(source);

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, "this file has more than 4096 elements");
    assert_eq!((errors[0].1.start, errors[0].1.end), (start, start + 1));
}

// An exact number of recoverable errors fits without a truncation summary.
#[test]
fn exact_error_cap_keeps_every_error() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", r#"<R xmlns="u" xml:space="bad"/>"#);
    let errors = parse_with(&sources, file, &Limits::default().with_max_errors(1)).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "`xml:space` must be `default` or `preserve`"
    );
}

// A later error on the same tag cannot replace a summary or add a second one.
#[test]
fn the_first_error_location_survives_other_errors_on_the_same_tag() {
    let source = r#"<R xmlns:xml="u"/>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let errors = parse_with(&sources, file, &Limits::default().with_max_errors(0)).unwrap_err();
    assert_eq!(errors.len(), 1);
    let summary = errors.iter().next().unwrap();
    assert_eq!(summary.message, "too many errors; parsing stopped after 0");
    assert_eq!(
        &source[summary.span.start..summary.span.end],
        r#"xmlns:xml="u""#
    );
}

// A depth failure displaces the only kept error and follows its summary.
#[test]
fn fatal_limit_at_error_cap_is_preserved() {
    assert_capped_errors(
        r#"<R xmlns="u" xml:space="bad"><S/></R>"#,
        Limits::default().with_max_errors(1).with_max_depth(1),
        &[
            ("at least 1 more problem not shown", "bad"),
            ("elements are nested more than 1 deep", "S"),
        ],
    );
}

// At a full cap the summary points to the first error displaced by the unclosed root.
#[test]
fn a_fatal_stop_accounts_for_the_displaced_error() {
    assert_capped_errors(
        r#"<R xmlns="urn:ui"><A xml:space="one"/><B xml:space="two"/>"#,
        Limits::default().with_max_errors(2),
        &[
            ("`xml:space` must be `default` or `preserve`", "one"),
            ("at least 1 more problem not shown", "two"),
            ("`<R>` is never closed", ""),
        ],
    );
}

// Malformed XML that stops parsing at the exact cap gets its own diagnostic.
#[test]
fn fatal_xml_at_error_cap_has_no_summary() {
    assert_capped_errors(
        r#"<R xmlns="u"></Mismatch>"#,
        Limits::default().with_max_errors(1),
        &[("expected `</R>`, found `</Mismatch>`", "</Mismatch>")],
    );
}

// A single extension stops after it exhausts the error budget already spent on earlier nodes.
#[test]
fn markup_uses_remaining_error_budget() {
    let mut sources = SourceMap::new();
    let source = r#"<R xmlns="u" xml:space="bad" X="{M A=1,A=2,A=3,A=4}"/>"#;
    let file = sources.add("view.xaml", source);
    let errors = parse_with(&sources, file, &Limits::default().with_max_errors(2)).unwrap_err();
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`xml:space` must be `default` or `preserve`",
            "this member is set twice on the same element",
            "too many errors; parsing stopped after 2"
        ]
    );
}
