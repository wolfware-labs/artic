use artic_core::property::Property;
use artic_core::tree::UiTree;
use artic_macros::UiType;
use artic_registry::{FromUiObject, UiType, ValueError};
use artic_render::{Brush, GradientStop};

#[derive(Debug, UiType)]
struct Panel {
    #[ui]
    background: Property<Option<Brush>>,
}

// A brush property offers the three kinds of paint to the checker.
#[test]
fn background_takes_each_kind_of_brush() {
    let background = Panel::TYPE_INFO.property("Background").unwrap().info;
    assert!(background.convert_object);
    assert_eq!(
        (background.objects)()
            .iter()
            .map(|ty| ty.name)
            .collect::<Vec<_>>(),
        [
            "SolidColorBrush",
            "LinearGradientBrush",
            "RadialGradientBrush"
        ]
    );
}

// Every listed brush kind converts, and a gradient stop is never a brush on its own.
#[test]
fn brush_converts_each_listed_type_and_refuses_a_stop() {
    let mut tree = UiTree::new();
    for info in Brush::objects() {
        let object = info.new.unwrap()(&mut tree);
        Brush::from_object(&mut tree, object).unwrap();
        assert!(tree.is_empty());
    }
    let stop = GradientStop::TYPE_INFO.new.unwrap()(&mut tree);
    assert!(matches!(
        Brush::from_object(&mut tree, stop),
        Err(ValueError::WrongType {
            expected: "Brush",
            ..
        })
    ));
    assert!(tree.is_empty());
}
