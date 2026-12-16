use artic_registry::{Registry, StaticInfo, StaticReach, register_static};
use std::any::TypeId;

static WIDE: StaticInfo = StaticInfo::new("app::WIDE", "f32", TypeId::of::<f32>).with_exposed();
static LOCAL: StaticInfo = StaticInfo::new("app::LOCAL", "f32", TypeId::of::<f32>);

register_static!(WIDE);
register_static!(LOCAL);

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
