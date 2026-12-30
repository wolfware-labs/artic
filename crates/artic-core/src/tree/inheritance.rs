//! How inheritable properties take their value from the nodes above them.
//!
//! A property whose key inherits, such as `FontSize`, follows the same property on its nearest
//! inheritance ancestor that has one, as a field or an attached value: that ancestor's value fills
//! its `Inherited` level. A node's inheritance parent is its logical parent; a node with none whose
//! visual parent is the node recorded as its owner (a template instance's root, built for its
//! control) takes that visual parent, the bridge. Any other visual link is never followed. This
//! file finds the ancestor for every inheritable property of a subtree, and is run again whenever
//! an edit moves the subtree or forms or ends a bridge, so each property follows its new ancestor.
//! Nodes without the property are skipped. Resource lookup, names, routed events and layout are not
//! part of it.
//!
//! It holds no state of its own: it reads the objects, their attached values, both trees' links and
//! the owner column. [`with_property`], the lookup of a node's property by key it walks with, also
//! serves [`UiTree::attached`](super::UiTree::attached).

use crate::object::for_each_property;
use crate::property::{AnyProperty, KeyId};
use crate::tree::attached::AttachedValues;
use crate::tree::hierarchy::Tree;
use crate::tree::objects::Objects;
use crate::tree::{BuildSlot, NodeId};
use std::iter::successors;

/// What an inheritance walk reads: the objects and attached values it sets, both trees' links and
/// the owner column.
#[derive(Clone, Copy)]
pub(super) struct Walk<'a> {
    pub(super) objects: &'a Objects,
    pub(super) attached: &'a AttachedValues,
    pub(super) logical: &'a Tree,
    pub(super) visual: &'a Tree,
    pub(super) slots: &'a [BuildSlot],
}

impl Walk<'_> {
    /// The node `node` inherits from: its logical parent, else its visual parent when that is the
    /// node recorded as its owner, else none.
    pub(super) fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.logical.parent(node).or_else(|| self.bridge(node))
    }

    /// The visual parent of a node with no logical parent, when it is the node's owner.
    pub(super) fn bridge(&self, node: NodeId) -> Option<NodeId> {
        let parent = self.visual.parent(node)?;
        let owner = self.slots.get(node.0.index())?.owner;
        (self.logical.parent(node).is_none() && owner == Some(parent)).then_some(parent)
    }

    pub(super) fn ancestors(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        successors(self.parent(node), move |ancestor| self.parent(*ancestor))
    }

    /// Makes each inheritable property of `root` and its inheritance descendants, fields and
    /// attached values alike, follow its nearest inheritance ancestor.
    pub(super) fn relink(&self, root: NodeId) {
        let mut stack = Vec::new();
        let mut next = Some(root);
        while let Some(node) = next {
            let mut follow = |property: AnyProperty<'_>| {
                if property.inherits() {
                    self.inherit_from_nearest_ancestor(node, property);
                }
            };
            for_each_property(self.objects.object(node), &mut follow);
            self.attached.of(node).for_each(follow);
            stack.extend(self.logical.children(node).iter().rev());
            stack.extend(
                self.visual
                    .children(node)
                    .iter()
                    .rev()
                    .filter(|child| self.bridge(**child) == Some(node)),
            );
            next = stack.pop();
        }
    }

    fn inherit_from_nearest_ancestor(&self, node: NodeId, property: AnyProperty<'_>) {
        let key = property.key_id();
        let followed = self.ancestors(node).find_map(|ancestor| {
            with_property(self.objects, self.attached, ancestor, key, |candidate| {
                property.inherit_from(Some(candidate))
            })
        });
        if followed.is_none() {
            property.inherit_from(None);
        }
    }
}

/// Calls `function` with `node`'s property of the kind `key`: its field of that kind, else its
/// attached value. Returns `None`, without calling it, when the node has neither.
///
/// # Panics
///
/// Panics if `node` is stale.
#[track_caller]
pub(super) fn with_property<R>(
    objects: &Objects,
    attached: &AttachedValues,
    node: NodeId,
    key: KeyId,
    function: impl FnOnce(AnyProperty<'_>) -> R,
) -> Option<R> {
    let mut function = Some(function);
    let mut result = None;
    for_each_property(objects.object(node), |property| {
        if property.key_id() == key
            && let Some(function) = function.take()
        {
            result = Some(function(property));
        }
    });
    match function {
        Some(function) => attached.find(node, key).map(function),
        None => result,
    }
}
