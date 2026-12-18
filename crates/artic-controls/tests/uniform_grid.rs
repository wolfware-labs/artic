mod common;

use artic_controls::UniformGrid;
use artic_core::property::Precedence;
use artic_core::tree::UiTree;
use artic_element::Visibility;
use artic_layout::geometry::{Rect, Size};
use artic_registry::{UiType, ValueError};
use artic_render::Color;
use artic_test::layout::{Fixed, Headless, Invariants, strategy};
use common::{assert_offered, leaves};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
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

// The loader refuses zero for both Columns and Rows and leaves both counts unset.
#[test]
fn zero_counts_are_refused() {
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

// Each cell starts exactly where its neighbor ends after snapping, across a row and down a column.
#[test]
fn neighboring_cells_share_their_snapped_edges() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(1.0, 1.0); 144]);
    let root = layout.parent("grid", grid(12, 12), &children);

    layout.run(root, Size::new(25.0, 25.0), 1.0);

    let cells: Vec<_> = children
        .into_iter()
        .map(|child| layout.manager().rect(child).expect("a cell"))
        .collect();
    for (index, cell) in cells.iter().enumerate() {
        if index % 12 < 11 {
            assert_eq!(cell.x + cell.width, cells[index + 1].x, "right of {index}");
        }
        if let Some(below) = cells.get(index + 12) {
            assert_eq!(cell.y + cell.height, below.y, "below {index}");
        }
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

// Five children fill a row of three and leave the bottom right cell empty.
#[test]
fn derived_square_rule() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(15.0, 20.0); 5]);
    let root = layout.parent("grid", UniformGrid::default(), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(45.0, 40.0));
    layout.assert_rect(children[2], Rect::new(200.0, 0.0, 100.0, 100.0));
    layout.assert_rect(children[4], Rect::new(100.0, 100.0, 100.0, 100.0));
}

// Four columns need a second row for the fifth child.
#[test]
fn columns_only_derives_rows() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(20.0, 30.0); 5]);
    let root = layout.parent("grid", grid(0, 4), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(80.0, 60.0));
    assert_offered(&mut layout, children[4], Size::new(75.0, 100.0));
    layout.assert_rect(children[4], Rect::new(0.0, 100.0, 75.0, 100.0));
}

// Four rows need two columns for five children.
#[test]
fn rows_only_derives_columns() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(20.0, 30.0); 5]);
    let root = layout.parent("grid", grid(4, 0), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(40.0, 120.0));
    assert_offered(&mut layout, children[4], Size::new(150.0, 50.0));
    layout.assert_rect(children[4], Rect::new(0.0, 100.0, 150.0, 50.0));
}

// A collapsed fifth child leaves the other four in a two by two grid.
#[test]
fn derived_grid_counts_only_children_in_layout() {
    let mut layout = Headless::new();
    let mut children = leaves(&mut layout, &[(10.0, 20.0); 4]);
    let hidden = UniformGrid::default();
    hidden.appearance.visibility.set(Visibility::Collapsed);
    children.push(layout.add("hidden", hidden));
    let root = layout.parent("grid", UniformGrid::default(), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(20.0, 40.0));
    layout.assert_rect(children[3], Rect::new(150.0, 100.0, 150.0, 100.0));
}

// A grid without children asks for nothing, whatever counts it was given.
#[test]
fn empty_grid_is_zero() {
    for panel in [UniformGrid::default(), grid(2, 3), grid(1, 0), grid(0, 1)] {
        let mut layout = Headless::new();
        let root = layout.add("grid", panel);

        layout.run(root, Size::INFINITY, 1.0);

        layout.assert_desired(root, Size::ZERO);
    }
}

// Changing the row count puts all six cells in one row.
#[test]
fn changed_rows_moves_cells() {
    let mut layout = Headless::new();
    let children = leaves(&mut layout, &[(20.0, 30.0); 6]);
    let root = layout.parent("grid", UniformGrid::default(), &children);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(children[2], Rect::new(200.0, 0.0, 100.0, 100.0));

    let panel = layout.tree().get_as::<UniformGrid>(root).expect("grid");
    panel.rows.set(NonZeroUsize::new(1));
    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(children[2], Rect::new(100.0, 0.0, 50.0, 200.0));
}

// Reducing capacity drops the extra children from layout. Expanding brings them back.
#[test]
fn children_past_the_cells_are_not_laid_out() {
    let mut layout = Headless::new();
    let mut sizes = [(20.0, 30.0); 6];
    sizes[4..].fill((80.0, 70.0));
    let children = leaves(&mut layout, &sizes);
    let root = layout.parent("grid", grid(2, 3), &children);
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(240.0, 140.0));
    layout.assert_rect(children[5], Rect::new(200.0, 100.0, 100.0, 100.0));

    let set_columns = |layout: &mut Headless, columns| {
        layout
            .tree()
            .get_as::<UniformGrid>(root)
            .expect("grid")
            .columns
            .set(columns);
        layout.run(root, WINDOW, 1.0);
    };
    set_columns(&mut layout, NonZeroUsize::new(2));

    layout.assert_desired(root, Size::new(40.0, 60.0));
    layout.assert_rect(children[3], Rect::new(150.0, 100.0, 150.0, 100.0));
    for &child in &children[4..] {
        assert_eq!(layout.manager().desired(child), None);
        assert_eq!(layout.manager().rect(child), None);
    }

    set_columns(&mut layout, None);
    layout.assert_rect(children[4], Rect::new(100.0, 100.0, 100.0, 100.0));
    layout.assert_rect(children[5], Rect::new(200.0, 100.0, 100.0, 100.0));
}

// Multiplying the largest counts and lengths saturates without allocating empty cells.
#[test]
fn huge_counts_stay_finite() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(f32::MAX, f32::MAX));
    let root = layout.parent("grid", grid(usize::MAX, usize::MAX), &[child]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(f32::MAX, f32::MAX));
    layout.assert_rect(child, Rect::ZERO);
}

proptest! {
    // Every laid out cell fits its grid and a new manager finds the same rectangles.
    #[test]
    fn uniform_grid_invariants_hold(
        sizes in proptest::collection::vec((0.0..300.0f32, 0.0..300.0f32), 0..12),
        rows in 0usize..5,
        columns in 0usize..5,
        available in strategy::available(),
        scale in strategy::scale(),
    ) {
        let mut layout = Headless::new();
        let children = leaves(&mut layout, &sizes);
        let root = layout.parent("grid", grid(rows, columns), &children);

        Invariants::default().contained().assert(&mut layout, root, available, scale);
    }
}
