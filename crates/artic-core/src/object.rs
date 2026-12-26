//! The [`Object`] trait that every node type in the tree implements.

use crate::property::{AnyProperty, PropertyVisitor};
use std::any::{Any, TypeId};
use std::fmt::Debug;

/// A value that can be stored as a node in a [`UiTree`](crate::tree::UiTree).
///
/// The tree stores nodes as `Box<dyn Object>`, so every node type has to implement this trait. It
/// bundles the supertraits the tree relies on:
///
/// - [`Any`] lets a `dyn Object` come back as its concrete type, through its own `is`,
///   `downcast_ref`, `downcast_mut` and `downcast`, which
///   [`UiTree::get_as`](crate::tree::UiTree::get_as) and
///   [`UiTree::get_as_mut`](crate::tree::UiTree::get_as_mut) use. Because `Any` requires `'static`,
///   node types can't borrow non-`'static` data.
/// - [`Debug`] lets the tree itself implement `Debug`.
///
/// Its one method, [`visit_properties`](Object::visit_properties), lists the node's
/// [`Property`](crate::property::Property) fields, so the tree can mark the node dirty when one of
/// them changes and make inheritable ones follow the same property on an ancestor along
/// [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent). A node
/// type without properties implements it with an empty body.
///
/// # Examples
///
/// A node without properties needs only the empty `impl`:
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::PropertyVisitor;
/// use artic_core::tree::UiTree;
///
/// #[derive(Debug)]
/// struct Label {
///     text: String,
/// }
///
/// impl Object for Label {
///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
/// }
///
/// let mut tree = UiTree::new();
/// let id = tree.alloc(Box::new(Label { text: "hello".into() }));
///
/// assert_eq!(tree.get_as::<Label>(id).map(|label| label.text.as_str()), Some("hello"));
/// ```
///
/// A node with properties visits each one, and changes to them then mark it dirty:
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::{Affects, PropertyVisitor, Inheritance, Property, PropertyKey};
/// use artic_core::tree::UiTree;
///
/// static FONT_SIZE: PropertyKey<f32> =
///     PropertyKey::new("FontSize", Affects::LAYOUT, Inheritance::Replace);
///
/// #[derive(Debug)]
/// struct TextBlock {
///     font_size: Property<f32>,
/// }
///
/// impl Object for TextBlock {
///     fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
///         visitor.visit(&self.font_size);
///     }
/// }
///
/// let font_size = Property::new(&FONT_SIZE, 12.0);
/// let mut tree = UiTree::new();
/// let id = tree.alloc(Box::new(TextBlock { font_size }));
/// tree.clear_dirty(id, Affects::LAYOUT | Affects::RENDER);
///
/// font_size.set(16.0);
/// assert_eq!(tree.dirty(id), Affects::LAYOUT);
/// ```
pub trait Object: Debug + Any {
    /// Calls `visit` with each of the node's [`Property`](crate::property::Property) fields.
    ///
    /// The tree uses it to connect the properties to their node when the node is allocated, so that
    /// changes mark the node dirty, and to find a property by its key. A node type without
    /// properties implements it with an empty body. It has no default on purpose: a type that has
    /// properties but forgot to visit them would compile and silently never update.
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>);
}

impl dyn Object {
    /// The type id of the concrete object stored in the tree.
    #[must_use]
    pub fn concrete_type_id(&self) -> TypeId {
        (self as &dyn Any).type_id()
    }

    /// Whether the object is a `T`.
    #[must_use]
    pub fn is<T: Object>(&self) -> bool {
        (self as &dyn Any).is::<T>()
    }

    /// The object as a `T`, or `None` when it's of another type.
    #[must_use]
    pub fn downcast_ref<T: Object>(&self) -> Option<&T> {
        (self as &dyn Any).downcast_ref()
    }

    /// The object as a mutable `T`, or `None` when it's of another type.
    #[must_use]
    pub fn downcast_mut<T: Object>(&mut self) -> Option<&mut T> {
        (self as &mut dyn Any).downcast_mut()
    }

    /// The object as a `T`, or the object itself when it's of another type, so the caller can try
    /// the next one, as a type that takes several kinds of object does.
    ///
    /// # Errors
    ///
    /// The object, unchanged, when it isn't a `T`.
    pub fn downcast<T: Object>(self: Box<Self>) -> Result<Box<T>, Box<dyn Object>> {
        if !self.is::<T>() {
            return Err(self);
        }
        let object: Box<dyn Any> = self;
        Ok(object
            .downcast()
            .expect("checked above that the object is a `T`"))
    }
}

/// Calls `action` with each property `object` lists.
pub(crate) fn for_each_property(object: &dyn Object, mut action: impl FnMut(AnyProperty<'_>)) {
    object.visit_properties(&mut PropertyVisitor::new(&mut action));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Stop(f32);

    impl Object for Stop {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }

    #[derive(Debug)]
    struct Other;

    impl Object for Other {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }

    // A boxed object identifies its concrete type even through the trait object.
    #[test]
    fn concrete_type_id_identifies_the_boxed_node() {
        let stop: Box<dyn Object> = Box::new(Stop(0.5));

        assert_eq!(stop.concrete_type_id(), TypeId::of::<Stop>());
        assert_ne!(stop.concrete_type_id(), TypeId::of::<dyn Object>());
    }

    // An object of the type asked for comes out as that type, and one of another type comes back
    // whole, so the caller can try the next type.
    #[test]
    fn downcast_gives_back_an_object_of_another_type() {
        let stop: Box<dyn Object> = Box::new(Stop(0.5));
        let other: Box<dyn Object> = Box::new(Other);

        assert!(stop.is::<Stop>() && !stop.is::<Other>());
        assert_eq!(stop.downcast::<Stop>().ok(), Some(Box::new(Stop(0.5))));
        let other = other.downcast::<Stop>().expect_err("not a Stop");
        assert!(other.is::<Other>());
    }

    // A borrowed object comes out as the type asked for, and as `None` when it's of another type.
    #[test]
    fn downcast_ref_and_mut_give_none_for_another_type() {
        let mut stop: Box<dyn Object> = Box::new(Stop(0.5));

        assert_eq!(stop.downcast_ref::<Stop>(), Some(&Stop(0.5)));
        assert!(stop.downcast_ref::<Other>().is_none());
        assert!(stop.downcast_mut::<Other>().is_none());
        if let Some(stop) = stop.downcast_mut::<Stop>() {
            stop.0 = 1.0;
        }
        assert_eq!(stop.downcast_ref::<Stop>(), Some(&Stop(1.0)));
    }
}
