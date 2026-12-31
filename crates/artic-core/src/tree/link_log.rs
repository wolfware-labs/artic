//! The children whose visual parent changed since
//! [`UiTree::take_visual_links`](super::UiTree::take_visual_links) last took them: the log a
//! lifecycle pass reads to find what joined or left a tree.

use super::{NodeId, NodeMap};

/// One entry for each node linked or cut in the visual tree, however often, so the log holds at
/// most one entry per live node. It never looks at the tree, so an entry for a node that was freed
/// since stays until the take, which skips it.
#[derive(Debug, Default)]
pub(super) struct LinkLog {
    changed: NodeMap<()>,
}

impl LinkLog {
    pub(super) const fn new() -> Self {
        Self {
            changed: NodeMap::new(),
        }
    }

    /// Notes that `child`'s visual parent changed.
    pub(super) fn record(&mut self, child: NodeId) {
        self.changed.insert(child, ());
    }

    /// Takes the log, keeping the nodes `live` accepts.
    pub(super) fn take(&mut self, live: impl Fn(NodeId) -> bool) -> Vec<NodeId> {
        self.changed
            .drain()
            .map(|(child, ())| child)
            .filter(|child| live(*child))
            .collect()
    }
}
