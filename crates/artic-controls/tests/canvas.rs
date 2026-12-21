use artic_controls::Canvas;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{AccessCx, ElementTypes, Visibility};
use artic_layout::geometry::{Rect, Size};
use artic_registry::{AttachedTarget, UiType};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless, Invariants, Stack, strategy};
use pretty_assertions::assert_eq;
use proptest::prelude::*;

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
    let types = ElementTypes::from_link_time();
    let element = types
        .element(tree.get(node).expect("a canvas"))
        .expect("an element");
    let access = element.accessibility(&AccessCx::new(&tree, node, WINDOW));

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

/// Checks the position and natural size of a child with the given offsets.
#[track_caller]
fn assert_position(set: impl FnOnce(&mut UiTree, NodeId), x: f32, y: f32) {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 30.0));
    let root = layout.parent("canvas", Canvas::default(), &[child]);
    set(layout.tree(), child);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(x, y, 50.0, 30.0));
}

// Without offsets the child starts at the origin and keeps its natural size.
#[test]
fn unset_offsets_place_at_origin_at_natural_size() {
    assert_position(|_, _| {}, 0.0, 0.0);
}

// Left sets the distance from the left edge.
#[test]
fn left_alone() {
    assert_position(
        |tree, child| Canvas::set_left(tree, child, Some(20.0)),
        20.0,
        0.0,
    );
}

// Top sets the distance from the top edge.
#[test]
fn top_alone() {
    assert_position(
        |tree, child| Canvas::set_top(tree, child, Some(10.0)),
        0.0,
        10.0,
    );
}

// Right leaves 20 units between the child's right edge and the canvas's.
#[test]
fn right_alone() {
    assert_position(
        |tree, child| Canvas::set_right(tree, child, Some(20.0)),
        330.0,
        0.0,
    );
}

// Bottom leaves 10 units below the child.
#[test]
fn bottom_alone() {
    assert_position(
        |tree, child| Canvas::set_bottom(tree, child, Some(10.0)),
        0.0,
        160.0,
    );
}

// A left offset of zero still takes precedence over a right offset.
#[test]
fn left_wins_over_right() {
    assert_position(
        |tree, child| {
            Canvas::set_left(tree, child, Some(0.0));
            Canvas::set_right(tree, child, Some(20.0));
        },
        0.0,
        0.0,
    );
}

// Setting both vertical offsets keeps the top offset and the child's height.
#[test]
fn top_wins_over_bottom() {
    assert_position(
        |tree, child| {
            Canvas::set_top(tree, child, Some(15.0));
            Canvas::set_bottom(tree, child, Some(20.0));
        },
        0.0,
        15.0,
    );
}

// A negative offset can move the child outside. Two huge subtractions saturate.
#[test]
fn negative_and_huge_offsets_stay_finite() {
    let mut layout = Headless::new();
    let child = layout.add("wide", Fixed::new(f32::MAX, 30.0));
    let root = layout.parent("canvas", Canvas::default(), &[child]);
    Canvas::set_top(layout.tree(), child, Some(-10.0));
    Canvas::set_right(layout.tree(), child, Some(f32::MAX));

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(f32::MIN, -10.0, f32::MAX, 30.0));
}

// A non-finite start lets the end win. A non-finite offset alone leaves the origin.
#[test]
fn non_finite_offsets_count_as_unset() {
    assert_position(
        |tree, child| {
            Canvas::set_left(tree, child, Some(f32::NAN));
            Canvas::set_right(tree, child, Some(10.0));
            Canvas::set_top(tree, child, Some(f32::INFINITY));
        },
        340.0,
        0.0,
    );
    assert_position(
        |tree, child| Canvas::set_bottom(tree, child, Some(f32::NEG_INFINITY)),
        0.0,
        0.0,
    );
}

// A collapsed child has no measurement or rectangle and leaves its neighbor in place.
#[test]
fn collapsed_children_are_skipped() {
    let mut layout = Headless::new();
    let hidden = Canvas::default();
    hidden.appearance.visibility.set(Visibility::Collapsed);
    let first = layout.add("hidden", hidden);
    let child = layout.add("visible", Fixed::new(50.0, 30.0));
    let root = layout.parent("canvas", Canvas::default(), &[first, child]);
    Canvas::set_top(layout.tree(), child, Some(10.0));

    layout.run(root, WINDOW, 1.0);

    assert_eq!(layout.manager().desired(first), None);
    assert_eq!(layout.manager().rect(first), None);
    layout.assert_rect(child, Rect::new(0.0, 10.0, 50.0, 30.0));
}

