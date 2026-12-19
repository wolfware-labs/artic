//! Raw input a host reports and the [`InputEvent`] an element receives.
//!
//! A host can build pointer, wheel, key and text events using only these types.
//!
//! ```
//! use artic_core::input::*;
//!
//! let position = PhysicalPoint { x: 200.0, y: 100.0 };
//! let modifiers = Modifiers::default();
//! let pointer = Pointer {
//!     id: PointerId::MOUSE,
//!     kind: PointerKind::Mouse,
//!     phase: PointerPhase::Move,
//!     position,
//!     buttons: PointerButtons::default(),
//!     pressure: None,
//!     tilt: None,
//!     modifiers,
//! };
//! let wheel = PointerWheel {
//!     delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
//!     position,
//!     modifiers,
//! };
//! let key = Key {
//!     logical: KeyValue::Character("a".into()),
//!     physical: Code::KeyA,
//!     state: KeyState::Down,
//!     repeat: false,
//!     modifiers,
//! };
//! let text = TextInput { text: "a".into() };
//! ```

mod key;
mod pointer;

pub use key::{Code, Key, KeyState, KeyValue, Modifiers, NamedKey, TextInput};
pub use pointer::{
    PhysicalPoint, Pointer, PointerButton, PointerButtons, PointerId, PointerKind, PointerPhase,
    PointerWheel, Tilt, WheelDelta,
};

/// One input event delivered to an element, such as a pointer press or a key.
///
/// A placeholder until input routing (M3). It's named apart from [`Event`](crate::event::Event),
/// the field type that declares a node's events.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct InputEvent {}

#[cfg(test)]
mod tests {
    use super::*;
    use static_assertions::assert_impl_all;

    assert_impl_all!(InputEvent: Clone, Default, Send, Sync);
    assert_impl_all!(Code: Clone, Send, Sync);
    assert_impl_all!(Key: Clone, Send, Sync);
    assert_impl_all!(KeyState: Clone, Send, Sync);
    assert_impl_all!(KeyValue: Clone, Send, Sync);
    assert_impl_all!(Modifiers: Clone, Send, Sync);
    assert_impl_all!(NamedKey: Clone, Send, Sync);
    assert_impl_all!(TextInput: Clone, Send, Sync);
    assert_impl_all!(PhysicalPoint: Clone, Send, Sync);
    assert_impl_all!(Pointer: Clone, Send, Sync);
    assert_impl_all!(PointerButton: Clone, Send, Sync);
    assert_impl_all!(PointerButtons: Clone, Send, Sync);
    assert_impl_all!(PointerId: Clone, Send, Sync);
    assert_impl_all!(PointerKind: Clone, Send, Sync);
    assert_impl_all!(PointerPhase: Clone, Send, Sync);
    assert_impl_all!(PointerWheel: Clone, Send, Sync);
    assert_impl_all!(Tilt: Clone, Send, Sync);
    assert_impl_all!(WheelDelta: Clone, Send, Sync);
}
