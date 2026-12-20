use artic_controls::{ColumnDefinition, ColumnDefinitions, Grid, RowDefinition, RowDefinitions};
use artic_core::property::{Precedence, PropertyVisitor};
use artic_core::tree::UiTree;
use artic_core::{Object, RustExpr, ToRust};
use artic_element::{AccessCx, ElementTypes};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, GridLength, LayoutManager, Layoutable, MeasureCx};
use artic_registry::{ContentInfo, TypeKind, UiType, ValueError};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless, Invariants, strategy};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use std::num::NonZeroUsize;

// The emitted Rust builds the same definition list as the text parser.
#[test]
fn definitions_round_trip() {
    macro_rules! check {
        ($text:literal, $ty:ident, $expression:expr $(,)?) => {{
            let parsed = $text.parse::<$ty>().expect("tracks");
            let built = $expression;
            assert_eq!(built, parsed);
            let mut out = RustExpr::new();
            built.to_rust(&mut out);
            let compact = |s: &str| {
                s.split_whitespace()
                    .collect::<String>()
                    .replace(",]", "]")
                    .replace(",}", "}")
            };
            assert_eq!(compact(out.as_str()), compact(stringify!($expression)));
        }};
    }
    check!(
        "Auto,*,2*",
        ColumnDefinitions,
        ::artic_controls::ColumnDefinitions {
            items: ::std::sync::Arc::from([
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Auto
                },
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Star(1.0_f32)
                },
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Star(2.0_f32)
                },
            ])
        }
    );
    check!(
        "40",
        RowDefinitions,
        ::artic_controls::RowDefinitions {
            items: ::std::sync::Arc::from([::artic_controls::RowDefinition {
                height: ::artic_layout::GridLength::Fixed(40.0_f32)
            }])
        }
    );
    assert_eq!(ColumnDefinition::default().width, GridLength::Star(1.0));
}

// The registry stages rows as a collection of values.
#[test]
fn rows_take_row_definitions() {
    let rows = RowDefinitions::TYPE_INFO;
    assert_eq!(rows.kind, TypeKind::Value);
    let Some(ContentInfo::Collection {
        add_child,
        method: None,
        ..
    }) = rows.content
    else {
        panic!("expected value collection");
    };
    let mut tree = UiTree::new();
    let list = (rows.new.expect("rows"))(&mut tree);
    let row = (RowDefinition::TYPE_INFO.new.expect("row"))(&mut tree);
    add_child(&mut tree, list, row).expect("accepts a row");
    let column = (ColumnDefinition::TYPE_INFO.new.expect("column"))(&mut tree);
    assert!(add_child(&mut tree, list, column).is_err());
    assert_eq!(
        tree.get_as::<RowDefinitions>(list)
            .expect("rows")
            .items
            .as_ref(),
        &[RowDefinition::default()]
    );
    assert_eq!(RowDefinition::default().height, GridLength::Star(1.0));
    assert!(RowDefinitions::default().items.is_empty());
}

// Each axis accepts exactly the track limit and names its own list on overflow.
#[test]
fn definition_text_has_a_limit_per_axis() {
    assert_eq!(Grid::MAX_TRACKS, 1_024);
    let text = vec!["Auto"; Grid::MAX_TRACKS].join(",");
    let columns = text.parse::<ColumnDefinitions>().expect("column limit");
    let rows = text.parse::<RowDefinitions>().expect("row limit");
    assert_eq!(columns.items.len(), Grid::MAX_TRACKS);
    assert_eq!(rows.items.len(), Grid::MAX_TRACKS);

    let extra = format!("{text},*");
    for (name, error) in [
        (
            "ColumnDefinitions",
            extra.parse::<ColumnDefinitions>().unwrap_err(),
        ),
        (
            "RowDefinitions",
            extra.parse::<RowDefinitions>().unwrap_err(),
        ),
    ] {
        let message = error.to_string();
        assert!(message.contains(name), "{message}");
        assert!(message.contains("more than 1024 items"), "{message}");
    }
}

// An error reports the list type and the offending input.
#[test]
fn invalid_track_in_list() {
    let error = "40,-1".parse::<RowDefinitions>().expect_err("negative");
    assert_eq!(error.type_name, "RowDefinitions");
    let error = "Auto,,*".parse::<ColumnDefinitions>().expect_err("empty");
    assert_eq!(error.type_name, "ColumnDefinitions");
    assert_eq!(error.text, "Auto,,*");
}

const WINDOW: Size = Size::new(400.0, 200.0);

