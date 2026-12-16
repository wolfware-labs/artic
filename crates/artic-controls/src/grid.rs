mod definitions;
mod tracks;

pub use definitions::{ColumnDefinition, ColumnDefinitions, RowDefinition, RowDefinitions};

use crate::Panel;
use artic_core::property::Property;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, MeasureCx};
use artic_macros::element;
use artic_render::SceneBuilder;
use std::num::NonZeroUsize;
use tracks::{Axis, Cell};

/// Places children in rows and columns. Without definitions a single cell fills the panel.
#[element]
#[ui(attached(name = "Row", ty = usize, affects = layout, target = children))]
#[ui(attached(name = "Column", ty = usize, affects = layout, target = children))]
#[ui(attached(
    name = "RowSpan",
    ty = NonZeroUsize,
    default = NonZeroUsize::MIN,
    affects = layout,
    target = children
))]
#[ui(attached(
    name = "ColumnSpan",
    ty = NonZeroUsize,
    default = NonZeroUsize::MIN,
    affects = layout,
    target = children
))]
#[derive(Debug)]
pub struct Grid {
    /// The background.
    #[ui(flatten)]
    pub panel: Panel,
    /// The children, in order.
    #[ui(content)]
    pub children: Children,
    /// Heights from top to bottom.
    #[ui(affects = layout)]
    pub row_definitions: Property<RowDefinitions>,
    /// Widths from left to right.
    #[ui(affects = layout)]
    pub column_definitions: Property<ColumnDefinitions>,
}

/// The measured tracks for both axes.
struct Tracks {
    columns: Axis,
    rows: Axis,
}

impl Grid {
    /// Clamps the child's attached position to the last track on each axis.
    fn cell(tree: &UiTree, child: NodeId, columns: usize, rows: usize) -> Cell {
        Cell {
            column: Self::column(tree, child).min(columns - 1),
            row: Self::row(tree, child).min(rows - 1),
        }
    }

    /// Initializes both axes from the current definitions.
    fn tracks(&self) -> Tracks {
        Tracks {
            columns: Axis::new(
                self.column_definitions
                    .get()
                    .items
                    .iter()
                    .map(|column| column.width),
            ),
            rows: Axis::new(
                self.row_definitions
                    .get()
                    .items
                    .iter()
                    .map(|row| row.height),
            ),
        }
    }
}

impl ElementImpl for Grid {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let mut tracks = self.tracks();
        for child in cx.children() {
            let Cell { column, row } =
                Self::cell(cx.tree(), child, tracks.columns.len(), tracks.rows.len());
            let constraint = Size::new(
                tracks.columns.constraint(column, available.width),
                tracks.rows.constraint(row, available.height),
            );
            let desired = cx.measure(child, constraint);
            tracks.columns.grow(column, desired.width);
            tracks.rows.grow(row, desired.height);
        }
        let desired = Size::new(tracks.columns.desired(), tracks.rows.desired());
        cx.set_measured(tracks);
        desired
    }

    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        let fallback;
        let tracks = match cx.measured::<Tracks>() {
            Some(tracks) => tracks,
            None => {
                fallback = self.tracks();
                &fallback
            }
        };
        let columns = tracks.columns.offsets(size.width);
        let rows = tracks.rows.offsets(size.height);
        for child in cx.children() {
            let Cell { column, row } =
                Self::cell(cx.tree(), child, columns.len() - 1, rows.len() - 1);
            let x = columns[column];
            let y = rows[row];
            cx.arrange(
                child,
                Rect::new(x, y, columns[column + 1] - x, rows[row + 1] - y),
            );
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
