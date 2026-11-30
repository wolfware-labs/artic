// `artic::xaml::Loader` builds XAML views into a tree at run time, as the compiled path builds
// them, and reports their problems in the compiler's words.

#![cfg(feature = "xaml-runtime")]

use artic::controls::{Bold, Border, Run, StackPanel, TextBlock, TextElement};
use artic::core::Object;
use artic::core::tree::{NodeId, TreeKind, UiTree};
use artic::layout::geometry::{CornerRadius, Thickness};
use artic::view::{Diagnostics, SourceMap};
use artic::xaml::{Loader, NamespaceMap, namespaces};
use pretty_assertions::assert_eq;
use std::path::Path;

/// The compiler's view fixtures, which the loader builds too.
const VIEWS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../artic-xaml-lang/tests/fixtures");

/// The parser's corpus, every file of which the loader reads without a panic.
const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../artic-xaml/tests/fixtures");

/// A loader over artic's namespaces.
fn loader() -> Loader {
  Loader::new(namespaces()).expect("no duplicate types")
}

/// Loads `text` as the file `name` into `tree`, with the source map it renders against.
fn load_text(tree: &mut UiTree, name: &str, text: &str) -> (Result<NodeId, Diagnostics>, SourceMap) {
  let mut sources = SourceMap::new();
  let file = sources.add(name, text);
  (loader().load(tree, &sources, file), sources)
}

