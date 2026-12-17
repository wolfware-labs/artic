mod common;

use artic_controls::WrapPanel;
use artic_element::Visibility;
use artic_layout::Orientation;
use artic_layout::geometry::{Rect, Size};
use artic_render::Color;
use artic_test::layout::{Fixed, Headless};
use common::{WINDOW, assert_offered};
use pretty_assertions::assert_eq;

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

// In 250 pixels the third child starts a second row, leaving 180 as the widest row.
#[test]
fn wraps_at_the_boundary() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(100.0, 12.0));
    let b = layout.add("b", Fixed::new(80.0, 20.0));
    let c = layout.add("c", Fixed::new(90.0, 30.0));
    let d = layout.add("d", Fixed::new(60.0, 10.0));
    let root = layout.parent("panel", WrapPanel::default(), &[a, b, c, d]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(180.0, 50.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 100.0, 20.0));
    layout.assert_rect(b, Rect::new(100.0, 0.0, 80.0, 20.0));
    layout.assert_rect(c, Rect::new(0.0, 20.0, 90.0, 30.0));
    layout.assert_rect(d, Rect::new(90.0, 20.0, 60.0, 30.0));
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
