//! The key press the element tests send as input.

use artic_core::input::{Code, Key, KeyState, KeyValue, Modifiers};
use artic_element::events::KeyEventArgs;

/// The arguments of a press of the `a` key with no modifiers.
pub fn key_down() -> KeyEventArgs {
    KeyEventArgs::new(Key {
        logical: KeyValue::Character("a".into()),
        physical: Code::KeyA,
        state: KeyState::Down,
        repeat: false,
        modifiers: Modifiers::default(),
    })
}
