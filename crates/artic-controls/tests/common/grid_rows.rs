//! Row definitions written directly in a property or inside a collection element.

use artic_controls::{Grid, RowDefinition, RowDefinitions};
use artic_diagnostics::SourceId;
use artic_registry::UiType;
use artic_view::document::Document;
use artic_view::testing::{children, element, property_elements};

/// The two ways to write a list of row elements.
#[derive(Clone, Copy, Debug)]
pub enum Form {
    /// The property holds the rows directly.
    Implicit,
    /// The property holds one collection containing the rows.
    Explicit,
}

/// The start of the row at the given zero-based index.
pub fn row_start(index: usize) -> usize {
    40 + index * 2
}

/// A grid with the given number of rows and no children.
pub fn document(file: SourceId, form: Form, count: usize) -> Document {
    let rows = (0..count)
        .map(|i| element(file, RowDefinition::TYPE_INFO, row_start(i), vec![]))
        .collect();
    let items = match form {
        Form::Implicit => rows,
        Form::Explicit => vec![element(
            file,
            RowDefinitions::TYPE_INFO,
            20,
            vec![children(file, 30, rows)],
        )],
    };
    let property = property_elements(file, "RowDefinitions", 10, items);
    Document {
        root: element(file, Grid::TYPE_INFO, 0, vec![property]),
    }
}
