mod common;

use artic_controls::WrapPanel;
use artic_core::tree::NodeId;
use artic_element::Visibility;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{HorizontalAlignment, Orientation};
use artic_render::Color;
use artic_test::layout::{Fixed, Headless, Invariants, strategy};
use common::assert_offered;
use pretty_assertions::assert_eq;
use proptest::prelude::*;

const WINDOW: Size = Size::new(250.0, 200.0);

/// A panel that fills columns from top to bottom.
fn vertical() -> WrapPanel {
    let panel = WrapPanel::default();
    panel.orientation.set(Orientation::Vertical);
    panel
}

// By default a child takes the size it asked for and flows to the right.
#[test]
fn orientation_is_horizontal_by_default() {
    let panel = WrapPanel::default();

    assert_eq!(panel.orientation.get(), Orientation::Horizontal);
    assert_eq!(panel.item_width.get(), None);
    assert_eq!(panel.item_height.get(), None);
}

// A wrap panel groups its children without a label.
#[test]
fn wrap_panel_accesskit_node() {
    common::assert_container(WrapPanel::default());
}

// The panel draws the background under the lines.
#[test]
fn wrap_panel_draws_its_background() {
    let panel = WrapPanel::default();
    let color = Color::rgb(12, 34, 56);
    panel.panel.background.set(Some(color.into()));

    common::assert_background(panel, color);
}

/// Four children that wrap onto two rows at the first layout.
fn boundary_layout() -> (Headless, NodeId, [NodeId; 4]) {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(100.0, 12.0));
    let b = layout.add("b", Fixed::new(80.0, 20.0));
    let c = layout.add("c", Fixed::new(90.0, 30.0));
    let d = layout.add("d", Fixed::new(60.0, 10.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c, d]);

    layout.run(root, WINDOW, 1.0);

    (layout, root, [a, b, c, d])
}

// In 250 pixels the third child starts a second row, leaving 180 as the widest row.
#[test]
fn wraps_at_the_boundary() {
    let (layout, root, [a, b, c, d]) = boundary_layout();

    layout.assert_desired(root, Size::new(180.0, 50.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 100.0, 20.0));
    layout.assert_rect(b, Rect::new(100.0, 0.0, 80.0, 20.0));
    layout.assert_rect(c, Rect::new(0.0, 20.0, 90.0, 30.0));
    layout.assert_rect(d, Rect::new(90.0, 20.0, 60.0, 30.0));
}

/// Checks one child's position and size before and after a panel property changes.
#[track_caller]
fn check_change(index: usize, before: Rect, change: impl FnOnce(&WrapPanel), after: Rect) {
    let (mut layout, root, children) = boundary_layout();
    let child = children[index];
    layout.assert_rect(child, before);

    change(layout.tree().get_as::<WrapPanel>(root).expect("panel"));
    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, after);
}

// Switching to vertical puts all four children in one column.
#[test]
fn changed_orientation_rewraps() {
    check_change(
        2,
        Rect::new(0.0, 20.0, 90.0, 30.0),
        |panel| panel.orientation.set(Orientation::Vertical),
        Rect::new(0.0, 32.0, 100.0, 30.0),
    );
}

// A fixed slot width moves the last child to the right.
#[test]
fn changed_item_width_moves_slots() {
    check_change(
        3,
        Rect::new(90.0, 20.0, 60.0, 30.0),
        |panel| panel.item_width.set(Some(120.0)),
        Rect::new(120.0, 20.0, 120.0, 30.0),
    );
}

// A taller first line pushes the second line down.
#[test]
fn changed_item_height_moves_lines() {
    check_change(
        2,
        Rect::new(0.0, 20.0, 90.0, 30.0),
        |panel| panel.item_height.set(Some(40.0)),
        Rect::new(0.0, 40.0, 90.0, 40.0),
    );
}

// Touching the right edge leaves the last child on this line.
#[test]
fn exact_fit_stays_on_the_line() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(100.0, 20.0));
    let b = layout.add("b", Fixed::new(150.0, 20.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(250.0, 20.0));
    layout.assert_rect(b, Rect::new(100.0, 0.0, 150.0, 20.0));
}

