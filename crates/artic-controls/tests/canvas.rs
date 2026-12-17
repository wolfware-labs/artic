use artic_controls::Canvas;
use artic_core::tree::UiTree;
use artic_element::{AccessCx, Element};
use artic_layout::geometry::Size;
use artic_registry::{AttachedTarget, UiType};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use pretty_assertions::assert_eq;

const WINDOW: Size = Size::new(400.0, 200.0);

// A child starts with no offset on any edge.
#[test]
fn offsets_are_unset_by_default() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 30.0));
    layout.parent("canvas", Canvas::default(), &[child]);
    let tree = layout.tree();

    assert_eq!(Canvas::left(tree, child), None);
    assert_eq!(Canvas::top(tree, child), None);
    assert_eq!(Canvas::right(tree, child), None);
    assert_eq!(Canvas::bottom(tree, child), None);
}

// Each offset is valid only on a child of the canvas in a view.
#[test]
fn offsets_are_attached_to_children() {
    for name in ["Left", "Top", "Right", "Bottom"] {
        let offset = Canvas::TYPE_INFO.attached_property(name).expect(name);
        assert_eq!(offset.target, AttachedTarget::ChildrenOfOwner, "{name}");
    }
}

// The canvas groups children without a label.
#[test]
fn canvas_accesskit_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Canvas::default()));
    let canvas = tree.get_as::<Canvas>(node).expect("canvas");
    let access = canvas.accessibility(&AccessCx::new(&tree, node, WINDOW));

    assert_eq!(access.role(), accesskit::Role::GenericContainer);
    assert_eq!(access.label(), None);
}

// A canvas draws one fill in its background color.
#[test]
fn canvas_draws_its_background() {
    let mut layout = Headless::new();
    let canvas = Canvas::default();
    let color = Color::rgb(12, 34, 56);
    canvas.panel.background.set(Some(color.into()));
    let root = layout.add("canvas", canvas);

    layout.run(root, WINDOW, 1.0);

    assert!(matches!(layout.record(root).as_slice(),
        [Command::Fill { brush, .. }] if *brush == color.into()
    ));
}

// Even a child larger than the window contributes nothing to the canvas's desired size.
#[test]
fn desired_size_is_zero() {
    let mut layout = Headless::new();
    let child = layout.add("large", Fixed::new(500.0, 300.0));
    let root = layout.parent("canvas", Canvas::default(), &[child]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::ZERO);
    layout.assert_desired(child, Size::new(500.0, 300.0));
}

// The window constrains neither axis of any child.
#[test]
fn children_are_measured_with_infinite_size() {
    let mut layout = Headless::new();
    let children = ["first", "second"].map(|name| layout.add(name, Fixed::new(50.0, 30.0)));
    let root = layout.parent("canvas", Canvas::default(), &children);

    layout.run(root, WINDOW, 1.0);

    for child in children {
        let fixed = layout.tree().get_as::<Fixed>(child).expect("fixed child");
        assert_eq!(fixed.offered(), Some(Size::INFINITY));
    }
}