// With no definitions all children fill a single cell.
#[test]
fn one_cell_by_default() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(80.0, 20.0));
    let grid = Grid::default();
    grid.panel
        .background
        .set(Some(Color::rgb(12, 34, 56).into()));
    let root = layout.parent("grid", grid, &[child]);
    let tree = layout.tree();
    assert_eq!(Grid::row(tree, child), 0);
    assert_eq!(Grid::column(tree, child), 0);
    assert_eq!(Grid::row_span(tree, child).get(), 1);
    assert_eq!(Grid::column_span(tree, child).get(), 1);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(80.0, 20.0));
    layout.assert_rect(child, Rect::from_size(WINDOW));
    assert!(matches!(layout.record(root).as_slice(),
        [Command::Fill { brush, .. }] if *brush == Color::rgb(12, 34, 56).into()
    ));
}

// Grid groups its children without imposing a data table role.
#[test]
fn grid_accesskit_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Grid::default()));
    let types = ElementTypes::from_link_time();
    let element = types
        .element(tree.get(node).expect("a grid"))
        .expect("an element");
    let access = element.accessibility(&AccessCx::new(&tree, node, WINDOW));
    assert_eq!(access.role(), accesskit::Role::GenericContainer);
    assert_eq!(access.label(), None);
}

/// A grid with the given widths and heights, or the default track on an empty axis.
fn grid(columns: &str, rows: &str) -> Grid {
    let grid = Grid::default();
    if !columns.is_empty() {
        grid.column_definitions
            .set(columns.parse().expect("column widths"));
    }
    if !rows.is_empty() {
        grid.row_definitions.set(rows.parse().expect("row heights"));
    }
    grid
}

// A negative or nonfinite length or weight leaves all the space to the other star.
#[test]
fn unusable_lengths_take_no_space() {
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -10.0] {
        for width in [GridLength::Fixed(value), GridLength::Star(value)] {
            let mut layout = Headless::new();
            let first = layout.add("unusable", Fixed::new(40.0, 20.0));
            let second = layout.add("star", Fixed::new(60.0, 20.0));
            Grid::set_column(layout.tree(), second, 1);
            let grid = Grid::default();
            grid.column_definitions.set(ColumnDefinitions {
                items: [ColumnDefinition { width }, ColumnDefinition::default()].into(),
            });
            let root = layout.parent("grid", grid, &[first, second]);

            layout.run(root, WINDOW, 1.0);

            layout.assert_desired(root, Size::new(60.0, 20.0));
            layout.assert_rect(first, Rect::new(0.0, 0.0, 0.0, WINDOW.height));
            layout.assert_rect(second, Rect::from_size(WINDOW));
        }
    }
}

// Auto tracks take their largest child's size. Fixed tracks keep their declared length.
#[test]
fn fixed_and_auto_tracks() {
    let mut layout = Headless::new();
    let first = layout.add("first", Fixed::new(90.0, 20.0));
    let second = layout.add("second", Fixed::new(100.0, 60.0));
    let last = layout.add("last", Fixed::new(70.0, 40.0));
    Grid::set_column(layout.tree(), second, 1);
    Grid::set_column(layout.tree(), last, 1);
    Grid::set_row(layout.tree(), last, 1);
    let root = layout.parent("grid", grid("40,Auto", "Auto,30"), &[first, second, last]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(140.0, 90.0));
    layout.assert_rect(first, Rect::new(0.0, 0.0, 40.0, 60.0));
    layout.assert_rect(second, Rect::new(40.0, 0.0, 100.0, 60.0));
    layout.assert_rect(last, Rect::new(40.0, 60.0, 100.0, 30.0));
}

/// Offers a separate measure constraint while arranging into the whole window.
#[derive(Debug)]
struct Offer(Size);

