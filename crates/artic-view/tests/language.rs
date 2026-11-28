//! A language seen through the `Language` trait.

use artic_diagnostics::SourceMap;
use artic_registry::Registry;
use artic_view::Language;
use artic_view::testing::Unreadable;

// A language can be picked at run time as a `&dyn Language`, as the CLI will by extension, and a
// file it can't read gives no document and at least one diagnostic.
#[test]
fn language_works_as_a_trait_object() {
  let mut sources = SourceMap::new();
  let file = sources.add("view.view", "");
  let registry = Registry::from_types(&[]).expect("no types, no duplicates");
  let language: &dyn Language = &Unreadable;

  let (document, diagnostics) = language.read(&sources, file, &registry);

  assert!(document.is_none());
  assert_eq!(diagnostics.len(), 1);
  assert_eq!(language.extension(), "view");
  assert_eq!(language.crates(), ["test_ui"]);
}
