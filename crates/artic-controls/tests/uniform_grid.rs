mod common;

use artic_controls::UniformGrid;
use artic_core::property::Precedence;
use artic_core::tree::UiTree;
use artic_element::Visibility;
use artic_layout::geometry::{Rect, Size};
use artic_registry::{UiType, ValueError};
use artic_render::Color;
use artic_test::layout::{Fixed, Headless};
use common::{assert_offered, leaves};
use pretty_assertions::assert_eq;
use std::num::NonZeroUsize;

const WINDOW: Size = Size::new(300.0, 200.0);

/// A zero in a test case leaves that dimension unset.
fn grid(rows: usize, columns: usize) -> UniformGrid {
    let grid = UniformGrid::default();
    grid.rows.set(NonZeroUsize::new(rows));
    grid.columns.set(NonZeroUsize::new(columns));
    grid
}

// By default the panel needs no written dimensions.
#[test]
fn rows_and_columns_unset_by_default() {
    let panel = UniformGrid::default();

    assert_eq!(panel.rows.get(), None);
    assert_eq!(panel.columns.get(), None);
}

// The loader refuses an explicit zero and leaves the count unset.
#[test]
fn zero_columns_is_refused() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(UniformGrid::default()));
    for name in ["Columns", "Rows"] {
        let access = UniformGrid::TYPE_INFO
            .property(name)
            .expect("a count")
            .info
            .access
            .expect("property access");

        let result = (access.set_text)(&mut tree, panel, "0", Precedence::Local);

        assert!(
            matches!(result, Err(ValueError::Parse { .. })),
            "{name}: {result:?}"
        );
    }
    let panel = tree.get_as::<UniformGrid>(panel).expect("the grid");
    assert_eq!(panel.columns.get(), None);
    assert_eq!(panel.rows.get(), None);
}

// A grid groups its children without a label.
#[test]
fn uniform_grid_accesskit_node() {
    common::assert_container(UniformGrid::default());
}

// The background fills the grid once, including empty cells.
#[test]
fn uniform_grid_draws_its_background() {
    let panel = grid(2, 3);
    let color = Color::rgb(12, 34, 56);
    panel.panel.background.set(Some(color.into()));

    common::assert_background(panel, color);
}

// The widest and tallest children set the desired size. The final size splits evenly.
#[test]
fn explicit_rows_and_columns() {
    let mut layout = Headless::new();
    let children = leaves(
        &mut layout,
        &[
            (10.0, 20.0),
            (50.0, 30.0),
            (20.0, 15.0),
            (30.0, 40.0),
            (15.0, 25.0),
            (25.0, 10.0),
        ],
    );
    let root = layout.parent("grid", grid(2, 3), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(150.0, 80.0));
    for (&child, (x, y)) in children.iter().zip([
        (0.0, 0.0),
        (100.0, 0.0),
        (200.0, 0.0),
        (0.0, 100.0),
        (100.0, 100.0),
        (200.0, 100.0),
    ]) {
        layout.assert_rect(child, Rect::new(x, y, 100.0, 100.0));
    }
}

// The panel divides the offer even when the last cells are empty.
#[test]
fn children_are_offered_a_cell() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(50.0, 20.0), (60.0, 30.0)]);
    let root = layout.parent("grid", grid(4, 3), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(180.0, 120.0));
    for child in children {
        assert_offered(&mut layout, child, Size::new(100.0, 50.0));
    }
}

// Unlimited space stays unlimited in the offer while the desired grid stays finite.
#[test]
fn infinite_axis_offers_infinity() {
    for (available, offer) in [
        (
            Size::new(f32::INFINITY, 200.0),
            Size::new(f32::INFINITY, 50.0),
        ),
        (
            Size::new(300.0, f32::INFINITY),
            Size::new(100.0, f32::INFINITY),
        ),
        (Size::INFINITY, Size::INFINITY),
    ] {
        let mut layout = Headless::new();
        let child = layout.add("a", Fixed::new(35.0, 15.0));
        let root = layout.parent("grid", grid(4, 3), &[child]);

        layout.run(root, available, 1.0);

        assert_offered(&mut layout, child, offer);
        layout.assert_desired(root, Size::new(105.0, 60.0));
    }
}

// A collapsed child leaves the next cell for its visible sibling.
#[test]
fn collapsed_children_take_no_cell() {
    let mut layout = Headless::new();
    let a = layout.add("a", Fixed::new(20.0, 10.0));
    let hidden = UniformGrid::default();
    hidden.appearance.visibility.set(Visibility::Collapsed);
    let b = layout.add("hidden", hidden);
    let c = layout.add("c", Fixed::new(40.0, 20.0));
    let root = layout.parent("grid", grid(1, 2), &[a, b, c]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(80.0, 20.0));
    assert_eq!(layout.manager().rect(b), None);
    layout.assert_rect(c, Rect::new(150.0, 0.0, 150.0, 200.0));
}
