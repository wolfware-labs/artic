use crate::Object;
use crate::tree::{NodeId, UiTree};
use std::any::TypeId;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// A [`NodeId`] that knows its node's type, as [`UiTree::alloc_typed`] and generated `build`
/// methods return it.
///
/// It is `Copy` and the size of a `NodeId`. Every method needs the tree, so a handle can be kept
/// and sent anywhere a `NodeId` can. Using a handle whose node was freed is a bug and panics, as
/// disposed signals do; [`try_get`](Handle::try_get) is for code that expects nodes to go away.
pub struct Handle<T> {
    id: NodeId,
    node_type: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    pub(super) const fn new(id: NodeId) -> Self {
        Self {
            id,
            node_type: PhantomData,
        }
    }

    /// The untyped id.
    #[must_use]
    pub const fn id(self) -> NodeId {
        self.id
    }
}

impl<T: Object> Handle<T> {
    /// The node.
    ///
    /// # Panics
    ///
    /// If the node was freed.
    #[must_use]
    pub fn get(self, tree: &UiTree) -> &T {
        self.try_get(tree).expect("the handle's node was freed")
    }

    /// The node, mutably.
    ///
    /// # Panics
    ///
    /// If the node was freed.
    #[must_use]
    pub fn get_mut(self, tree: &mut UiTree) -> &mut T {
        tree.get_as_mut(self.id)
            .expect("the handle's node was freed")
    }

    /// The node, or `None` if it was freed.
    #[must_use]
    pub fn try_get(self, tree: &UiTree) -> Option<&T> {
        tree.get_as(self.id)
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T> Eq for Handle<T> {}

impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T> Debug for Handle<T> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Handle").field(&self.id).finish()
    }
}

impl<T> From<Handle<T>> for NodeId {
    fn from(handle: Handle<T>) -> NodeId {
        handle.id
    }
}

/// A node's id and concrete type, recorded together by [`UiTree::typed`].
///
/// Only the tree creates these tokens. A token can give out a [`Handle`] while the tree is
/// borrowed elsewhere. It does not keep the node alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypedNode {
    id: NodeId,
    type_id: TypeId,
}

impl TypedNode {
    pub(super) const fn new(id: NodeId, type_id: TypeId) -> Self {
        Self { id, type_id }
    }

    /// The node's id.
    #[must_use]
    pub const fn id(self) -> NodeId {
        self.id
    }

    /// The concrete type of the object the tree found at this id.
    #[must_use]
    pub fn type_id(self) -> TypeId {
        self.type_id
    }

    /// A handle to the node if its recorded type is `T`, or `None` otherwise.
    ///
    /// Use [`Handle::try_get`] if the node may have been freed since the lookup.
    #[must_use]
    pub fn handle<T: Object>(self) -> Option<Handle<T>> {
        (self.type_id == TypeId::of::<T>()).then(|| Handle::new(self.id))
    }
}