// A child wider than the panel still gets its full width between two shorter lines.
#[test]
fn oversized_child_gets_its_own_line() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(50.0, 10.0));
    let b = layout.add("b", Fixed::new(300.0, 20.0));
    let c = layout.add("c", Fixed::new(40.0, 30.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(300.0, 60.0));
    layout.assert_rect(b, Rect::new(0.0, 10.0, 300.0, 20.0));
    layout.assert_rect(c, Rect::new(0.0, 30.0, 40.0, 30.0));
}

// Vertical flow fills the first column from the top and places the next one on its right.
#[test]
fn vertical_wraps_into_columns() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(15.0, 120.0));
    let b = layout.add("b", Fixed::new(25.0, 60.0));
    let c = layout.add("c", Fixed::new(40.0, 30.0));
    let root = layout.parent("panel", vertical(), &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(65.0, 180.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 25.0, 120.0));
    layout.assert_rect(b, Rect::new(0.0, 120.0, 25.0, 60.0));
    layout.assert_rect(c, Rect::new(25.0, 0.0, 40.0, 30.0));
}

// The middle child sets the height for both its neighbors.
#[test]
fn line_thickness_is_its_tallest_child() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(80.0, 10.0));
    let b = layout.add("b", Fixed::new(50.0, 30.0));
    let c = layout.add("c", Fixed::new(70.0, 20.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(200.0, 30.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 80.0, 30.0));
    layout.assert_rect(c, Rect::new(130.0, 0.0, 70.0, 30.0));
}

// The wider sibling in the outer column gives the inner panel room for a single row.
#[test]
fn stretched_panel_rebreaks_in_arrange() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(180.0, 10.0));
    let b = layout.add("b", Fixed::new(120.0, 20.0));
    let inner = layout.parent("inner", WrapPanel::default(), &[a, b]);
    let wide = layout.add("wide", Fixed::new(350.0, 10.0));
    let root = layout.parent("outer", vertical(), &[inner, wide]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(inner, Size::new(180.0, 30.0));
    layout.assert_rect(inner, Rect::new(0.0, 0.0, 350.0, 30.0));
    layout.assert_rect(b, Rect::new(180.0, 0.0, 120.0, 20.0));
}

// A collapsed child does not split the row.
#[test]
fn collapsed_children_take_no_slot() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(100.0, 20.0));
    let hidden = WrapPanel::default();
    hidden.layout.width.set(Some(200.0));
    hidden.appearance.visibility.set(Visibility::Collapsed);
    let b = layout.add("hidden", hidden);
    let c = layout.add("c", Fixed::new(110.0, 20.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(210.0, 20.0));
    assert_eq!(layout.manager().rect(b), None);
    layout.assert_rect(c, Rect::new(100.0, 0.0, 110.0, 20.0));
}

// An empty panel has no lines.
#[test]
fn empty_panel_is_zero() {
    let mut layout = Headless::new();
    let root = layout.add("panel", WrapPanel::default());

    layout.run(root, Size::INFINITY, 1.0);

    layout.assert_desired(root, Size::ZERO);
}

// Fixed width sets both the offer and the slot even when a child asks for more or less.
#[test]
fn item_width_sets_every_slot() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(30.0, 20.0));
    let b = layout.add("b", Fixed::new(180.0, 30.0));
    let c = layout.add("c", Fixed::new(20.0, 12.0));
    let panel = WrapPanel::default();
    panel.item_width.set(Some(100.0));
    let root = layout.parent("panel", panel, &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(200.0, 42.0));
    for child in [a, b, c] {
        assert_offered(&mut layout, child, Size::new(100.0, WINDOW.height));
    }
    layout.assert_rect(a, Rect::new(0.0, 0.0, 100.0, 30.0));
    layout.assert_rect(b, Rect::new(100.0, 0.0, 100.0, 30.0));
    layout.assert_rect(c, Rect::new(0.0, 30.0, 100.0, 12.0));
}

