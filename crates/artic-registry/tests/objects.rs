use artic_core::property::Property;
use artic_core::tree::{NodeId, UiTree};
use artic_macros::UiType;
use artic_registry::{
    ContentInfo, FromUiObject, PropertyInfo, TypeInfo, UiCollection, UiType, ValueError,
};
use std::sync::Arc;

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

#[derive(Debug, Clone, PartialEq)]
struct Pointer(Needle);

impl From<Needle> for Pointer {
    fn from(needle: Needle) -> Self {
        Pointer(needle)
    }
}

impl FromUiObject for Pointer {
    fn objects() -> &'static [&'static TypeInfo] {
        Needle::objects()
    }

    fn from_object(tree: &mut UiTree, object: NodeId) -> Result<Self, ValueError> {
        Needle::from_object(tree, object).map(Self::from)
    }
}

#[derive(Debug, Clone, Default, UiType)]
#[ui(value)]
struct Pointers {
    #[ui(content)]
    items: Vec<Pointer>,
}

// A single accepted type can still be a member of a family.
#[test]
fn a_single_member_family_converts_its_items() {
    let Some(ContentInfo::Collection {
        takes,
        convert_items,
        ..
    }) = Pointers::TYPE_INFO.content
    else {
        panic!("expected a collection")
    };
    let needle = Gauge::TYPE_INFO.property("Needle").unwrap().info;
    assert!(std::ptr::eq(takes().unwrap()[0], (needle.objects)()[0]));
    assert!(convert_items);
    assert!(!needle.convert_object);
    let collection = PropertyInfo::new("Pointer", "pointer", "Pointer")
        .with_objects(Pointer::objects)
        .with_object_conversion();
    assert!(collection.convert_object);
}

// Both collection forms use the concrete item's route, including identity.
#[test]
fn shared_and_owned_items_use_the_same_conversion() {
    fn conversions<T: FromUiObject + Clone>() -> [bool; 2] {
        [Vec::<T>::CONVERT_ITEMS, Arc::<[T]>::CONVERT_ITEMS]
    }
    assert_eq!(conversions::<Needle>(), [false; 2]);
    assert_eq!(conversions::<Pointer>(), [true; 2]);
}
