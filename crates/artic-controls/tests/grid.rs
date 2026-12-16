use artic_controls::{ColumnDefinition, ColumnDefinitions, RowDefinition, RowDefinitions};
use artic_core::tree::UiTree;
use artic_core::{RustExpr, ToRust};
use artic_layout::GridLength;
use artic_registry::{ContentInfo, TypeKind, UiType};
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
