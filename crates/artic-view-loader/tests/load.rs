// Loading a view of a hand-built language into a tree: the nodes and values it builds, the
// diagnostics it reports, and the tree it leaves when it fails.

use artic_core::property::{Precedence, Property};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_diagnostics::{Diagnostics, SourceId, SourceMap};
use artic_macros::UiType;
use artic_registry::{PropertyInfo, Registry, TypeInfo, UiCollection, UiType as _, ValueError, is_a};
use artic_view::Language;
use artic_view::document::{Content, Document};
use artic_view::testing::{
  Built, Faulty, Silent, Unreadable, at, attached, children, code_type, content, element, name, property, reported, text,
};
use artic_view_loader::{LoadedView, load};
use pretty_assertions::assert_eq;

/// Links `child` under `owner` in both trees, as a panel's children are, once `field` finds the
/// collection on `owner`.
fn link<C>(
  tree: &mut UiTree,
  owner: NodeId,
  child: NodeId,
  field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut C>,
) -> Result<(), ValueError> {
  field(tree, owner).ok_or(ValueError::WrongNode)?;
  tree.link_both(owner, None, child).map_err(ValueError::InvalidChild)
}

/// Children linked in both trees.
#[derive(Debug, Default)]
struct Items;

impl UiCollection for Items {
  fn push_child(
    tree: &mut UiTree,
    owner: NodeId,
    child: NodeId,
    field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
  ) -> Result<(), ValueError> {
    link(tree, owner, child, field)
  }
}

/// Children linked in both trees, with text written as `Label`s.
#[derive(Debug, Default)]
struct Words;

impl UiCollection for Words {
  fn text_wrapper() -> Option<&'static TypeInfo> {
    Some(Label::TYPE_INFO)
  }

  fn push_child(
    tree: &mut UiTree,
    owner: NodeId,
    child: NodeId,
    field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
  ) -> Result<(), ValueError> {
    link(tree, owner, child, field)
  }
}

/// One child, linked in both trees.
#[derive(Debug, Default)]
struct Child;

impl UiCollection for Child {
  fn push_child(
    tree: &mut UiTree,
    owner: NodeId,
    child: NodeId,
    field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
  ) -> Result<(), ValueError> {
    link(tree, owner, child, field)
  }
}

/// Refuses every child, against `UiCollection::push_child`'s contract.
#[derive(Debug, Default)]
struct Jammed;

impl UiCollection for Jammed {
  fn push_child(
    _tree: &mut UiTree,
    _owner: NodeId,
    _child: NodeId,
    _field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
  ) -> Result<(), ValueError> {
    Err(ValueError::OneChildOnly)
  }
}

/// Takes any number of children, and owns `Stack.Row`, set on its children.
#[derive(Debug, UiType)]
#[ui(attached(name = "Row", ty = usize, target = children))]
struct Stack {
  #[ui]
  width: Property<f32>,
  #[ui(content)]
  items: Items,
}

/// Takes one child.
#[derive(Debug, UiType)]
struct Holder {
  #[ui(content)]
  child: Child,
}

/// Its content sets `Text`.
#[derive(Debug, UiType)]
struct Label {
  #[ui(content)]
  text: Property<String>,
  #[ui]
  size: Property<f32>,
}

/// Takes any number of children, and text as `Label`s.
#[derive(Debug, UiType)]
struct Paragraph {
  #[ui(content)]
  words: Words,
}

/// Its property holds an element, which text can't set.
#[derive(Debug, UiType)]
struct Frame {
  #[ui]
  target: Property<Option<NodeId>>,
}

/// Its collection refuses every child it's given.
#[derive(Debug, UiType)]
struct Jam {
  #[ui(content)]
  items: Jammed,
}

static PLAIN_TEXT: [PropertyInfo; 1] = [PropertyInfo::new("Text", "text", "String")];

/// A `Label` whose `Text` has no access, as a registry without the `access` feature gives.
static PLAIN: TypeInfo = TypeInfo::node("Plain", "test_ui::Plain", is_a::<Label>)
  .with_new(|tree| tree.alloc(Box::new(Label::default())))
  .with_properties(&PLAIN_TEXT);

/// A type markup can't create.
static LOGIN: TypeInfo = TypeInfo::node("Login", "test_ui::Login", is_a::<Label>);

/// Loads one file of `language` into `tree`: the loaded view, or every diagnostic.
fn load_file(tree: &mut UiTree, language: &dyn Language) -> Result<LoadedView, Diagnostics> {
  let mut sources = SourceMap::new();
  let file = sources.add("view.view", "");
  let registry = Registry::from_types(&[]).expect("no types, no duplicates");
  load(tree, &sources, file, language, &registry)
}

