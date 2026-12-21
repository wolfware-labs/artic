//! Value properties loaded through the registered control and brush descriptors.

#[path = "common/grid_rows.rs"]
mod grid_rows;

use artic_controls::{Border, Grid};
use artic_core::property::Precedence;
use artic_core::tree::UiTree;
use artic_diagnostics::{SourceId, SourceMap};
use artic_registry::{Registry, UiType};
use artic_render::{Brush, Color, GradientStop, LinearGradientBrush, RadialGradientBrush};
use artic_view::document::{Document, Element};
use artic_view::testing::{Built, at, children, element, property, property_elements, reported};
use artic_view_loader::load;
use grid_rows::Form;

/// Loads a brush on a real border and checks that only the border remains in the tree.
fn background(brush: impl Fn(SourceId) -> Element) -> Brush {
    let mut tree = UiTree::new();
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", "");
    let registry = Registry::from_link_time().unwrap();
    let language = Built(|file| {
        let background = property_elements(file, "Background", 10, vec![brush(file)]);
        Document {
            root: element(file, Border::TYPE_INFO, 0, vec![background]),
        }
    });
    let loaded = load(
        &mut tree,
        &sources,
        file,
        &language,
        &registry,
        None,
        usize::MAX,
    )
    .unwrap();
    assert_eq!(tree.len(), 1);
    let border = tree.get_as::<Border>(loaded.root).unwrap();
    assert_eq!(border.background.effective_source(), Precedence::Local);
    border.background.get().unwrap()
}

// A solid brush supplies a color to an optional brush property.
#[test]
fn solid_background_matches_rust() {
    let actual = background(|file| {
        element(
            file,
            artic_render::SolidColorBrush::TYPE_INFO,
            20,
            vec![property(file, "Color", 30, "#3B82F6")],
        )
    });
    assert_eq!(actual, Brush::from(Color::rgb(0x3B, 0x82, 0xF6)));
}

// A gradient keeps its stops in written order and defaults its unwritten fields.
#[test]
fn linear_background_matches_rust() {
    let actual = background(|file| {
        let stops = [("0.25", "#ff0000"), ("0.75", "#0000ff")]
            .into_iter()
            .enumerate()
            .map(|(i, (offset, color))| {
                let at = 40 + i * 10;
                element(
                    file,
                    GradientStop::TYPE_INFO,
                    at,
                    vec![
                        property(file, "Offset", at + 2, offset),
                        property(file, "Color", at + 4, color),
                    ],
                )
            })
            .collect();
        element(
            file,
            LinearGradientBrush::TYPE_INFO,
            20,
            vec![children(file, 30, stops)],
        )
    });
    let expected = LinearGradientBrush {
        stops: [
            GradientStop::new(0.25, Color::rgb(255, 0, 0)),
            GradientStop::new(0.75, Color::rgb(0, 0, 255)),
        ]
        .into(),
        ..Default::default()
    };
    assert_eq!(actual, Brush::from(expected));
}

// A radial brush keeps the written opacity.
#[test]
fn radial_background_matches_rust() {
    let actual = background(|file| {
        element(
            file,
            RadialGradientBrush::TYPE_INFO,
            20,
            vec![property(file, "Opacity", 30, "0.5")],
        )
    });
    assert_eq!(
        actual,
        Brush::from(RadialGradientBrush {
            opacity: 0.5,
            ..Default::default()
        })
    );
}

// The same loader handles one stop and a collection of 65,536.
#[test]
fn value_collection_of_65536_items() {
    for count in [1, 65_536] {
        let actual = background(|file| {
            let stops = (0..count)
                .map(|i| element(file, GradientStop::TYPE_INFO, 40 + i * 2, vec![]))
                .collect();
            element(
                file,
                LinearGradientBrush::TYPE_INFO,
                20,
                vec![children(file, 30, stops)],
            )
        });
        let Brush::Linear(gradient) = actual else {
            panic!("expected a linear gradient")
        };
        assert_eq!(gradient.stops.len(), count);
    }
}

/// Loads a list up to the limit or checks where the first excess row was refused.
fn load_grid_rows(form: Form, count: usize) {
    let mut tree = UiTree::new();
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", "");
    let registry = Registry::from_link_time().unwrap();
    let language = Built(|file| grid_rows::document(file, form, count));

    let result = load(
        &mut tree,
        &sources,
        file,
        &language,
        &registry,
        None,
        usize::MAX,
    );

    if count <= Grid::MAX_TRACKS {
        let grid = tree.get_as::<Grid>(result.unwrap().root).unwrap();
        assert_eq!(grid.row_definitions.get().items.len(), count);
        assert_eq!(tree.len(), 1);
    } else {
        let errors = result.expect_err("one row too many");
        assert_eq!(
            reported(&errors),
            [at(
                "`RowDefinitions` holds more than 1024 items",
                grid_rows::row_start(Grid::MAX_TRACKS)
            )]
        );
        assert!(tree.is_empty());
    }
}

// Both forms of the list can fill every track.
#[test]
fn loading_rows_at_the_limit() {
    for form in [Form::Implicit, Form::Explicit] {
        load_grid_rows(form, Grid::MAX_TRACKS);
    }
}

// The implicit wrapper refuses the list before staging rows.
#[test]
fn loading_implicit_rows_refuses_one_past_the_limit() {
    load_grid_rows(Form::Implicit, Grid::MAX_TRACKS + 1);
}

// The explicit wrapper reports only the first extra row, without a second error at the owner.
#[test]
fn loading_explicit_rows_refuses_one_past_the_limit() {
    load_grid_rows(Form::Explicit, Grid::MAX_TRACKS + 1);
}