impl Object for Offer {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

artic_test::layout_element!(Offer);

impl Layoutable for Offer {
    fn measure(&self, cx: &mut MeasureCx<'_>, _available: Size) -> Size {
        cx.measure_children(self.0)
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        cx.arrange_children(rect);
    }
}

/// Arranges the children in the whole window without measuring them.
#[derive(Debug)]
struct ArrangeOnly(Size);

impl Object for ArrangeOnly {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

artic_test::layout_element!(ArrangeOnly);

impl Layoutable for ArrangeOnly {
    fn measure(&self, _cx: &mut MeasureCx<'_>, _available: Size) -> Size {
        self.0
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        cx.arrange_children(rect);
    }
}

// A grid arranged without a measure gives the star column the remaining width.
#[test]
fn arrange_without_measure() {
    let mut layout = Headless::new();
    let first = layout.add("fixed", Fixed::new(10.0, 20.0));
    let second = layout.add("star", Fixed::new(10.0, 20.0));
    Grid::set_column(layout.tree(), second, 1);
    let grid = layout.parent("grid", grid("40,*", ""), &[first, second]);
    let size = Size::new(200.0, 100.0);
    let root = layout.parent("frame", ArrangeOnly(size), &[grid]);

    layout.run(root, size, 1.0);

    layout.assert_rect(first, Rect::new(0.0, 0.0, 40.0, 100.0));
    layout.assert_rect(second, Rect::new(40.0, 0.0, 160.0, 100.0));
}

/// A nonzero count of tracks.
fn span(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).expect("positive span")
}

// The two star columns divide the width left by the Auto column in the ratio 1 to 2.
#[test]
fn stars_share_the_remaining_space() {
    let mut layout = Headless::new();
    let a = layout.add("auto", Fixed::new(100.0, 20.0));
    let b = layout.add("star", Fixed::new(50.0, 10.0));
    let c = layout.add("double", Fixed::new(20.0, 30.0));
    Grid::set_column(layout.tree(), b, 1);
    Grid::set_column(layout.tree(), c, 2);
    Grid::set_row(layout.tree(), c, 1);
    let root = layout.parent("grid", grid("Auto,*,2*", "Auto,*"), &[a, b, c]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(250.0, 50.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 100.0, 20.0));
    layout.assert_rect(b, Rect::new(100.0, 0.0, 100.0, 20.0));
    layout.assert_rect(c, Rect::new(200.0, 20.0, 200.0, 180.0));
}

// A child spanning both stars needs only its own width.
#[test]
fn star_span_desired_is_its_content() {
    let mut layout = Headless::new();
    let wide = layout.add("wide", Fixed::new(100.0, 20.0));
    let marker = layout.add("second", Fixed::new(0.0, 0.0));
    Grid::set_column_span(layout.tree(), wide, span(2));
    Grid::set_column(layout.tree(), marker, 1);
    let grid = layout.parent("grid", grid("*,*", ""), &[wide, marker]);
    let root = layout.parent("frame", Offer(Size::new(200.0, 20.0)), &[grid]);
    layout.run(root, Size::new(100.0, 20.0), 1.0);
    layout.assert_desired(grid, Size::new(100.0, 20.0));
    layout.assert_rect(wide, Rect::new(0.0, 0.0, 100.0, 20.0));
    layout.assert_rect(marker, Rect::new(50.0, 0.0, 50.0, 20.0));
}

// A child in one of two equal columns needs twice its width, up to the available width.
#[test]
fn star_single_desired_keeps_weight_ratio() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(100.0, 20.0));
    let root = layout.parent("grid", grid("*,*", ""), &[child]);
    for width in [200.0, 150.0] {
        layout.run(root, Size::new(width, 20.0), 1.0);
        layout.assert_desired(root, Size::new(width, 20.0));
        layout.assert_rect(child, Rect::new(0.0, 0.0, width / 2.0, 20.0));
    }
}

// A tiny share can demand much more than the available width.
#[test]
fn star_tiny_weight_desired_is_capped() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(10.0, 20.0));
    let root = layout.parent("grid", grid("1e-30*,1*", ""), &[child]);
    layout.run(root, Size::new(200.0, 20.0), 1.0);
    layout.assert_desired(root, Size::new(200.0, 20.0));
}

// A span over fixed tracks makes no demand on stars.
#[test]
fn zero_width_child_over_fixed_tracks() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(0.0, 20.0));
    Grid::set_column_span(layout.tree(), child, span(2));
    let root = layout.parent("grid", grid("40,40,*", ""), &[child]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(80.0, 20.0));
    layout.assert_rect(child, Rect::new(0.0, 0.0, 80.0, 200.0));
}

// Normalizing by the largest weight preserves the ratio even when their sum would overflow.
#[test]
fn star_shares_handle_extreme_weights() {
    for (columns, first, second, desired) in [
        ("3.4e38*,3.4e38*", 200.0, 200.0, 20.0),
        ("0*,0*", 0.0, 0.0, 0.0),
        ("3*,1*", 300.0, 100.0, 40.0),
        ("0*,1*", 0.0, 400.0, 10.0),
    ] {
        let mut layout = Headless::new();
        let a = layout.add("a", Fixed::new(10.0, 20.0));
        let b = layout.add("b", Fixed::new(10.0, 20.0));
        Grid::set_column(layout.tree(), b, 1);
        let root = layout.parent("grid", grid(columns, ""), &[a, b]);
        layout.run(root, WINDOW, 1.0);
        layout.assert_desired(root, Size::new(desired, 20.0));
        layout.assert_rect(a, Rect::new(0.0, 0.0, first, 200.0));
        layout.assert_rect(b, Rect::new(first, 0.0, second, 200.0));
    }
}