/// Loads the document `build` makes into `tree`: the loaded view, or every diagnostic.
fn load_with(tree: &mut UiTree, build: impl Fn(SourceId) -> Document) -> Result<LoadedView, Diagnostics> {
  load_file(tree, &Built(build))
}

/// Loads the document `build` makes into a tree of its own, expecting it to fail: each
/// diagnostic's message and where it starts.
fn refused(build: impl Fn(SourceId) -> Document) -> Vec<(String, usize)> {
  let diagnostics = load_with(&mut UiTree::new(), build).expect_err("the view has errors");
  reported(&diagnostics)
}

/// A stack of `labels`, its `Width` set to `width`.
fn stack(file: SourceId, width: &str, labels: Vec<artic_view::document::Element>) -> Document {
  Document {
    root: element(
      file,
      Stack::TYPE_INFO,
      0,
      vec![property(file, "Width", 1, width), children(file, 10, labels)],
    ),
  }
}

// A property set to text is parsed and set on the node the root's type creates.
#[test]
fn text_property_is_set_on_the_root() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| stack(file, "120", Vec::new()))
    .expect("a valid view")
    .root;

  assert_eq!(tree.get_as::<Stack>(root).map(|stack| stack.width.get()), Some(120.0));
  assert_eq!(
    tree.get_as::<Stack>(root).map(|stack| stack.width.effective_source()),
    Some(Precedence::Local)
  );
  assert_eq!(tree.len(), 1);
}

// Text written inside an element whose content is a property sets that property.
#[test]
fn content_property_takes_the_text_inside() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| Document {
    root: element(file, Label::TYPE_INFO, 0, vec![content(file, 2, vec![text(file, "Hi", 3)])]),
  })
  .expect("a valid view")
  .root;

  assert_eq!(
    tree.get_as::<Label>(root).map(|label| label.text.get()),
    Some("Hi".to_owned())
  );
}

// A collection's children are added in document order, each linked under the root in both trees,
// and each gets its own properties.
#[test]
fn collection_children_are_linked_in_order_in_both_trees() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| {
    stack(
      file,
      "1",
      vec![
        element(file, Label::TYPE_INFO, 20, vec![property(file, "Size", 21, "12")]),
        element(file, Label::TYPE_INFO, 30, vec![property(file, "Size", 31, "16")]),
      ],
    )
  })
  .expect("a valid view")
  .root;

  let logical: Vec<NodeId> = tree.children(TreeKind::Logical, root).collect();
  let visual: Vec<NodeId> = tree.children(TreeKind::Visual, root).collect();
  assert_eq!(logical, visual);
  let sizes: Vec<Option<f32>> = logical
    .iter()
    .map(|child| tree.get_as::<Label>(*child).map(|label| label.size.get()))
    .collect();
  assert_eq!(sizes, [Some(12.0), Some(16.0)]);
}

// The one child of an element that takes one is linked under it in both trees.
#[test]
fn single_child_is_linked_under_its_parent() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| Document {
    root: element(
      file,
      Holder::TYPE_INFO,
      0,
      vec![children(file, 10, vec![element(file, Label::TYPE_INFO, 20, Vec::new())])],
    ),
  })
  .expect("a valid view")
  .root;

  let logical: Vec<NodeId> = tree.children(TreeKind::Logical, root).collect();
  let visual: Vec<NodeId> = tree.children(TreeKind::Visual, root).collect();
  assert_eq!(logical, visual);
  assert!(matches!(logical.as_slice(), [label] if tree.get_as::<Label>(*label).is_some()));
}

// An attached property is set as a local value on the element it's written on, before its parent
// adds it.
#[test]
fn attached_property_is_set_on_its_element() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| {
    stack(
      file,
      "1",
      vec![element(
        file,
        Label::TYPE_INFO,
        20,
        vec![attached(file, Stack::TYPE_INFO, "Row", 21, "2")],
      )],
    )
  })
  .expect("a valid view")
  .root;

  let label = tree.children(TreeKind::Logical, root).next().expect("a child");
  assert_eq!(Stack::row(&tree, label), 2);
  assert_eq!(
    tree.attached_property(label, Stack::ROW).effective_source(),
    Precedence::Local
  );
}

// Text inside a collection that wraps text becomes an element of the wrapper's type, its content
// property set to the text, linked under the collection's owner.
#[test]
fn text_in_a_collection_is_wrapped() {
  let mut tree = UiTree::new();

  let root = load_with(&mut tree, |file| Document {
    root: element(
      file,
      Paragraph::TYPE_INFO,
      0,
      vec![content(file, 2, vec![text(file, "Hi", 3)])],
    ),
  })
  .expect("a valid view")
  .root;

  let word = tree.children(TreeKind::Logical, root).next().expect("a wrapped word");
  assert_eq!(
    tree.get_as::<Label>(word).map(|label| label.text.get()),
    Some("Hi".to_owned())
  );
}

