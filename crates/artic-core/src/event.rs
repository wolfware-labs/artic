//! Events a node raises for handlers to react to.

use std::fmt::{Debug, Formatter, Result};
use std::marker::PhantomData;

/// The identity of an event kind, given by the address of its static descriptor.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct EventKey(*const ());

impl EventKey {
    /// Returns the key for `descriptor`. Two keys are equal when they name the same static.
    ///
    /// Give each event its own `static`. A `const` is copied at each use and has no single address.
    /// The descriptor must have nonzero size, since zero-sized statics can share an address.
    /// Give it interior mutability to prevent Rust from promoting a `const` to a `&'static`
    /// reference.
    #[must_use]
    pub fn of<T>(descriptor: &'static T) -> EventKey {
        EventKey(std::ptr::from_ref(descriptor).cast())
    }
}

/// An event a node raises, whose handlers receive arguments of type `A`.
///
/// An `Event<A>` field declares the event for UI languages. Handlers subscribe and callers
/// raise the event through a routed event descriptor. Linking the field to its descriptor
/// comes with #82.
///
/// # Examples
///
/// ```
/// use artic_core::event::Event;
///
/// #[derive(Debug)]
/// struct PointerArgs;
///
/// let pressed: Event<PointerArgs> = Event::default();
/// ```
pub struct Event<A>(PhantomData<fn(&A)>);

impl<A> Default for Event<A> {
    fn default() -> Self {
        Event(PhantomData)
    }
}

impl<A> Debug for Event<A> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str("Event")
    }
}
