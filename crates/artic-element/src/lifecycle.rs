//! Raises the lifecycle events of one tree: when elements join and leave its visual tree, when they
//! are first laid out, and when their size changes.
//!
//! The tree logs each child whose visual parent changed ([`UiTree::take_visual_links`]), and layout
//! reports the nodes it resized. [`Lifecycle`] compares the log with what it last reported, so an
//! element that went and came back raises nothing, and raises the events of
//! [`events`](crate::events) once for each net change. The design is
//! `docs/design/lifecycle-events.md`.

use crate::ElementNodes;
use crate::events::{
    ATTACHED_TO_VISUAL_TREE, DETACHED_FROM_VISUAL_TREE, LOADED, RoutedEventArgs, SIZE_CHANGED,
    SizeChangedEventArgs, UNLOADED,
};
use artic_core::tree::{NodeId, NodeMap, TreeKind, UiTree};
use artic_layout::Resized;
use std::iter::once;

/// The lifecycle state of one tree: which elements are attached to the visual tree under its root,
/// which of them are loaded, and which wait for their first layout.
///
/// An element is attached while it is a visual descendant of the root, which is never attached
/// itself. [`structural`](Self::structural) raises the attach and detach events for the links made
/// and cut since its last call, and [`laid_out`](Self::laid_out) adds `Loaded` and `SizeChanged`
/// for one surface's layout. A surface is a child of the root.
///
/// A tree has one `Lifecycle`: it takes the tree's link log, so a second reader, or any other
/// caller of [`UiTree::take_visual_links`], leaves the attached set out of step with the tree.
#[derive(Debug)]
pub struct Lifecycle {
    root: NodeId,
    attached: NodeMap<NodeId>,
    loaded: NodeMap<()>,
    pending: NodeMap<Pending>,
    joined: u64,
    scanned: NodeMap<(u64, u64)>,
}

/// The attached nodes of one surface that wait for their first layout, in the order they joined.
#[derive(Debug, Default)]
struct Pending {
    nodes: Vec<NodeId>,
    pruned: usize,
}

/// How a logged node's place relative to the root differs from what was last reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Join,
    Leave,
}

impl Lifecycle {
    /// A lifecycle that counts the nodes below `root` as attached, for a tree that has no other
    /// reader of its link log. Nothing is attached yet: the first [`structural`](Self::structural)
    /// call attaches what the log still holds, which is every link made since the tree began.
    #[must_use]
    pub fn new(root: NodeId) -> Self {
        Self {
            root,
            attached: NodeMap::new(),
            loaded: NodeMap::new(),
            pending: NodeMap::new(),
            joined: 0,
            scanned: NodeMap::new(),
        }
    }

    /// Raises the events for the visual links made and cut since the last call, and returns
    /// whether it raised any.
    ///
    /// Each element that left the root's tree gets `DetachedFromVisualTree`, deepest first; each
    /// of those that was loaded then gets `Unloaded`, in the same order; each element that joined
    /// gets `AttachedToVisualTree`, outermost first. Only net changes count: an element that moved
    /// inside the tree, or left and came back since the last call, raises nothing. An element
    /// freed since receives nothing. The events are raised after every list is built, so what a
    /// handler links is raised by the next call.
    pub fn structural(&mut self, tree: &mut UiTree) -> bool {
        let logged = tree.take_visual_links();
        if logged.is_empty() {
            return false;
        }
        let (leaving, joining, moved) = self.tops(tree, &logged);
        let mut leaving = self.listed(tree, &leaving, true);
        leaving.reverse();
        let joining = self.joined_nodes(tree, &joining);

        let mut emptied = NodeMap::new();
        for node in &leaving {
            if let Some(surface) = self.attached.remove(*node) {
                emptied.insert(surface, ());
            }
        }
        let unloaded: Vec<NodeId> = leaving
            .iter()
            .copied()
            .filter(|node| self.loaded.remove(*node).is_some())
            .collect();
        let attached = &self.attached;
        for (surface, ()) in emptied.iter_mut() {
            if let Some(pending) = self.pending.get_mut(surface) {
                pending.nodes.retain(|node| attached.get(*node).is_some());
            }
        }
        for &(node, surface) in &joining {
            self.attached.insert(node, surface);
            self.wait(tree, surface, node);
        }
        if !joining.is_empty() {
            self.joined += 1;
        }
        self.resurface(tree, moved);

        let args = RoutedEventArgs::default();
        for node in &leaving {
            DETACHED_FROM_VISUAL_TREE.raise(tree, *node, &args);
        }
        for node in &unloaded {
            UNLOADED.raise(tree, *node, &args);
        }
        for (node, _) in &joining {
            ATTACHED_TO_VISUAL_TREE.raise(tree, *node, &args);
        }
        !(leaving.is_empty() && joining.is_empty())
    }