// Each name finds its element's node, in build order, past the label the checker adds for text
// written before the named element; a name the view doesn't write, in another case or cut short
// included, finds nothing.
#[test]
fn names_find_their_nodes_in_build_order() {
  let mut tree = UiTree::new();

  let loaded = load_with(&mut tree, |file| Document {
    root: element(
      file,
      Paragraph::TYPE_INFO,
      0,
      vec![
        name(file, "page", 1),
        content(
          file,
          2,
          vec![
            text(file, "Hi", 3),
            Content::Element(element(file, Label::TYPE_INFO, 10, vec![name(file, "title", 12)])),
          ],
        ),
      ],
    ),
  })
  .expect("a valid view");

  let names: Vec<&str> = loaded.names.iter().map(|(name, _)| name).collect();
  assert_eq!(names, ["title", "page"]);
  assert_eq!(loaded.names.get("page"), Some(loaded.root));
  assert!(tree.get_as::<Paragraph>(loaded.root).is_some());
  let [_, title] = tree.children(TreeKind::Logical, loaded.root).collect::<Vec<_>>()[..] else {
    panic!("the wrapped word and the title")
  };
  assert_eq!(loaded.names.get("title"), Some(title));
  assert!(tree.get_as::<Label>(title).is_some());
  assert_eq!(loaded.names.get("missing"), None);
  assert_eq!(loaded.names.get("Title"), None);
  assert_eq!(loaded.names.get("titl"), None);
}

// A view that names no element loads with no names.
#[test]
fn view_without_names_has_none() {
  let mut tree = UiTree::new();

  let loaded = load_with(&mut tree, |file| stack(file, "120", Vec::new())).expect("a valid view");

  assert_eq!(loaded.names.iter().count(), 0);
}

// The language's errors come back in source order when it reads no document, whatever order it
// reported them in.
#[test]
fn front_end_errors_come_back_without_a_document() {
  let diagnostics = load_file(&mut UiTree::new(), &Unreadable).expect_err("no document");

  assert_eq!(reported(&diagnostics), [at("expected an element", 0), at("expected `>`", 4)]);
}

// A language's error fails the load even when it also returns a document, sorted with the check's
// errors, and nothing reaches the tree.
#[test]
fn front_end_errors_fail_a_view_that_comes_with_them() {
  let mut tree = UiTree::new();

  let diagnostics = load_file(
    &mut tree,
    &Faulty(|file| {
      stack(
        file,
        "1",
        vec![element(file, Label::TYPE_INFO, 20, vec![property(file, "Hue", 21, "red")])],
      )
    }),
  )
  .expect_err("the language reported an error");

  assert_eq!(
    reported(&diagnostics),
    [at("expected an element", 0), at("`Label` has no property `Hue`", 21)]
  );
  assert!(tree.is_empty());
}

// A language that reads no document and reports nothing, against `Language::read`'s contract,
// still fails the load, and nothing reaches the tree.
#[test]
fn no_document_without_an_error_still_fails() {
  let mut tree = UiTree::new();

  let loaded = load_file(&mut tree, &Silent);

  assert!(loaded.is_err(), "{loaded:?}");
  assert!(tree.is_empty());
}

// A value its type refuses is reported at the value with the parser's message, labelled with the
// property, as the compiler reports it; an attached property is labelled with its owner.
#[test]
fn refused_values_are_reported_as_the_compiler_reports_them() {
  let diagnostics = load_with(&mut UiTree::new(), |file| {
    stack(
      file,
      "wide",
      vec![element(
        file,
        Label::TYPE_INFO,
        20,
        vec![attached(file, Stack::TYPE_INFO, "Row", 21, "first")],
      )],
    )
  })
  .expect_err("two refused values");

  let labelled: Vec<(&str, usize, Option<&str>)> = diagnostics
    .iter()
    .map(|diagnostic| {
      (
        diagnostic.message.as_str(),
        diagnostic.span.start,
        diagnostic.label.as_deref(),
      )
    })
    .collect();
  assert_eq!(
    labelled,
    [
      ("invalid float literal", 2, Some("for `Width`")),
      ("invalid digit found in string", 22, Some("for `Stack.Row`")),
    ]
  );
}

// Text set on a property whose value is an element is refused in the compiler's words.
#[test]
fn text_for_an_element_property_is_refused() {
  let reported = refused(|file| Document {
    root: element(file, Frame::TYPE_INFO, 0, vec![property(file, "Target", 1, "label")]),
  });

  assert_eq!(reported, [at("this property takes an element, not text", 2)]);
}

