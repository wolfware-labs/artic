//! [`LoadedView`]: what [`load()`](crate::load()) built, its root and its named nodes.

use artic_core::tree::NodeId;

/// A view [`load()`](crate::load()) built in a tree: its root and the nodes its names find.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LoadedView {
  /// The root element's node.
  pub root: NodeId,
  /// The node of each named element.
  pub names: Names,
}

impl LoadedView {
  /// The view built at `root`, its names finding `names`.
  pub(crate) fn new(root: NodeId, names: Names) -> LoadedView {
    LoadedView { root, names }
  }
}

/// The node of each name a loaded view writes, in the order its elements are built: children
/// before their parent.
///
/// A name is looked up as the view writes it: `get("email")` finds nothing in a view that writes
/// `Email`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
  entries: Vec<(String, NodeId)>,
}

impl Names {
  /// The names `entries` give, in build order.
  pub(crate) fn new(entries: Vec<(String, NodeId)>) -> Names {
    Names { entries }
  }

  /// The node of the element named `name`, or `None` when the view writes no such name.
  #[must_use]
  pub fn get(&self, name: &str) -> Option<NodeId> {
    self
      .entries
      .iter()
      .find(|(written, _)| written == name)
      .map(|&(_, node)| node)
  }

  /// Each name and its element's node, in build order.
  pub fn iter(&self) -> impl Iterator<Item = (&str, NodeId)> {
    self.entries.iter().map(|(name, node)| (name.as_str(), *node))
  }
}