    /// Raises the events for a layout of `root` that reported `resized`, and returns whether it
    /// raised any.
    ///
    /// It runs [`structural`](Self::structural) first. Then each attached element under `root`
    /// that is waiting for its first layout gets `Loaded`, outermost first, when `nodes` holds a
    /// layout rectangle for `root`: a collapsed root lays out nothing, so its elements wait. Only
    /// the elements of the surface `root` sits under are looked at. Last, each loaded element of
    /// `resized` gets `SizeChanged`, in the order layout listed them.
    pub fn laid_out(
        &mut self,
        tree: &mut UiTree,
        root: NodeId,
        nodes: &ElementNodes<'_>,
        resized: &[Resized],
    ) -> bool {
        let mut raised = self.structural(tree);
        if nodes.layout.rect(root).is_some() {
            raised |= self.load(tree, root);
        }
        for entry in resized {
            if self.loaded.get(entry.node).is_some() && tree.contains(entry.node) {
                let args = SizeChangedEventArgs::new(entry.previous, entry.size);
                SIZE_CHANGED.raise(tree, entry.node, &args);
                raised = true;
            }
        }
        raised
    }

    /// Raises `Loaded` on each pending element under `root`, outermost first, and returns whether
    /// it raised any.
    fn load(&mut self, tree: &mut UiTree, root: NodeId) -> bool {
        let generation = tree.structure_generation();
        if self.scanned.get(root) == Some(&(generation, self.joined)) {
            return false;
        }
        let surfaces: Vec<NodeId> = if root == self.root {
            self.pending
                .iter_mut()
                .map(|(surface, _)| surface)
                .collect()
        } else {
            self.attached.get(root).copied().into_iter().collect()
        };
        let mut ready = Vec::new();
        for surface in surfaces {
            if let Some(pending) = self.pending.get_mut(surface) {
                pending.nodes.retain(|node| {
                    if tree.is_within(TreeKind::Visual, *node, root) {
                        ready.push(*node);
                        return false;
                    }
                    tree.contains(*node)
                });
                pending.pruned = pending.nodes.len();
            }
        }
        self.scanned.insert(root, (generation, self.joined));
        ready.sort_by_cached_key(|node| tree.ancestors(TreeKind::Visual, *node).count());
        for node in &ready {
            self.loaded.insert(*node, ());
        }
        let args = RoutedEventArgs::default();
        for node in &ready {
            LOADED.raise(tree, *node, &args);
        }
        !ready.is_empty()
    }

    /// Whether `node` is below the root now.
    fn inside(&self, tree: &UiTree, node: NodeId) -> bool {
        node != self.root && tree.is_within(TreeKind::Visual, node, self.root)
    }

    /// How `node`'s place differs from what was last reported: it joined or left the root's tree,
    /// or neither, as for a node moved inside it and one linked and cut before a call.
    fn change(&self, tree: &UiTree, node: NodeId) -> Option<Change> {
        match (self.inside(tree, node), self.attached.get(node).is_some()) {
            (true, false) => Some(Change::Join),
            (false, true) => Some(Change::Leave),
            _ => None,
        }
    }

