use artic_core::Object;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{AccessCx, ElementTypes};
use artic_layout::geometry::Size;
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use pretty_assertions::assert_eq;

pub(super) const WINDOW: Size = Size::new(250.0, 200.0);

/// Checks that the registered panel groups children without a label.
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

/// Checks that the panel draws one fill in the chosen color.
#[track_caller]
pub(super) fn assert_background(panel: impl Object, color: Color) {
    let mut layout = Headless::new();
    let root = layout.add("panel", panel);
    layout.run(root, WINDOW, 1.0);

    assert!(matches!(layout.record(root).as_slice(),
        [Command::Fill { brush, .. }] if *brush == color.into()
    ));
}

/// Checks the last size the parent offered a fixed leaf.
#[track_caller]
pub(super) fn assert_offered(layout: &mut Headless, child: NodeId, expected: Size) {
    let label = layout.label(child);
    let leaf = layout.tree().get_as::<Fixed>(child).expect("a fixed leaf");
    assert_eq!(leaf.offered(), Some(expected), "{label}");
}

/// A sequence of fixed leaves labeled by index for invariant failures.
pub(super) fn leaves(layout: &mut Headless, sizes: &[(f32, f32)]) -> Vec<NodeId> {
    sizes
        .iter()
        .enumerate()
        .map(|(index, &(width, height))| {
            layout.add(&format!("child {index}"), Fixed::new(width, height))
        })
        .collect()
}