// Unbounded stars keep their content minimums and divide only the extra space.
#[test]
fn infinite_height_keeps_star_minimums() {
    for (height, first, second) in [(110.0, 100.0, 10.0), (200.0, 145.0, 55.0)] {
        let mut layout = Headless::new();
        let a = layout.add("a", Fixed::new(40.0, 100.0));
        let b = layout.add("b", Fixed::new(30.0, 10.0));
        Grid::set_row(layout.tree(), b, 1);
        let grid = layout.parent("grid", grid("", "*,*"), &[a, b]);
        let root = layout.parent("frame", Offer(Size::new(40.0, f32::INFINITY)), &[grid]);
        layout.run(root, Size::new(40.0, height), 1.0);
        layout.assert_desired(grid, Size::new(40.0, 110.0));
        layout.assert_rect(a, Rect::new(0.0, 0.0, 40.0, first));
        layout.assert_rect(b, Rect::new(0.0, first, 40.0, second));
    }
}

/// Fixed, Auto and star definitions, including zero weights and an implicit track.
fn lengths() -> impl Strategy<Value = Vec<GridLength>> {
    let length = prop_oneof![
        Just(GridLength::Auto),
        (0.0..400.0f32).prop_map(GridLength::Fixed),
        (0u8..10).prop_map(|weight| GridLength::Star(weight.into())),
    ];
    prop::collection::vec(length, 0..6)
}

proptest! {
    // Every random layout agrees with a fresh pass and has finite desired sizes.
    #[test]
    fn grid_invariants_hold(
        columns in lengths(),
        rows in lengths(),
        cells in prop::collection::vec((0usize..8, 0usize..8, 1usize..8, 1usize..8,
            0.0..250.0f32, 0.0..250.0f32), 0..12),
        available in strategy::available(),
        scale in strategy::scale(),
    ) {
        let mut layout = Headless::new();
        let grid = Grid::default();
        grid.column_definitions.set(ColumnDefinitions {
            items: columns.into_iter().map(|width| ColumnDefinition { width }).collect(),
        });
        grid.row_definitions.set(RowDefinitions {
            items: rows.into_iter().map(|height| RowDefinition { height }).collect(),
        });
        let mut children = Vec::new();
        for (column, row, width, height, w, h) in cells {
            let child = layout.add("child", Fixed::new(w, h));
            Grid::set_column(layout.tree(), child, column);
            Grid::set_row(layout.tree(), child, row);
            Grid::set_column_span(layout.tree(), child, span(width));
            Grid::set_row_span(layout.tree(), child, span(height));
            children.push(child);
        }
        let root = layout.parent("grid", grid, &children);
        Invariants::default().assert(&mut layout, root, available, scale);
    }
}

// A child whose width would stay capped at its old cell width still grows an Auto column.
#[test]
fn auto_column_child_change_reaches_grid() {
    let mut layout = Headless::new();
    let leaf = layout.add("leaf", Fixed::new(50.0, 20.0));
    let inner = layout.parent("inner", Grid::default(), &[leaf]);
    let root = layout.parent("outer", grid("Auto", "*"), &[inner]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(50.0, 20.0));

    let tree = layout.tree();
    tree.get_as::<Fixed>(leaf)
        .expect("leaf")
        .set_size(Size::new(80.0, 20.0));
    LayoutManager::invalidate_measure(tree, leaf);
    Invariants::default().assert(&mut layout, root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(80.0, 20.0));
    layout.assert_rect(inner, Rect::new(0.0, 0.0, 80.0, WINDOW.height));
}

// Three nested grids need one measurement each and one for the leaf.
#[test]
fn cold_nested_grids_measure_each_child_once() {
    for (columns, rows) in [("Auto", "Auto"), ("*", "Auto"), ("*", "*"), ("20", "*")] {
        let mut layout = Headless::new();
        let mut root = layout.add("child", Fixed::new(10.0, 10.0));
        for _ in 0..3 {
            root = layout.parent("grid", grid(columns, rows), &[root]);
        }
        let stats = layout.run(root, WINDOW, 1.0);
        assert_eq!(stats.measured, 4, "{columns} by {rows}");
    }
}

