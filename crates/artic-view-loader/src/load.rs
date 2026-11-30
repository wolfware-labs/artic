//! [`load`]: a checked view built in a tree, element by element, children first.

use crate::{LoadedView, Names};
use artic_core::error::Chain;
use artic_core::property::Precedence;
use artic_core::tree::{NodeId, UiTree};
use artic_diagnostics::{Diagnostic, Diagnostics, SourceId, SourceMap};
use artic_registry::{ContentInfo, PropertyAccess, Registry, ValueError};
use artic_view::document::Text;
use artic_view::{CheckedContent, CheckedElement, CheckedView, Language, conversion_error};

/// Loads one document of `language` into `tree` and returns the loaded view: its root and the
/// node of each name it writes.
///
/// The document is checked as the compiler checks it, then built: each element's node created by
/// its type's descriptor, children before their parent, each property set from its text at
/// `Precedence::Local`, each child added through its parent's content, then each attached
/// property set.
///
/// # Errors
///
/// Returns the problems found, in source order: the language's errors and, if it reads the file
/// as a document, every unknown type or property, every value its type refuses, with the
/// compiler's message, and a view with a code type, which is still refused: building the code type
/// comes with #59.
/// `tree` then holds no node this call created.
pub fn load(
  tree: &mut UiTree,
  sources: &SourceMap,
  file: SourceId,
  language: &(impl Language + ?Sized),
  registry: &Registry,
) -> Result<LoadedView, Diagnostics> {
  let (document, mut diagnostics) = language.read(sources, file, registry);
  let Some(document) = document else {
    diagnostics.sort_by_start();
    return Err(diagnostics);
  };
  let (view, checked) = artic_view::check(&document);
  diagnostics.extend(checked);
  if let Some(code_type) = &view.code_type {
    diagnostics.push(Diagnostic::error(
      code_type.span,
      "loading a view with a code type comes with #59",
    ));
  }
  let mut build = Build {
    tree,
    nodes: Vec::with_capacity(view.elements.len()),
    check_passed: !diagnostics.has_errors(),
    diagnostics,
  };
  for element in &view.elements {
    let node = build.element(&view, element);
    build.nodes.push(node);
  }
  let Build {
    tree,
    nodes,
    mut diagnostics,
    ..
  } = build;
  diagnostics.sort_by_start();
  match view.root.and_then(|root| nodes[root]) {
    Some(root) if !diagnostics.has_errors() => {
      let names = view
        .names
        .into_iter()
        .map(|name| {
          let node = nodes[name.element].expect("a load without errors built every named element");
          (name.name.text, node)
        })
        .collect();
      Ok(LoadedView::new(root, Names::new(names)))
    }
    _ => {
      for node in nodes.into_iter().rev().flatten() {
        if tree.contains(node) {
          tree.free(node);
        }
      }
      Err(diagnostics)
    }
  }
}

/// The build's state.
struct Build<'a> {
  tree: &'a mut UiTree,
  /// Each element's node, by its index in the view, or `None` for one markup can't create.
  nodes: Vec<Option<NodeId>>,
  /// Whether the language and the checker found no error, so a child the content refuses is a
  /// problem of its own.
  check_passed: bool,
  diagnostics: Diagnostics,
}

impl Build<'_> {
  /// Creates `element`'s node and sets its members, or `None` when markup can't create its type,
  /// which the checker reported.
  fn element(&mut self, view: &CheckedView, element: &CheckedElement) -> Option<NodeId> {
    let new = element.ty.info.new?;
    let node = new(self.tree);
    for (property, text) in &element.properties {
      self.set(node, property.info.name, property.info.access, text);
    }
    if let Some(ContentInfo::Collection { add_child, .. }) = element.ty.info.content {
      let children = match &element.content {
        CheckedContent::None => &[][..],
        CheckedContent::Child(child) => std::slice::from_ref(child),
        CheckedContent::Children(children) => children,
      };
      for &child in children {
        self.add_child(add_child, view, element, node, child);
      }
    }
    for attached in &element.attached {
      self.set(node, &attached.qualified_name(), attached.info.access, &attached.value);
    }
    Some(node)
  }

  /// Sets the property `name` of `node` from `text` through `access`, reporting a value its type
  /// refuses.
  fn set(&mut self, node: NodeId, name: &str, access: Option<&'static PropertyAccess>, text: &Text) {
    let Some(access) = access else {
      self.diagnostics.push(
        Diagnostic::error(text.span, format!("`{name}` can't be set at run time"))
          .with_help("its type was registered without property access"),
      );
      return;
    };
    if let Err(error) = (access.set_text)(self.tree, node, &text.text, Precedence::Local) {
      self.diagnostics.push(conversion_error(text, name, error.literal_message()));
    }
  }

  /// Adds the node of the view's element `child` to `node`, `parent`'s node, through its content's
  /// `add_child`.
  fn add_child(
    &mut self,
    add_child: fn(&mut UiTree, NodeId, NodeId) -> Result<(), ValueError>,
    view: &CheckedView,
    parent: &CheckedElement,
    node: NodeId,
    child: usize,
  ) {
    let Some(child_node) = self.nodes[child] else {
      return;
    };
    if let Err(error) = add_child(self.tree, node, child_node)
      && self.check_passed
    {
      self.diagnostics.push(
        Diagnostic::error(
          view.elements[child].ty.span,
          format!("`{}` refused this child", parent.ty.info.name),
        )
        .with_label(Chain(&error).to_string())
        .with_help("its collection refused a child the check accepted, which `UiCollection::push_child` doesn't allow"),
      );
    }
  }
}