/// Loads the view fixture `name` into `tree`.
fn load_view(tree: &mut UiTree, name: &str) -> (Result<NodeId, Diagnostics>, SourceMap) {
  let text = std::fs::read_to_string(Path::new(VIEWS).join(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
  load_text(tree, name, &text)
}

/// The view fixture `name`, which loads, built into `tree`.
fn loaded(tree: &mut UiTree, name: &str) -> NodeId {
  let (result, sources) = load_view(tree, name);
  result.unwrap_or_else(|diagnostics| panic!("{name} loads:\n{}", diagnostics.render(&sources)))
}

/// The logical children of `node`.
fn children(tree: &UiTree, node: NodeId) -> Vec<NodeId> {
  tree.children(TreeKind::Logical, node).collect()
}

/// The node `id` as a `T`.
fn node<T: Object>(tree: &UiTree, id: NodeId) -> &T {
  tree.get_as::<T>(id).expect("a node of the expected type")
}

// A loader reads the URIs of the map it was given and no others, and one loader serves a failed
// load and then a good one, each leaving the nodes already in the tree.
#[test]
fn loader_reads_its_own_namespaces() {
  let mut map = NamespaceMap::new();
  map.alias("urn:app", &["artic_controls"]);
  let loader = Loader::new(map).expect("no duplicate types");
  let mut sources = SourceMap::new();
  let refused = sources.add("refused.xaml", r#"<Border xmlns="https://artic.rs/ui"/>"#);
  let aliased = sources.add("aliased.xaml", r#"<Border xmlns="urn:app"/>"#);
  let mut tree = UiTree::new();
  let earlier = tree.alloc(Box::new(Border::default()));

  let diagnostics = loader
    .load(&mut tree, &sources, refused)
    .expect_err("the map names no artic URI");
  let root = loader.load(&mut tree, &sources, aliased).expect("the map's own URI");

  let messages: Vec<&str> = diagnostics.iter().map(|diagnostic| diagnostic.message.as_str()).collect();
  assert_eq!(messages, ["no namespace `https://artic.rs/ui`"]);
  assert!(tree.get_as::<Border>(root).is_some());
  assert!(tree.contains(earlier));
  assert_eq!(tree.len(), 2);
}

// A card loads with its padding, corner radius and text, the text a child of the border.
#[test]
fn border_loads_with_its_values() {
  let mut tree = UiTree::new();

  let root = loaded(&mut tree, "border.xaml");

  let border = node::<Border>(&tree, root);
  assert_eq!(border.padding.get(), Thickness::new(12.0, 8.0, 12.0, 8.0));
  assert_eq!(border.corner_radius.get(), CornerRadius::uniform(6.0));
  let [title] = children(&tree, root)[..] else {
    panic!("one child")
  };
  let title = node::<TextBlock>(&tree, title);
  assert_eq!(title.text.get(), "Welcome");
  assert_eq!(title.format.font_size.get(), 18.0);
}

// A panel's children load in document order, the nested border holding its own text.
#[test]
fn stack_panel_loads_its_children_in_order() {
  let mut tree = UiTree::new();

  let root = loaded(&mut tree, "stack_panel.xaml");

  assert_eq!(node::<StackPanel>(&tree, root).spacing.get(), 8.0);
  let [one, border, three] = children(&tree, root)[..] else {
    panic!("three children")
  };
  let [two] = children(&tree, border)[..] else {
    panic!("one child in the border")
  };
  assert_eq!(
    [one, two, three].map(|text| node::<TextBlock>(&tree, text).text.get()),
    ["One", "Two", "Three"]
  );
}

// Each value source loads: a property element, an attached property, and text content wrapped in
// runs beside the written ones.
#[test]
fn loader_values_load_from_every_source() {
  let mut tree = UiTree::new();

  let root = loaded(&mut tree, "loader_values.xaml");

  assert_eq!(tree.attached(root, TextElement::FONT_SIZE), 20.0);
  let [border, block] = children(&tree, root)[..] else {
    panic!("two children")
  };
  assert_eq!(
    node::<Border>(&tree, border).layout.margin.get(),
    Thickness::new(8.0, 4.0, 8.0, 4.0)
  );
  let [hello, there, space, bold] = children(&tree, block)[..] else {
    panic!("four inlines")
  };
  assert_eq!(
    [hello, there, space].map(|run| node::<Run>(&tree, run).text.get()),
    ["Hello ", "there", " "]
  );
  let [world] = children(&tree, bold)[..] else {
    panic!("one run in the bold")
  };
  assert!(tree.get_as::<Bold>(bold).is_some());
  assert_eq!(node::<Run>(&tree, world).text.get(), "world");
}

// A view with names loads, the names not yet reaching the tree.
#[test]
fn names_load_without_their_names() {
  let mut tree = UiTree::new();

  let root = loaded(&mut tree, "names.xaml");

  assert_eq!(children(&tree, root).len(), 2);
}

// A view with a code type is refused at its `x:Class` value until #59, and leaves the tree empty.
#[test]
fn code_type_views_wait_for_59() {
  for (name, at) in [("user_control.xaml", "2:85"), ("application.xaml", "2:85")] {
    let mut tree = UiTree::new();

    let (result, sources) = load_view(&mut tree, name);

    let diagnostics = result.expect_err(name);
    let rendered = diagnostics.render(&sources);
    assert_eq!(
      rendered.lines().next(),
      Some(format!("{name}:{at}: error: loading a view with a code type comes with #59").as_str()),
      "{rendered}"
    );
    assert_eq!(diagnostics.len(), 1, "{rendered}");
    assert!(tree.is_empty(), "{name}");
  }
}

// An unknown element and a refused value read the same through the loader as through the compiler.
#[cfg(feature = "xaml-compiler")]
#[test]
fn unknown_type_matches_compiler_message() {
  use artic::view::crate_paths;
  use artic::xaml::Xaml;

  let registry = artic_registry::Registry::from_link_time().expect("no duplicate types");
  for (text, at) in [
    (r#"<Border xmlns="https://artic.rs/ui"><Gizmo/></Border>"#, "1:38"),
    (r#"<Border xmlns="https://artic.rs/ui" Padding="wide"/>"#, "1:46"),
  ] {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", text);

    let compiled = artic_view_compiler::compile_str(&sources, file, &Xaml::new(namespaces()), &registry, &crate_paths())
      .expect_err(text)
      .render(&sources);
    let loaded = loader()
      .load(&mut UiTree::new(), &sources, file)
      .expect_err(text)
      .render(&sources);

    assert_eq!(loaded, compiled);
    assert!(loaded.starts_with(&format!("view.xaml:{at}: error:")), "{loaded}");
  }
}

// An unknown element, an unknown property and a refused value in one view come back together, in
// source order.
#[test]
fn three_errors_come_back_in_one_call() {
  let text = r#"<StackPanel xmlns="https://artic.rs/ui"><Gizmo/><TextBlock Glow="Red"/><Border Padding="wide"/></StackPanel>"#;
  let mut tree = UiTree::new();

  let (result, _) = load_text(&mut tree, "view.xaml", text);

  let diagnostics = result.expect_err("three errors");
  let reported: Vec<(&str, usize)> = diagnostics
    .iter()
    .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.span.start))
    .collect();
  assert_eq!(
    reported,
    [
      (
        "no type `Gizmo` in `https://artic.rs/ui`",
        text.find("Gizmo").expect("the element")
      ),
      ("`TextBlock` has no property `Glow`", text.find("Glow").expect("the property")),
      (
        r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#,
        text.find("wide").expect("the value")
      ),
    ]
  );
  assert!(tree.is_empty());
}

// Every file of the parser's corpus loads or fails without a panic, and a failed load leaves the
// tree as it was.
#[test]
fn parser_corpus_loads_or_fails_cleanly() {
  insta::glob!(CORPUS, "**/*.xaml", |path| {
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut tree = UiTree::new();
    let before = tree.alloc(Box::new(Border::default()));

    let (result, _) = load_text(&mut tree, &path.display().to_string(), &text);

    if result.is_err() {
      assert_eq!((tree.len(), tree.contains(before)), (1, true), "{}", path.display());
    }
  });
}