// Only a child sizing an Auto column from a star row must be measured twice.
#[test]
fn only_the_cycle_child_measures_twice() {
    let mut layout = Headless::new();
    let cycle = layout.add("cycle", Fixed::new(100.0, 10.0));
    let other = layout.add("other", Fixed::new(50.0, 30.0));
    Grid::set_row(layout.tree(), cycle, 1);
    Grid::set_column(layout.tree(), other, 1);
    let root = layout.parent("grid", grid("Auto,*", "Auto,*"), &[cycle, other]);
    let stats = layout.run(root, WINDOW, 1.0);

    let mut measured = |node| {
        layout
            .tree()
            .get_as::<Fixed>(node)
            .expect("child")
            .measured()
    };
    assert_eq!(measured(cycle), 2);
    assert_eq!(measured(other), 1);
    assert_eq!(stats.measured, 4);
}

// A span grows both Auto tracks equally after their individual minimums are known.
#[test]
fn span_shares_excess_over_auto_columns() {
    let mut layout = Headless::new();
    let wide = layout.add("wide", Fixed::new(120.0, 10.0));
    let a = layout.add("a", Fixed::new(50.0, 20.0));
    let b = layout.add("b", Fixed::new(30.0, 20.0));
    Grid::set_column_span(layout.tree(), wide, span(2));
    Grid::set_column(layout.tree(), b, 1);
    let root = layout.parent("grid", grid("Auto,Auto", "20"), &[wide, a, b]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(120.0, 20.0));
    layout.assert_rect(a, Rect::new(0.0, 0.0, 70.0, 20.0));
    layout.assert_rect(b, Rect::new(70.0, 0.0, 50.0, 20.0));
    layout.assert_rect(wide, Rect::new(0.0, 0.0, 120.0, 20.0));
}

// Fixed and finite star tracks never grow. An unbounded star acts like Auto.
#[test]
fn span_grows_only_auto_tracks() {
    for (columns, available, desired, first, second) in [
        ("40,*", 100.0, 100.0, 40.0, 60.0),
        ("40,*", f32::INFINITY, 120.0, 40.0, 80.0),
        ("*,Auto", 100.0, 120.0, 0.0, 120.0),
        ("0*,Auto", f32::INFINITY, 120.0, 60.0, 60.0),
    ] {
        let mut layout = Headless::new();
        let wide = layout.add("wide", Fixed::new(120.0, 10.0));
        let marker = layout.add("second", Fixed::new(0.0, 0.0));
        Grid::set_column_span(layout.tree(), wide, span(2));
        Grid::set_column(layout.tree(), marker, 1);
        let root = layout.parent("grid", grid(columns, "Auto"), &[wide, marker]);
        layout.run(root, Size::new(available, 10.0), 1.0);
        layout.assert_desired(root, Size::new(desired, 10.0));
        layout.assert_rect(marker, Rect::new(first, 0.0, second, 10.0));
    }
}

// A single row in a star column grows before a span in an Auto column is shared.
#[test]
fn single_rows_grow_before_spans() {
    let mut layout = Headless::new();
    let tall = layout.add("span", Fixed::new(40.0, 120.0));
    let first = layout.add("first", Fixed::new(20.0, 100.0));
    let second = layout.add("second", Fixed::new(0.0, 0.0));
    Grid::set_row_span(layout.tree(), tall, span(2));
    Grid::set_column(layout.tree(), first, 1);
    Grid::set_row(layout.tree(), second, 1);
    let root = layout.parent("grid", grid("Auto,*", "Auto,Auto"), &[tall, first, second]);

    layout.run(root, Size::new(400.0, 400.0), 1.0);

    layout.assert_desired(root, Size::new(60.0, 120.0));
    layout.assert_rect(tall, Rect::new(0.0, 0.0, 40.0, 120.0));
    layout.assert_rect(first, Rect::new(40.0, 0.0, 360.0, 110.0));
    layout.assert_rect(second, Rect::new(0.0, 110.0, 40.0, 10.0));
}