// Every refused value of one view is reported in one call.
#[test]
fn every_refused_value_is_reported_at_once() {
  let reported = refused(|file| {
    stack(
      file,
      "wide",
      vec![element(file, Label::TYPE_INFO, 20, vec![property(file, "Size", 21, "big")])],
    )
  });

  assert_eq!(reported, [at("invalid float literal", 2), at("invalid float literal", 22)]);
}

// The checker's problems and the refused values come back together, sorted by where they start.
#[test]
fn check_and_value_errors_are_sorted_together() {
  let reported = refused(|file| Document {
    root: element(
      file,
      Stack::TYPE_INFO,
      0,
      vec![property(file, "Height", 5, "1"), property(file, "Width", 1, "wide")],
    ),
  });

  assert_eq!(
    reported,
    [at("invalid float literal", 2), at("`Stack` has no property `Height`", 5)]
  );
}

// A failed load frees every node it created, so the tree holds what it held before.
#[test]
fn failed_load_frees_every_node_it_created() {
  let mut tree = UiTree::new();
  let before = tree.alloc(Box::new(Label::default()));

  let loaded = load_with(&mut tree, |file| {
    stack(
      file,
      "1",
      vec![
        element(file, Label::TYPE_INFO, 20, Vec::new()),
        element(file, Label::TYPE_INFO, 30, vec![property(file, "Size", 31, "big")]),
      ],
    )
  });

  assert!(loaded.is_err());
  assert_eq!(tree.len(), 1);
  assert!(tree.contains(before));
}

// A view with a code type can't be loaded until code types reach the loader, and nothing stays
// in the tree.
#[test]
fn code_type_is_reported() {
  let mut tree = UiTree::new();

  let diagnostics = load_with(&mut tree, |file| Document {
    root: element(file, Label::TYPE_INFO, 0, vec![code_type(file, "app::views::Login", 1)]),
  })
  .expect_err("a code type");

  assert!(
    reported(&diagnostics).contains(&at("loading a view with a code type comes with #59", 1)),
    "{diagnostics:?}"
  );
  assert!(tree.is_empty());
}

// A property without an access, as a registry without the `access` feature gives, is reported at
// its value instead of set.
#[test]
fn property_without_access_is_reported() {
  let diagnostics = load_with(&mut UiTree::new(), |file| Document {
    root: element(file, &PLAIN, 0, vec![property(file, "Text", 1, "Hi")]),
  })
  .expect_err("no access");

  let diagnostic = diagnostics.iter().next().expect("a diagnostic");
  assert_eq!(
    (diagnostic.message.as_str(), diagnostic.span.start, diagnostic.help.as_deref()),
    (
      "`Text` can't be set at run time",
      2,
      Some("its type was registered without property access")
    )
  );
}

// An element markup can't create is reported by the checker and skipped, its parent loading
// without it, and nothing stays in the tree.
#[test]
fn element_markup_cant_create_is_skipped() {
  let mut tree = UiTree::new();

  let reported = load_with(&mut tree, |file| {
    stack(file, "1", vec![element(file, &LOGIN, 20, Vec::new())])
  })
  .map_err(|diagnostics| reported(&diagnostics));

  assert_eq!(reported, Err(vec![at("`Login` can't be created from markup yet (#59)", 20)]));
  assert!(tree.is_empty());
}

// A collection that refuses a child the check accepted breaks its contract: the child is reported
// where it's written, and nothing stays in the tree.
#[test]
fn child_refused_after_a_clean_check_is_reported() {
  let mut tree = UiTree::new();

  let diagnostics = load_with(&mut tree, |file| Document {
    root: element(
      file,
      Jam::TYPE_INFO,
      0,
      vec![children(file, 10, vec![element(file, Label::TYPE_INFO, 20, Vec::new())])],
    ),
  })
  .expect_err("a refused child");

  let diagnostic = diagnostics.iter().next().expect("a diagnostic");
  assert_eq!(
    (
      diagnostic.message.as_str(),
      diagnostic.span.start,
      diagnostic.label.as_deref()
    ),
    ("`Jam` refused this child", 21, Some("this element takes a single child"))
  );
  assert_eq!(diagnostics.len(), 1);
  assert!(tree.is_empty());
}

// A child refused after the check already failed adds nothing: the check's problem is the one
// to fix.
#[test]
fn child_refused_after_a_failed_check_adds_nothing() {
  let reported = refused(|file| Document {
    root: element(
      file,
      Jam::TYPE_INFO,
      0,
      vec![
        property(file, "Height", 5, "1"),
        children(file, 10, vec![element(file, Label::TYPE_INFO, 20, Vec::new())]),
      ],
    ),
  });

  assert_eq!(reported, [at("`Jam` has no property `Height`", 5)]);
}
