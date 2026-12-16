use artic_controls::{ColumnDefinition, ColumnDefinitions, Grid, RowDefinition, RowDefinitions};
use artic_core::tree::UiTree;
use artic_core::{RustExpr, ToRust};
use artic_element::{AccessCx, ElementTypes};
use artic_layout::GridLength;
use artic_layout::geometry::{Rect, Size};
use artic_registry::{ContentInfo, TypeKind, UiType};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use pretty_assertions::assert_eq;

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
            items: [
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Auto
                },
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Star(1.0_f32)
                },
                ::artic_controls::ColumnDefinition {
                    width: ::artic_layout::GridLength::Star(2.0_f32)
                },
            ]
            .into()
        }
    );
    check!(
        "40",
        RowDefinitions,
        ::artic_controls::RowDefinitions {
            items: [::artic_controls::RowDefinition {
                height: ::artic_layout::GridLength::Fixed(40.0_f32)
            }]
            .into()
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
