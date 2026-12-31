//! Link only the generated card, which names no item or type from the fixture controls.

use artic_registry::Registry;

/// The compiled card, isolated from the fixture app's other views.
pub mod card {
    include!(concat!(env!("OUT_DIR"), "/views/src/views/card.rs"));
}

// The control crate the map names is linked through the generated `use` line alone.
#[test]
fn named_crate_is_linked() {
    let registry = Registry::from_link_time().expect("no duplicate types");
    assert!(
        registry
            .type_by_rust_path("artic_xaml_compiler_fixture_controls::Gauge")
            .is_some()
    );
}