// A span in a star column comes first in the document even though it measures second.
#[test]
fn equal_row_spans_follow_child_order() {
    let mut layout = Headless::new();
    let first = layout.add("first", Fixed::new(20.0, 100.0));
    let second = layout.add("second", Fixed::new(40.0, 100.0));
    Grid::set_column(layout.tree(), first, 1);
    Grid::set_row(layout.tree(), second, 1);
    Grid::set_row_span(layout.tree(), first, span(2));
    Grid::set_row_span(layout.tree(), second, span(2));
    let root = layout.parent("grid", grid("Auto,*", "Auto,Auto,Auto"), &[first, second]);

    layout.run(root, Size::new(400.0, 400.0), 1.0);

    layout.assert_desired(root, Size::new(60.0, 150.0));
    layout.assert_rect(first, Rect::new(40.0, 0.0, 360.0, 125.0));
    layout.assert_rect(second, Rect::new(0.0, 50.0, 40.0, 100.0));
}

// Shorter spans grow first, then equal spans in document order, even in star columns.
#[test]
fn row_spans_grow_in_order() {
    let mut layout = Headless::new();
    let tall = layout.add("all", Fixed::new(10.0, 150.0));
    let first = layout.add("first pair", Fixed::new(10.0, 60.0));
    let next = layout.add("second pair", Fixed::new(10.0, 90.0));
    let marker = layout.add("middle", Fixed::new(0.0, 0.0));
    Grid::set_row_span(layout.tree(), tall, span(3));
    Grid::set_row_span(layout.tree(), first, span(2));
    Grid::set_row_span(layout.tree(), next, span(2));
    Grid::set_row(layout.tree(), next, 1);
    Grid::set_row(layout.tree(), marker, 1);
    let root = layout.parent(
        "grid",
        grid("*", "Auto,Auto,Auto"),
        &[tall, first, next, marker],
    );
    layout.run(root, WINDOW, 1.0);
    layout.assert_desired(root, Size::new(10.0, 150.0));
    layout.assert_rect(marker, Rect::new(0.0, 40.0, 400.0, 70.0));
}

// Both the start and the end stay in range even at the largest index or span.
#[test]
fn clamps_out_of_range_cells() {
    for row in [9, usize::MAX] {
        let mut layout = Headless::new();
        let child = layout.add("child", Fixed::new(5.0, 12.0));
        Grid::set_row(layout.tree(), child, row);
        Grid::set_row_span(layout.tree(), child, span(2));
        Grid::set_column(layout.tree(), child, 1);
        Grid::set_column_span(layout.tree(), child, span(usize::MAX));
        let root = layout.parent("grid", grid("10,20,30", "30,Auto"), &[child]);
        layout.run(root, WINDOW, 1.0);
        layout.assert_rect(child, Rect::new(10.0, 30.0, 50.0, 12.0));
    }
}

// A written zero is a parse error and leaves the default span intact.
#[test]
fn zero_row_span_is_refused() {
    let mut tree = UiTree::new();
    let child = tree.alloc(Box::new(Grid::default()));
    let access = Grid::TYPE_INFO
        .attached_properties
        .iter()
        .find(|key| key.name == "RowSpan")
        .and_then(|key| key.access)
        .expect("RowSpan access");
    let error = (access.set_text)(&mut tree, child, "0", Precedence::Local).expect_err("zero span");
    assert_eq!(
        error,
        ValueError::Parse {
            expected: "NonZeroUsize",
            message: "0".parse::<NonZeroUsize>().expect_err("zero").to_string(),
        }
    );
    assert_eq!(Grid::row_span(&tree, child), span(1));
}

// Changing a cell moves its child even with the child still asking for the same size.
#[test]
fn changed_cell_moves_child() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(10.0, 10.0));
    let root = layout.parent("grid", grid("20,20,20", "30,30,30"), &[child]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(0.0, 0.0, 20.0, 30.0));

    Grid::set_row(layout.tree(), child, 1);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(0.0, 30.0, 20.0, 30.0));

    Grid::set_column(layout.tree(), child, 1);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(20.0, 30.0, 20.0, 30.0));

    Grid::set_row_span(layout.tree(), child, span(2));
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(20.0, 30.0, 20.0, 60.0));

    Grid::set_column_span(layout.tree(), child, span(2));
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(20.0, 30.0, 40.0, 60.0));
}

// Replacing definitions invalidates the panel and positions the children again.
#[test]
fn changed_column_definitions_move_child() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(10.0, 10.0));
    Grid::set_column(layout.tree(), child, 1);
    let root = layout.parent("grid", grid("20,*", ""), &[child]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(20.0, 0.0, 380.0, 200.0));

    let columns = layout
        .tree()
        .get_as::<Grid>(root)
        .expect("grid")
        .column_definitions;
    columns.set("40,*".parse().expect("columns"));
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(40.0, 0.0, 360.0, 200.0));
}