    /// The surface `node`, which is below the root, sits under: the child of the root above it, or
    /// the node itself.
    fn surface_of(&self, tree: &UiTree, node: NodeId) -> NodeId {
        tree.ancestors(TreeKind::Visual, node)
            .take_while(|ancestor| *ancestor != self.root)
            .last()
            .unwrap_or(node)
    }

    /// Makes `node` wait for its first layout under `surface`.
    fn wait(&mut self, tree: &UiTree, surface: NodeId, node: NodeId) {
        let pending = self.pending.get_or_default(surface);
        pending.nodes.push(node);
        if pending.nodes.len() >= 32 && pending.nodes.len() >= 2 * pending.pruned {
            pending.nodes.retain(|node| tree.contains(*node));
            pending.pruned = pending.nodes.len();
        }
    }

    /// The topmost of the logged nodes that left the root's tree, then of those that joined it,
    /// in the order they were logged, and the logged nodes that moved to another surface. The
    /// highest node of a changed run was linked or cut itself, so it is logged, and its subtree
    /// holds every node under it that changed; a changed node with another changed node above it
    /// is left out, whatever order the log is in.
    fn tops(&self, tree: &UiTree, logged: &[NodeId]) -> (Vec<NodeId>, Vec<NodeId>, Vec<NodeId>) {
        let mut leaving = Tops::default();
        let mut joining = Tops::default();
        let mut moved = Tops::default();
        for &node in logged {
            match self.change(tree, node) {
                Some(Change::Join) => joining.add(node),
                Some(Change::Leave) => leaving.add(node),
                None => {
                    if let Some(surface) = self.attached.get(node)
                        && *surface != self.surface_of(tree, node)
                    {
                        moved.add(node);
                    }
                }
            }
        }
        (
            leaving.outermost(tree),
            joining.outermost(tree),
            moved.outermost(tree),
        )
    }

    /// The nodes of the subtrees of `tops`, in pre-order, that were attached (`attached`) or were
    /// not.
    fn listed(&self, tree: &UiTree, tops: &[NodeId], attached: bool) -> Vec<NodeId> {
        let mut list = Vec::new();
        for &top in tops {
            for node in once(top).chain(tree.descendants(TreeKind::Visual, top)) {
                if self.attached.get(node).is_some() == attached {
                    list.push(node);
                }
            }
        }
        list
    }

    /// The nodes that joined below `tops`, in pre-order, each with the surface of its top.
    fn joined_nodes(&self, tree: &UiTree, tops: &[NodeId]) -> Vec<(NodeId, NodeId)> {
        let mut list = Vec::new();
        for &top in tops {
            let surface = self.surface_of(tree, top);
            list.extend(
                self.listed(tree, &[top], false)
                    .into_iter()
                    .map(|node| (node, surface)),
            );
        }
        list
    }

    /// Moves the attached nodes below each of `tops`, which moved to another surface, into their
    /// new surface, with the ones that wait for their first layout.
    fn resurface(&mut self, tree: &UiTree, tops: Vec<NodeId>) {
        let mut left = NodeMap::new();
        for top in tops {
            let surface = self.surface_of(tree, top);
            for node in once(top).chain(tree.descendants(TreeKind::Visual, top)) {
                if let Some(held) = self.attached.get_mut(node)
                    && *held != surface
                {
                    left.insert(*held, ());
                    *held = surface;
                }
            }
        }
        let mut waiting = Vec::new();
        let attached = &self.attached;
        for (old, ()) in left.iter_mut() {
            if let Some(pending) = self.pending.get_mut(old) {
                pending.nodes.retain(|node| {
                    let stays = attached.get(*node) == Some(&old);
                    if !stays && let Some(surface) = attached.get(*node) {
                        waiting.push((*surface, *node));
                    }
                    stays
                });
            }
        }
        for (surface, node) in waiting {
            self.wait(tree, surface, node);
        }
    }
}

/// The tops of one kind of change, each once, in the order they were found.
#[derive(Debug, Default)]
struct Tops {
    found: Vec<NodeId>,
    seen: NodeMap<()>,
}

