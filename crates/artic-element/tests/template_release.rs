// Release builds refuse bad templates without panicking. Run with
// cargo test --locked --release -p artic-element --test template_release.

#![cfg(not(debug_assertions))]

#[path = "common/template_cleanup.rs"]
mod cleanup;
#[path = "common/template.rs"]
mod controls;
#[path = "common/template_limits.rs"]
mod limits;

use artic_element::ControlTemplate;
use controls::*;
use pretty_assertions::assert_eq;

// A missing required part leaves the hook without a handle.
#[test]
fn required_part_missing_is_none() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(unnamed), true);

    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(chip.get(&tree).required.get(), None);
}

// Neither lookup hands out the wrong type of handle.
#[test]
fn wrong_type_part_is_none() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(wrong_type), true);

    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(chip.get(&tree).optional.get(), None);
    assert_eq!(chip.get(&tree).required.get(), None);
}
