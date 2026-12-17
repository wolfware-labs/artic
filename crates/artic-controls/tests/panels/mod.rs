use artic_core::Object;
use artic_core::tree::UiTree;
use artic_element::{AccessCx, ElementTypes};
use artic_layout::geometry::Size;
use artic_render::{Color, Command};
use artic_test::layout::Headless;

pub(super) const WINDOW: Size = Size::new(250.0, 200.0);

#[track_caller]
pub(super) fn assert_container(panel: impl Object) {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(panel));
    let types = ElementTypes::from_link_time();
    let element = types
        .element(tree.get(node).expect("a panel"))
        .expect("a registered element");
    let access = element.accessibility(&AccessCx::new(&tree, node, WINDOW));

    assert_eq!(access.role(), accesskit::Role::GenericContainer);
    assert_eq!(access.label(), None);
}

#[track_caller]
pub(super) fn assert_background(panel: impl Object, color: Color) {
    let mut layout = Headless::new();
    let root = layout.add("panel", panel);
    layout.run(root, WINDOW, 1.0);

    assert!(matches!(layout.record(root).as_slice(),
        [Command::Fill { brush, .. }] if *brush == color.into()
    ));
}
