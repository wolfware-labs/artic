use crate::property::{Affects, Precedence, Property, PropertyKey};
use crate::reactive::{SignalId, has_sink, sink};
use std::any::Any;
use std::fmt::{self, Debug, Formatter};
use std::rc::Rc;

/// The identity of a property kind: the address of its [`PropertyKey`] static.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub(crate) struct KeyId(*const ());

impl KeyId {
    /// Returns the identity of `key`.
    pub(crate) fn of<T>(key: &'static PropertyKey<T>) -> KeyId {
        KeyId(std::ptr::from_ref(key).cast())
    }
}

/// What [`Object::visit_properties`](crate::Object::visit_properties) lists a node's properties
/// to: call [`visit`](PropertyVisitor::visit) with each one.
///
/// The tree makes one to connect a node's properties to the node, to find a property by key and
/// to free them with the node. What it does with each property stays inside artic-core.
pub struct PropertyVisitor<'a>(&'a mut (dyn FnMut(AnyProperty<'_>) + 'a));

impl<'a> PropertyVisitor<'a> {
    /// A visitor that calls `action` with each property.
    pub(crate) fn new(action: &'a mut (dyn FnMut(AnyProperty<'_>) + 'a)) -> PropertyVisitor<'a> {
        PropertyVisitor(action)
    }

    /// Lists `property`, one of the node's own. Its value implements [`Debug`] so a read-only
    /// visitor can inspect it without knowing its type.
    ///
    /// # Panics
    ///
    /// When the tree adds the node, if `property` is already listed by another node: a property
    /// belongs to one node, which disposes it when it's freed.
    pub fn visit<T>(&mut self, property: &Property<T>)
    where
        T: PartialEq + Debug + 'static,
    {
        (self.0)(AnyProperty(property));
    }
}

impl Debug for PropertyVisitor<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PropertyVisitor")
            .finish_non_exhaustive()
    }
}

/// Read-only access to one property listed by
/// [`UiTree::visit_properties`](crate::tree::UiTree::visit_properties).
/// Reading its value or source does not subscribe the running observer.
#[derive(Debug, Clone, Copy)]
pub struct PropertyView<'a> {
    property: AnyProperty<'a>,
    attached: bool,
}

impl<'a> PropertyView<'a> {
    /// A view of a listed property and whether the node stores it as an attached value.
    pub(crate) fn new(property: AnyProperty<'a>, attached: bool) -> Self {
        Self { property, attached }
    }

    /// The name declared by the property's key.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.property.name()
    }

    /// The level supplying the effective value.
    #[must_use]
    pub fn source(&self) -> Precedence {
        self.property.source()
    }

    /// Whether the node stores this property as an attached value.
    #[must_use]
    pub fn is_attached(&self) -> bool {
        self.attached
    }

    /// Calls `read` with the effective value for debug formatting.
    pub fn with_value(&self, mut read: impl FnMut(&dyn Debug)) {
        self.property.with_value(&mut read);
    }

    /// Clones the effective value if the property holds a `T`.
    #[must_use]
    pub fn value<T: Clone + 'static>(&self) -> Option<T> {
        self.property
            .downcast::<T>()
            .map(|p| p.with_untracked(T::clone))
    }
}

/// One of a node's properties without its value type, as the tree sees it through a
/// [`PropertyVisitor`].
#[derive(Clone, Copy)]
pub(crate) struct AnyProperty<'a>(&'a dyn Erased);

impl<'a> AnyProperty<'a> {
    /// Erases the value type of `property`.
    pub(crate) fn new(property: &'a dyn Erased) -> AnyProperty<'a> {
        AnyProperty(property)
    }

    /// The name declared by the property's key.
    pub(crate) fn name(self) -> &'static str {
        self.0.name()
    }

    /// The level supplying the effective value.
    pub(crate) fn source(self) -> Precedence {
        self.0.source()
    }

    /// Reads the effective value without subscribing the running observer.
    pub(crate) fn with_value(self, read: &mut dyn FnMut(&dyn Debug)) {
        self.0.with_value(read);
    }