proptest! {
    // Cached placement after a left offset change agrees with a fresh layout, even outside.
    #[test]
    fn canvas_invariants_hold(
        [left, top, right, bottom] in prop::array::uniform4(prop::option::of(-500.0..500.0f32)),
        width in 0.0..250.0f32,
        height in 0.0..250.0f32,
        available in strategy::available(),
        scale in strategy::scale(),
    ) {
        let mut layout = Headless::new();
        let child = layout.add("child", Fixed::new(width, height));
        let root = layout.parent("canvas", Canvas::default(), &[child]);
        Canvas::set_top(layout.tree(), child, top);
        Canvas::set_right(layout.tree(), child, right);
        Canvas::set_bottom(layout.tree(), child, bottom);
        layout.run(root, available, scale);

        Canvas::set_left(layout.tree(), child, left);

        Invariants::default().assert(&mut layout, root, available, scale);
    }
}

// Moving one child arranges just that child and the canvas, without measuring either sibling.
#[test]
fn changed_left_arranges_without_measuring() {
    let mut layout = Headless::new();
    let children = ["moved", "still"].map(|name| layout.add(name, Fixed::new(50.0, 30.0)));
    let [moved, still] = children;
    let root = layout.parent("canvas", Canvas::default(), &children);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(moved, Rect::new(0.0, 0.0, 50.0, 30.0));

    Canvas::set_left(layout.tree(), moved, Some(50.0));
    let stats = layout.run(root, WINDOW, 1.0);

    layout.assert_rect(moved, Rect::new(50.0, 0.0, 50.0, 30.0));
    layout.assert_rect(still, Rect::new(0.0, 0.0, 50.0, 30.0));
    assert_eq!(stats.measured, 0);
    assert_eq!(stats.arranged, 2);
    for child in children {
        let fixed = layout.tree().get_as::<Fixed>(child).expect("fixed child");
        assert_eq!(fixed.measured(), 1);
    }
}

// Moving a child arranges its canvas and leaves the stack above it alone.
#[test]
fn nested_canvas_arranges_without_its_parent() {
    let mut layout = Headless::new();
    let children = ["moved", "still"].map(|name| layout.add(name, Fixed::new(50.0, 30.0)));
    let [moved, still] = children;
    let canvas = layout.parent("canvas", Canvas::default(), &children);
    let root = layout.parent("stack", Stack::new(), &[canvas]);
    Canvas::set_left(layout.tree(), moved, Some(10.0));
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(moved, Rect::new(10.0, 0.0, 50.0, 30.0));
    layout.assert_rect(still, Rect::new(0.0, 0.0, 50.0, 30.0));

    Canvas::set_left(layout.tree(), moved, Some(50.0));
    let stats = layout.run(root, WINDOW, 1.0);

    layout.assert_rect(moved, Rect::new(50.0, 0.0, 50.0, 30.0));
    layout.assert_rect(still, Rect::new(0.0, 0.0, 50.0, 30.0));
    assert_eq!(stats.measured, 0);
    assert_eq!(stats.arranged, 2);
    let stack = layout.tree().get_as::<Stack>(root).expect("stack root");
    assert_eq!(stack.arranged(), 1);
}

// Changing any one edge moves the child and arranges just the canvas and the child.
#[test]
fn each_offset_change_arranges_without_measuring() {
    type SetOffset = fn(&mut UiTree, NodeId, Option<f32>);
    let cases: [(&str, SetOffset, _, _); 4] = [
        (
            "Left",
            Canvas::set_left,
            (10.0, 10.0, 0.0),
            (50.0, 50.0, 0.0),
        ),
        ("Top", Canvas::set_top, (10.0, 0.0, 10.0), (40.0, 0.0, 40.0)),
        (
            "Right",
            Canvas::set_right,
            (20.0, 330.0, 0.0),
            (60.0, 290.0, 0.0),
        ),
        (
            "Bottom",
            Canvas::set_bottom,
            (10.0, 0.0, 160.0),
            (40.0, 0.0, 130.0),
        ),
    ];
    for (name, set, (first, x, y), (second, new_x, new_y)) in cases {
        let mut layout = Headless::new();
        let child = layout.add(name, Fixed::new(50.0, 30.0));
        let root = layout.parent("canvas", Canvas::default(), &[child]);
        set(layout.tree(), child, Some(first));
        layout.run(root, WINDOW, 1.0);
        layout.assert_rect(child, Rect::new(x, y, 50.0, 30.0));

        set(layout.tree(), child, Some(second));
        let stats = layout.run(root, WINDOW, 1.0);

        layout.assert_rect(child, Rect::new(new_x, new_y, 50.0, 30.0));
        assert_eq!(stats.measured, 0, "{name}");
        assert_eq!(stats.arranged, 2, "{name}");
    }
}
