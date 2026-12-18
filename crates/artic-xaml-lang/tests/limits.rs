use artic_diagnostics::SourceMap;
use artic_registry::Registry;
use artic_view::Language;
use artic_xaml::Limits;
use artic_xaml_lang::Xaml;

// A view accepted at the default depth fails at the depth the caller sets.
#[test]
fn the_language_reads_with_its_callers_limits() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        r#"<Border xmlns="https://artic.rs/ui"><Border><Border><Border/></Border></Border></Border>"#,
    );
    let registry = Registry::from_link_time().expect("no duplicate types");
    let xaml = Xaml::new(artic::xaml::namespaces());
    let (document, diagnostics) = xaml.read(&sources, file, &registry);
    assert!(document.is_some());
    assert!(diagnostics.is_empty());

    let limited = xaml.with_limits(Limits::default().with_max_depth(3));
    let (document, diagnostics) = limited.read(&sources, file, &registry);
    assert!(document.is_none());
    let messages: Vec<_> = diagnostics
        .iter()
        .map(|error| error.message.as_str())
        .collect();
    assert_eq!(messages, ["elements are nested more than 3 deep"]);
}