impl Tops {
    fn add(&mut self, top: NodeId) {
        if self.seen.insert(top, ()).is_none() {
            self.found.push(top);
        }
    }

    /// The tops that have no other top above them.
    fn outermost(self, tree: &UiTree) -> Vec<NodeId> {
        let Self { found, seen } = self;
        found
            .into_iter()
            .filter(|top| {
                !tree
                    .ancestors(TreeKind::Visual, *top)
                    .any(|ancestor| seen.get(ancestor).is_some())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Application;
    use pretty_assertions::assert_eq;

    /// A tree whose lifecycle root holds a surface `first` and a surface `second`, and the nodes.
    fn surfaces() -> (UiTree, Lifecycle, [NodeId; 3]) {
        let mut tree = UiTree::new();
        let [root, first, second] =
            std::array::from_fn(|_| tree.alloc(Box::new(Application::default())));
        tree.add_child(TreeKind::Visual, root, first);
        tree.add_child(TreeKind::Visual, root, second);
        let mut lifecycle = Lifecycle::new(root);
        lifecycle.structural(&mut tree);
        (tree, lifecycle, [root, first, second])
    }

    // A change is a join or a leave of the root's tree: a node moved inside it, and one that is
    // logged and was never in it, change nothing.
    #[test]
    fn a_change_is_a_join_or_a_leave() {
        let (mut tree, mut lifecycle, [root, first, second]) = surfaces();
        let moved = tree.alloc(Box::new(Application::default()));
        tree.add_child(TreeKind::Visual, first, moved);
        lifecycle.structural(&mut tree);
        let outside = tree.alloc(Box::new(Application::default()));
        let joining = tree.alloc(Box::new(Application::default()));
        tree.add_child(TreeKind::Visual, root, joining);
        tree.add_child(TreeKind::Visual, second, moved);

        assert_eq!(lifecycle.change(&tree, moved), None);
        assert_eq!(lifecycle.change(&tree, outside), None);
        assert_eq!(lifecycle.change(&tree, joining), Some(Change::Join));
        tree.detach(TreeKind::Visual, moved);
        assert_eq!(lifecycle.change(&tree, moved), Some(Change::Leave));
    }

    // Pending elements wait in the bucket of their surface: another surface's layout leaves a
    // bucket alone, so its stale entries stay until its own layout, which loads what is live.
    #[test]
    fn a_layout_scans_only_its_surfaces_bucket() {
        let (mut tree, mut lifecycle, [_, first, second]) = surfaces();
        let [gone, kept] = std::array::from_fn(|_| tree.alloc(Box::new(Application::default())));
        tree.add_child(TreeKind::Visual, second, gone);
        tree.add_child(TreeKind::Visual, second, kept);
        lifecycle.structural(&mut tree);
        tree.free(gone);

        assert!(lifecycle.load(&mut tree, first));
        assert_eq!(
            lifecycle.pending.get(second).map(|p| p.nodes.len()),
            Some(3)
        );
        assert!(lifecycle.loaded.get(kept).is_none());

        assert!(lifecycle.load(&mut tree, second));
        assert_eq!(
            lifecycle.pending.get(second).map(|p| p.nodes.len()),
            Some(0)
        );
        assert!(lifecycle.loaded.get(kept).is_some());
    }

    // Nodes that attach and are freed one at a time under a surface that never lays out do not pile
    // up in its list: the list is pruned when it reaches 32 entries and has doubled since, so it
    // stays under twice that.
    #[test]
    fn a_surface_that_never_loads_keeps_its_waiting_list_short() {
        let (mut tree, mut lifecycle, [_, _, second]) = surfaces();
        for _ in 0..1000 {
            let node = tree.alloc(Box::new(Application::default()));
            tree.add_child(TreeKind::Visual, second, node);
            lifecycle.structural(&mut tree);
            tree.free(node);
        }

        let waiting = lifecycle
            .pending
            .get(second)
            .map(|pending| pending.nodes.len());
        assert!(
            waiting.is_some_and(|len| len < 64),
            "{waiting:?} nodes wait"
        );
    }
}