    /// The identity of the property's kind.
    pub(crate) fn key_id(self) -> KeyId {
        self.0.key_id()
    }

    /// The property as a `Property<T>`, or `None` if its value isn't a `T`.
    pub(crate) fn downcast<T: 'static>(self) -> Option<&'a Property<T>> {
        self.0.as_any().downcast_ref()
    }

    /// Whether the property's kind inherits along
    /// [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent).
    pub(crate) fn inherits(self) -> bool {
        self.0.inherits()
    }

    /// The id of the property's signal: two handles to one property share it.
    pub(crate) fn id(self) -> SignalId {
        self.0.id()
    }

    /// Whether a node in a tree already lists the property.
    ///
    /// # Panics
    ///
    /// If the property was disposed, as any read of it does.
    pub(crate) fn is_listed(self) -> bool {
        self.0.is_listed()
    }

    /// The stages a change to the property's effective value affects.
    pub(crate) fn affects(self) -> Affects {
        self.0.affects()
    }

    /// Gives the property a sink that calls `mark` when its effective value changes, by a write to
    /// it or to a source it inherits from. The sink lives as long as the property.
    pub(crate) fn sink(self, mark: impl Fn() + 'static) {
        self.0.sink(Rc::new(mark));
    }

    /// Makes the property's `Inherited` level follow `source`, a property of the same kind on a
    /// ancestor along [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent), or
    /// stop following anything when `source` is `None`. The tree calls it when
    /// the node moves; a property of another kind is ignored.
    pub(crate) fn inherit_from(self, source: Option<AnyProperty<'_>>) {
        self.0.inherit_from(source);
    }

    /// Frees the property's reactive state. The tree calls it when it frees the property's node,
    /// after which the property must not be read.
    pub(crate) fn dispose(self) {
        self.0.dispose();
    }
}

impl Debug for AnyProperty<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(self.0, formatter)
    }
}

impl Debug for dyn Erased + '_ {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("AnyProperty")
            .field(&self.key_id())
            .finish()
    }
}

/// A [`Property`] without its value type: what [`AnyProperty`] points at, and what the tree stores
/// a node's attached values as. Each method backs the `AnyProperty` method of the same name.
/// `Property<T>` is its only implementor and `as_any` returns the property itself, which is what
/// [`AnyProperty::downcast`] relies on.
pub(crate) trait Erased {
    fn name(&self) -> &'static str;
    fn source(&self) -> Precedence;
    fn with_value(&self, read: &mut dyn FnMut(&dyn Debug));
    fn key_id(&self) -> KeyId;
    fn as_any(&self) -> &dyn Any;
    fn inherits(&self) -> bool;
    fn id(&self) -> SignalId;
    fn is_listed(&self) -> bool;
    fn affects(&self) -> Affects;
    fn sink(&self, mark: Rc<dyn Fn()>);
    fn inherit_from(&self, source: Option<AnyProperty<'_>>);
    fn dispose(&self);
}

impl<T> Erased for Property<T>
where
    T: PartialEq + Debug + 'static,
{
    fn name(&self) -> &'static str {
        self.key().name()
    }

    fn source(&self) -> Precedence {
        self.0
            .with_untracked(|state| state.levels.effective_source())
    }

    fn with_value(&self, read: &mut dyn FnMut(&dyn Debug)) {
        self.with_untracked(|value| read(value));
    }

    fn key_id(&self) -> KeyId {
        KeyId::of(self.key())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn inherits(&self) -> bool {
        self.key().inherits()
    }

    fn id(&self) -> SignalId {
        self.0.id()
    }

    fn is_listed(&self) -> bool {
        self.0.ensure_alive();
        has_sink(self.0.id())
    }

    fn affects(&self) -> Affects {
        self.key().affects()
    }

    fn sink(&self, mark: Rc<dyn Fn()>) {
        sink(self.0.id(), mark);
    }

    fn inherit_from(&self, source: Option<AnyProperty<'_>>) {
        self.follow(source.and_then(AnyProperty::downcast).copied());
    }

    fn dispose(&self) {
        Property::dispose(*self);
    }
}
