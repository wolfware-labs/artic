use artic_registry::{AttachedPropertyInfo, AttachedTarget, PropertyInfo};

// Ordinary and attached descriptors refuse null unless their declaration opts in.
#[test]
fn only_descriptors_marked_nullable_take_null() {
    let width = || PropertyInfo::new("Width", "width", "Option<f32>");
    let attached_width = || AttachedPropertyInfo::new("Width", "Option<f32>", AttachedTarget::Any);

    assert!(!width().nullable);
    assert!(width().with_nullable().nullable);
    assert!(!attached_width().nullable);
    assert!(attached_width().with_nullable().nullable);
}