// ItemHeight fixes each row's thickness while widths still come from the children.
#[test]
fn item_height_sets_line_thickness() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(190.0, 12.0));
    let b = layout.add("b", Fixed::new(80.0, 70.0));
    let panel = WrapPanel::default();
    panel.item_height.set(Some(40.0));
    let root = layout.parent("panel", panel, &[a, b]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(190.0, 80.0));
    assert_offered(&mut layout, a, Size::new(WINDOW.width, 40.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 190.0, 40.0));
    layout.assert_rect(b, Rect::new(0.0, 40.0, 80.0, 40.0));
}

// With vertical flow it is ItemHeight that determines when to wrap.
#[test]
fn vertical_items_keep_their_width_and_height() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(15.0, 15.0));
    let b = layout.add("b", Fixed::new(30.0, 30.0));
    let panel = vertical();
    panel.item_width.set(Some(70.0));
    panel.item_height.set(Some(120.0));
    let root = layout.parent("panel", panel, &[a, b]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(140.0, 120.0));
    assert_offered(&mut layout, a, Size::new(70.0, 120.0));
    layout.assert_rect(b, Rect::new(70.0, 0.0, 70.0, 120.0));
}

// Zero is an explicit width, so every child stays at the start of the first row.
#[test]
fn zero_item_width_is_a_zero_slot() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(200.0, 10.0));
    let b = layout.add("b", Fixed::new(100.0, 20.0));
    let panel = WrapPanel::default();
    panel.item_width.set(Some(0.0));
    let root = layout.parent("panel", panel, &[a, b]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(0.0, 20.0));
    for child in [a, b] {
        assert_offered(&mut layout, child, Size::new(0.0, WINDOW.height));
        layout.assert_rect(child, Rect::new(0.0, 0.0, 0.0, 20.0));
    }
}

// A negative or nonfinite size leaves the child's own size in effect.
#[test]
fn unusable_item_sizes_count_as_unset() {
    for value in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut layout = Headless::new();
        let child = layout.add("child", Fixed::new(60.0, 40.0));
        let panel = WrapPanel::default();
        panel.item_width.set(Some(value));
        panel.item_height.set(Some(value));
        let root = layout.parent("panel", panel, &[child]);

        layout.run(root, WINDOW, 1.0);

        layout.assert_desired(root, Size::new(60.0, 40.0));
        assert_offered(&mut layout, child, WINDOW);
        layout.assert_rect(child, Rect::new(0.0, 0.0, 60.0, 40.0));
    }
}

// The panel's width rounds down but the last child still fits in the measured row.
#[test]
fn snapped_width_keeps_the_last_child() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(125.15, 20.0));
    let b = layout.add("b", Fixed::new(125.15, 20.0));
    let panel = WrapPanel::default();
    panel
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let root = layout.parent("panel", panel, &[a, b]);

    layout.run(root, Size::new(300.0, 100.0), 1.0);

    layout.assert_desired(root, Size::new(250.3, 20.0));
    layout.assert_rect(root, Rect::new(0.0, 0.0, 250.0, 100.0));
    layout.assert_rect(b, Rect::new(125.0, 0.0, 125.0, 20.0));
}

// At scale two a half logical pixel is the most arrange allows. Measure has no slack.
#[test]
fn arrange_allows_at_most_one_device_pixel() {
    for (width, x, y) in [(125.5, 125.0, 0.0), (125.75, 0.0, 20.0)] {
        let mut layout = Headless::new();
        layout.set_snap(false);
        let a = layout.add("a", Fixed::new(125.0, 20.0));
        let b = layout.add("b", Fixed::new(width, 20.0));
        let root = layout.parent("panel", WrapPanel::default(), &[a, b]);

        layout.run(root, WINDOW, 2.0);

        layout.assert_desired(root, Size::new(width, 40.0));
        layout.assert_rect(b, Rect::new(x, y, width, 20.0));
    }
}

