//! How a UI language's runtime loader writes a property without naming its value type ([loader
//! values design](https://github.com/wolfware-labs/artic/blob/main/docs/design/loader-values.md)).

use crate::{StaticInfo, ValueError};
use artic_core::property::{Precedence, Property, PropertyKey};
use artic_core::tree::{NodeId, UiTree};

/// The functions that write one property. Their signatures name no value type and their bodies are
/// typed: `#[derive(UiType)]` and `#[derive(UiProperties)]` write them for each property, and each
/// finds its property on the node by its key, so a property of a group is written the same way on
/// every type that holds the group.
///
/// A caller may write a property before or after the node is linked to its parent or children.
///
/// A property is found as the node's field of that key, or else its attached value of that key, as
/// [`UiTree::property`] finds it, so an access whose key is an attached key, such as a group's
/// property that shares one, also writes a node that holds the attached value.
///
/// An attached property's access writes the node's attached value of the owner's key, created
/// the first time, as [`UiTree::attached_property`] does, or the node's field that shares the key.
/// Its `clear` empties `level` of a value the node holds, and stores nothing on a node that holds
/// none. Both refuse a node no longer in the tree with [`ValueError::WrongNode`].
///
/// A compiled view never calls them: it sets each property through its typed builder method.
///
/// # Panics
///
/// An entry that reaches the property panics when given a level no caller sets directly:
/// `Precedence::Inherited`, which the tree fills, and for `clear` also `Precedence::Default`, which
/// a property always has, as [`Property::set_at`] and [`Property::clear`] do. One that refuses its
/// value first returns the error instead. A loader passes `Local` or `StyleSetter`.
#[derive(Debug)]
pub struct PropertyAccess {
    /// Parses `text` with [`Written::from_text`](crate::Written::from_text) and sets the value at
    /// `level`. The default parser is `FromStr`. For a `Property<Option<V>>` it parses a `V`.
    pub set_text: fn(&mut UiTree, NodeId, &str, Precedence) -> Result<(), ValueError>,
    /// Sets a node as the value, for a property that holds one, such as `Property<NodeId>` or
    /// `Property<Option<NodeId>>`. A property of another value type refuses it with
    /// [`ValueError::WrongType`].
    pub set_node: fn(&mut UiTree, NodeId, NodeId, Precedence) -> Result<(), ValueError>,
    /// Converts a staged object with the value type's [`FromUiObject`](crate::FromUiObject) and
    /// sets it, taking the object out of the tree whether or not it converts. An object that isn't
    /// a staged value is refused with [`ValueError::NotStaged`] and the tree untouched. A property
    /// whose value type isn't taken from an object refuses it with [`ValueError::WrongType`].
    pub set_object: fn(&mut UiTree, NodeId, NodeId, Precedence) -> Result<(), ValueError>,
    /// Sets `None` at `level`, for a `Property<Option<T>>`. A property of another value type
    /// refuses it with [`ValueError::NotNullable`].
    pub set_null: fn(&mut UiTree, NodeId, Precedence) -> Result<(), ValueError>,
    /// Clones an item's value into the property at `level`. A missing getter or one that returns
    /// another type gives [`ValueError::WrongType`] without touching the tree.
    pub set_static:
        fn(&mut UiTree, NodeId, &'static StaticInfo, Precedence) -> Result<(), ValueError>,
    /// Empties `level`, when a style stops matching or a reload removes the value.
    pub clear: fn(&mut UiTree, NodeId, Precedence) -> Result<(), ValueError>,
}

/// `node`'s property of the kind `key`, or [`ValueError::WrongNode`] when the node has none or is
/// no longer in the tree.
pub(crate) fn property_of<T>(
    tree: &UiTree,
    node: NodeId,
    key: &'static PropertyKey<T>,
) -> Result<Property<T>, ValueError>
where
    T: PartialEq + 'static,
{
    live(tree, node)?;
    tree.property(node, key).ok_or(ValueError::WrongNode)
}

/// [`ValueError::WrongNode`] when `node` is no longer in the tree.
pub(crate) fn live(tree: &UiTree, node: NodeId) -> Result<(), ValueError> {
    if tree.contains(node) {
        Ok(())
    } else {
        Err(ValueError::WrongNode)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::collection::tests::Leaf;

    /// What the loader would do with a property of a registry test: nothing, since those tests
    /// never load a view.
    pub(crate) static UNWRITTEN: PropertyAccess = PropertyAccess {
        set_text: |_, _, _, _| Err(ValueError::WrongNode),
        set_node: |_, _, _, _| Err(ValueError::WrongNode),
        set_object: |_, _, _, _| Err(ValueError::WrongNode),
        set_static: |_, _, _, _| Err(ValueError::WrongNode),
        set_null: |_, _, _| Err(ValueError::WrongNode),
        clear: |_, _, _| Err(ValueError::WrongNode),
    };

    // The registry tests' hand-written properties refuse every write, so a test that reached the
    // loader by mistake would fail instead of writing a node.
    #[test]
    fn the_test_access_refuses_every_write() {
        let mut tree = UiTree::new();
        let node = tree.alloc(Box::new(Leaf));

        assert_eq!(
            (UNWRITTEN.set_text)(&mut tree, node, "1", Precedence::Local),
            Err(ValueError::WrongNode)
        );
        assert_eq!(
            (UNWRITTEN.set_node)(&mut tree, node, node, Precedence::Local),
            Err(ValueError::WrongNode)
        );
        assert_eq!(
            (UNWRITTEN.set_object)(&mut tree, node, node, Precedence::Local),
            Err(ValueError::WrongNode)
        );
        assert_eq!(
            (UNWRITTEN.set_null)(&mut tree, node, Precedence::Local),
            Err(ValueError::WrongNode)
        );
        static ITEM: StaticInfo = StaticInfo::new("app::SIZE", "f32", std::any::TypeId::of::<f32>);
        assert_eq!(
            (UNWRITTEN.set_static)(&mut tree, node, &ITEM, Precedence::Local),
            Err(ValueError::WrongNode)
        );
        assert_eq!(
            (UNWRITTEN.clear)(&mut tree, node, Precedence::Local),
            Err(ValueError::WrongNode)
        );
    }
}
