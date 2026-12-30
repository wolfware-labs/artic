//! Names a view or template gives to nodes in the tree.

use crate::tree::NodeId;

/// The node of each name a view or a template writes, in the order its elements are built.
/// Children come before their parent.
///
/// Names are case-sensitive. `get("email")` finds nothing in a view that writes `Email`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    entries: Vec<(String, NodeId)>,
}

impl Names {
    /// The names `entries` give, in build order.
    #[must_use]
    pub fn new(entries: Vec<(String, NodeId)>) -> Names {
        Names { entries }
    }

    /// The node of the element named `name`, or `None` when the view writes no such name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<NodeId> {
        self.entries
            .iter()
            .find(|(written, _)| written == name)
            .map(|&(_, node)| node)
    }

    /// Each name and its element's node, in build order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, NodeId)> {
        self.entries
            .iter()
            .map(|(name, node)| (name.as_str(), *node))
    }
}