// A display with no usable scale cannot give an overfull line any extra room.
#[test]
fn unusable_scale_gives_no_slack() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(125.0, 20.0));
    let b = layout.add("b", Fixed::new(127.0, 20.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b]);

    for (scale, snap, x, y) in [
        (1.0, false, 125.0, 0.0),
        (0.0, true, 0.0, 20.0),
        (f32::NAN, true, 0.0, 20.0),
        (f32::INFINITY, true, 0.0, 20.0),
    ] {
        layout.set_snap(snap);
        layout.run_fresh(root, WINDOW, scale);

        layout.assert_rect(a, Rect::new(0.0, 0.0, 125.0, 20.0));
        layout.assert_rect(b, Rect::new(0.0, 20.0, 127.0, 20.0));

        layout.run_fresh(root, Size::new(251.5, WINDOW.height), scale);

        layout.assert_rect(b, Rect::new(x, y, 127.0, 20.0));
    }
}

// Without a limit along the flow all children fit on one finite line.
#[test]
fn infinite_wrap_axis_is_one_line() {
    for (panel, available, desired, second) in [
        (
            WrapPanel::default(),
            Size::new(f32::INFINITY, 100.0),
            Size::new(90.0, 30.0),
            Rect::new(50.0, 0.0, 40.0, 30.0),
        ),
        (
            vertical(),
            Size::new(100.0, f32::INFINITY),
            Size::new(50.0, 50.0),
            Rect::new(0.0, 20.0, 50.0, 30.0),
        ),
    ] {
        let mut layout = Headless::new();
        let a = layout.add("a", Fixed::new(50.0, 20.0));
        let b = layout.add("b", Fixed::new(40.0, 30.0));
        let root = layout.parent("panel", panel, &[a, b]);

        layout.run(root, available, 1.0);

        layout.assert_desired(root, desired);
        layout.assert_rect(b, second);
        assert_offered(&mut layout, a, available);
    }
}

// An unlimited height leaves each row as tall as its own children.
#[test]
fn infinite_cross_axis_sums_lines() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(160.0, 20.0));
    let b = layout.add("b", Fixed::new(100.0, 30.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b]);

    layout.run(root, Size::new(250.0, f32::INFINITY), 1.0);

    layout.assert_desired(root, Size::new(160.0, 50.0));
    layout.assert_rect(b, Rect::new(0.0, 20.0, 100.0, 30.0));
}

// The second and third slots start at the largest finite coordinate and have no room left.
#[test]
fn huge_slots_stay_finite() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(f32::MAX, 1.0));
    let b = layout.add("b", Fixed::new(f32::MAX, 1.0));
    let c = layout.add("c", Fixed::new(f32::MAX, 1.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c]);

    layout.run(root, Size::INFINITY, 1.0);

    layout.assert_desired(root, Size::new(f32::MAX, 1.0));
    for child in [b, c] {
        layout.assert_rect(child, Rect::new(f32::MAX, 0.0, 0.0, 1.0));
    }
}

// Three lines of the largest finite thickness stack at the largest finite coordinate.
#[test]
fn huge_lines_stay_finite() {
    let mut layout = Headless::new();
    let children = common::leaves(&mut layout, &[(300.0, f32::MAX); 3]);
    let root = layout.parent("panel", WrapPanel::default(), &children);

    layout.run(root, Size::new(250.0, f32::INFINITY), 1.0);

    let desired = layout.manager().desired(root).expect("measured panel");
    let third = layout.manager().rect(children[2]).expect("third line");
    assert_eq!(desired.height, f32::MAX);
    assert_eq!(third.y, f32::MAX);
}

proptest! {
    // A fresh manager finds the same lines in both directions with fixed or free dimensions.
    #[test]
    fn wrap_invariants_hold(
        sizes in proptest::collection::vec((0.0..300.0f32, 0.0..300.0f32), 0..12),
        width in proptest::option::of(-1.0..300.0f32),
        height in proptest::option::of(-1.0..300.0f32),
        available in strategy::available(),
        scale in strategy::scale(),
        horizontal in any::<bool>(),
    ) {
        let mut layout = Headless::new();
        let children = common::leaves(&mut layout, &sizes);
        let panel = if horizontal { WrapPanel::default() } else { vertical() };
        panel.item_width.set(width);
        panel.item_height.set(height);
        let root = layout.parent("panel", panel, &children);

        Invariants::default().assert(&mut layout, root, available, scale);
    }
}
