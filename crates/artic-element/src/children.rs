//! Content the tree owns: a panel's children and a single child, as logical and visual children of
//! the same element.

use artic_core::error::Chain;
use artic_core::tree::{LinkError, NodeId, TreeKind, UiTree};
use artic_registry::{UiCollection, ValueError};

/// Marks an element's children, as a UI language writes them: they become its logical and visual
/// children, which the tree holds; the field itself holds nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct Children;

/// Marks an element's single content child. It is the only logical child and the first visual
/// child. Extra visual children may follow it, as in a surface's overlay layer.
#[derive(Debug, Default, Clone, Copy)]
pub struct Child;

fn current(tree: &UiTree, parent: NodeId) -> Result<Option<NodeId>, ValueError> {
    let mut logical = tree.children(TreeKind::Logical, parent);
    let content = logical.next();
    if logical.next().is_some() {
        return Err(ValueError::OneChildOnly);
    }
    if content.is_some() && tree.children(TreeKind::Visual, parent).next() != content {
        return Err(ValueError::InvalidChild(LinkError::ChildrenDiffer {
            parent,
        }));
    }
    Ok(content)
}

/// Inserting first is valid in both trees. The first link checks both nodes and all mixed cycles.
fn link_content(tree: &mut UiTree, parent: NodeId, child: NodeId) -> Result<(), LinkError> {
    tree.link(TreeKind::Logical, parent, Some(0), child)?;
    tree.link(TreeKind::Visual, parent, Some(0), child)
}

impl Children {
    /// Makes `child` the last child of `parent` in both trees, moving it from any parent it had.
    ///
    /// # Panics
    ///
    /// When either tree refuses the link: a node not in the tree, or a cycle.
    pub fn add(tree: &mut UiTree, parent: NodeId, child: NodeId) {
        if let Err(error) = tree.link_both(parent, None, child) {
            panic!("{error}");
        }
    }

    /// Makes `child` the child of `parent` at `index` in both trees.
    ///
    /// # Panics
    ///
    /// When either tree refuses the link, `index` out of range in either included.
    pub fn insert(tree: &mut UiTree, parent: NodeId, index: usize, child: NodeId) {
        if let Err(error) = tree.link_both(parent, Some(index), child) {
            panic!("{error}");
        }
    }

    /// Detaches `child` from `parent` in both trees; the node stays allocated.
    ///
    /// # Panics
    ///
    /// When `child` isn't `parent`'s child in both trees.
    pub fn remove(tree: &mut UiTree, parent: NodeId, child: NodeId) {
        if let Err(error) = tree.unlink_both(parent, child) {
            panic!("{error}");
        }
    }
}

impl UiCollection for Children {
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        field(tree, owner).ok_or(ValueError::WrongNode)?;
        tree.link_both(owner, None, child)
            .map_err(ValueError::InvalidChild)
    }
}

impl Child {
    /// The child of `parent`, if it has one.
    #[must_use]
    pub fn get(tree: &UiTree, parent: NodeId) -> Option<NodeId> {
        tree.children(TreeKind::Logical, parent).next()
    }

    /// Replaces the logical child in both trees, keeping it first among the visual children.
    ///
    /// # Panics
    ///
    /// When the logical content is invalid, missing from the first visual position, or the
    /// new child cannot be linked. A failed check preserves the existing links.
    pub fn set(tree: &mut UiTree, parent: NodeId, child: Option<NodeId>) {
        let old = match current(tree, parent) {
            Ok(old) => old,
            Err(error) => panic!("{}", Chain(&error)),
        };
        if child == old {
            return;
        }
        if let Some(child) = child
            && let Err(error) = link_content(tree, parent, child)
        {
            panic!("{error}");
        }
        if let Some(old) = old {
            for kind in TreeKind::ALL {
                tree.detach(kind, old);
            }
        }
    }
}

impl UiCollection for Child {
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        field(tree, owner).ok_or(ValueError::WrongNode)?;
        if current(tree, owner)?.is_some() {
            return Err(ValueError::OneChildOnly);
        }
        link_content(tree, owner, child).map_err(ValueError::InvalidChild)
    }
}
