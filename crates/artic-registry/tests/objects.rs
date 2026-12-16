use artic_core::property::Property;
use artic_core::tree::NodeId;
use artic_macros::UiType;
use artic_registry::{FromUiObject, PropertyInfo, UiType};

#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct Needle {
    #[ui]
    length: f32,
}

#[derive(Debug, UiType)]
struct Gauge {
    #[ui]
    needle: Property<Option<Needle>>,
    #[ui]
    label: Property<String>,
    #[ui]
    child: Property<Option<NodeId>>,
}

// An optional property takes the same object as its value type.
#[test]
fn a_value_property_lists_the_type_it_takes() {
    let needle = Gauge::TYPE_INFO.property("Needle").unwrap().info;
    let [item] = (needle.objects)() else {
        panic!("expected one object type");
    };
    assert!(std::ptr::eq(*item, Needle::TYPE_INFO));
}

// Plain fields, text properties and child nodes accept no staged objects.
#[test]
fn only_properties_that_take_values_list_objects() {
    for (ty, name) in [
        (Needle::TYPE_INFO, "Length"),
        (Gauge::TYPE_INFO, "Label"),
        (Gauge::TYPE_INFO, "Child"),
    ] {
        let property = ty.property(name).unwrap().info;
        assert!((property.objects)().is_empty(), "{name}");
    }
}

// A hand-written descriptor takes objects only when it names a conversion.
#[test]
fn a_hand_written_property_can_list_objects() {
    let needle = PropertyInfo::new("Needle", "needle", "Needle");
    assert!((needle.objects)().is_empty());
    let needle = needle.with_objects(Needle::objects);
    assert_eq!((needle.objects)()[0].name, "Needle");
}
