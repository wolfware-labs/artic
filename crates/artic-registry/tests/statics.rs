use artic_registry::{Entries, Registry, StaticInfo, StaticReach, register_static};
use std::any::TypeId;

static WIDE: StaticInfo = StaticInfo::new("app::WIDE", "f32", TypeId::of::<f32>).with_exposed();
static LOCAL: StaticInfo = StaticInfo::new("app::LOCAL", "f32", TypeId::of::<f32>);

register_static!(WIDE);
register_static!(LOCAL);

// Exposure changes visibility without changing the item's identity.
#[test]
fn exposing_an_item_preserves_its_path_and_type() {
    let item = StaticInfo::new(WIDE.rust_path, WIDE.value_type, WIDE.value_type_id);
    assert!(!item.exposed);
    let exposed = item.with_exposed();
    assert!(exposed.exposed);
    assert_eq!(exposed.rust_path, WIDE.rust_path);
    assert_eq!(exposed.value_type, WIDE.value_type);
    assert_eq!((exposed.value_type_id)(), (WIDE.value_type_id)());
}

// Supplying hidden items to the constructor does not grant access to them.
#[test]
fn supplied_items_require_explicit_reach_to_read_hidden_values() {
    let registry = Registry::from_entries(Entries {
        statics: &[&LOCAL],
        ..Default::default()
    })
    .unwrap();
    assert!(registry.static_by_rust_path(LOCAL.rust_path).is_none());
    let all = registry.with_static_reach(StaticReach::Every);
    assert!(std::ptr::eq(
        all.static_by_rust_path(LOCAL.rust_path).unwrap(),
        &LOCAL
    ));
}

// A linked item stays hidden unless exposed or the caller opts in to every item.
#[test]
fn linked_items_only_expose_opted_in_values() {
    let registry = Registry::from_link_time().unwrap();

    assert!(registry.static_by_rust_path("app::LOCAL").is_none());
    assert!(std::ptr::eq(
        registry.static_by_rust_path("app::WIDE").unwrap(),
        &WIDE
    ));
    let all = registry.with_static_reach(StaticReach::Every);
    assert!(std::ptr::eq(
        all.static_by_rust_path("app::LOCAL").unwrap(),
        &LOCAL
    ));
    assert!(std::ptr::eq(
        all.static_by_rust_path("app::WIDE").unwrap(),
        &WIDE
    ));
}
