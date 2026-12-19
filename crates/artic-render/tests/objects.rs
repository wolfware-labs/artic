use artic_core::property::Property;
use artic_core::tree::UiTree;
use artic_macros::UiType;
use artic_registry::{FromUiObject, TypeInfo, UiType, ValueError};
use artic_render::{
    Brush, GradientStop, LinearGradientBrush, RadialGradientBrush, SolidColorBrush,
};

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

/// The registered type of the concrete brush held by each variant.
fn brush_info(brush: &Brush) -> &'static TypeInfo {
    match brush {
        Brush::Solid(_) => SolidColorBrush::TYPE_INFO,
        Brush::Linear(_) => LinearGradientBrush::TYPE_INFO,
        Brush::Radial(_) => RadialGradientBrush::TYPE_INFO,
    }
}

// Each brush variant has a matching entry in the list of accepted objects.
#[test]
fn brush_objects_match_the_variants_in_order() {
    let brushes = [
        Brush::from(SolidColorBrush::default()),
        Brush::from(LinearGradientBrush::default()),
        Brush::from(RadialGradientBrush::default()),
    ];
    let paths = Brush::objects()
        .iter()
        .map(|info| info.rust_path)
        .collect::<Vec<_>>();
    assert_eq!(paths, brushes.map(|brush| brush_info(&brush).rust_path));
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
