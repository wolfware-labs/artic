#![allow(dead_code, reason = "each test binary uses part of it")]

use artic_core::Object;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{AccessCx, ElementTypes};
use artic_layout::geometry::Size;
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use pretty_assertions::assert_eq;

const AREA: Size = Size::new(250.0, 200.0);

/// The accessibility node a registered element gives for `node`, described at 10 by 10.
#[track_caller]
pub(super) fn access_node(tree: &UiTree, node: NodeId) -> accesskit::Node {
    let types = ElementTypes::from_link_time();
    let element = types
        .element(tree.get(node).expect("a live node"))
        .expect("a registered element");
    element.accessibility(&AccessCx::new(tree, node, Size::new(10.0, 10.0)))
}

/// Checks that a registered element is a generic container without a label.
#[track_caller]
pub(super) fn assert_container(element: impl Object) {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(element));
    let access = access_node(&tree, node);

    assert_eq!(access.role(), accesskit::Role::GenericContainer);
    assert_eq!(access.label(), None);
}

/// Checks that the panel draws one fill in the chosen color.
#[track_caller]
pub(super) fn assert_background(panel: impl Object, color: Color) {
    let mut layout = Headless::new();
    let root = layout.add("panel", panel);
    layout.run(root, AREA, 1.0);
    let commands = layout.record(root);

    assert!(
        matches!(commands.as_slice(), [Command::Fill { brush, .. }] if *brush == color.into()),
        "{commands:?}"
    );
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
