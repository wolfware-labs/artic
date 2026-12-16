//! A test-only owner for checking attached properties on children of an app-defined type.

use artic_element::Children;
use artic_macros::UiType;

/// Holds children, each placed in the slot its attached `Dock.Slot` gives.
#[derive(Debug, UiType)]
#[ui(attached(name = "Slot", ty = usize, target = children))]
pub struct Dock {
    /// The children.
    #[ui(content)]
    pub children: Children,
}
