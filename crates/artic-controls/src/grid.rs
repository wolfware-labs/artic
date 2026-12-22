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
use tracks::{Axis, Cell, Kind, Span};

/// Places children in rows and columns. An axis without definitions has one star track.
///
/// Separate lengths with commas or whitespace. In `"Auto,*,2*"` the first track takes its
/// content's width or height and the other two split the rest in a 1 to 2 ratio. Writing
/// `"2 *"` creates two tracks, a fixed 2 and a star. At infinity stars measure as Auto and
/// keep their minimums when sharing any extra space during arrange.
///
/// A child starts in row and column zero and spans one of each by default. Its position and
/// spans stop at the last track. A span splits unmet demand equally among its Auto tracks.
///
/// Two rules differ from WPF. With `"*,*"` and a child needing 100 in the first column, the
/// grid asks for 200 given room, where WPF asks for 100. This preserves the child's width
/// when arrange splits star space by weight alone. A span over Auto and star measures as Auto
/// where WPF measures it as star, because a span cannot grow a star on a finite axis.
#[element]
#[ui(attached(name = "Row", ty = usize, affects = parent_layout, target = children))]
#[ui(attached(name = "Column", ty = usize, affects = parent_layout, target = children))]
#[ui(attached(
    name = "RowSpan",
    ty = NonZeroUsize,
    default = NonZeroUsize::MIN,
    affects = parent_layout,
    target = children
))]
#[ui(attached(
    name = "ColumnSpan",
    ty = NonZeroUsize,
    default = NonZeroUsize::MIN,
    affects = parent_layout,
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

/// A measured child with its two sizing rules and its cell.
struct Placement {
    node: NodeId,
    cell: Cell,
    horizontal: Kind,
    vertical: Kind,
}

impl Tracks {
    /// Reads a child's attached values once before sizing the tracks.
    fn child(&self, tree: &UiTree, node: NodeId) -> Placement {
        let cell = Grid::cell(tree, node, self.columns.len(), self.rows.len());
        Placement {
            node,
            cell,
            horizontal: self.columns.kind(cell.columns),
            vertical: self.rows.kind(cell.rows),
        }
    }

    /// Measures the child with no bound on an Auto axis and the sum of its track sizes otherwise.
    /// An unresolved star row still gives the cycle child an unbounded first measure.
    fn measure(&self, cx: &mut MeasureCx<'_>, child: &Placement) -> Size {
        let constraint = Size::new(
            self.columns
                .constraint(child.cell.columns, child.horizontal),
            self.rows.constraint(child.cell.rows, child.vertical),
        );
        cx.measure(child.node, constraint)
    }
}

impl Grid {
    /// The track limit per axis for row or column definitions written as text or as elements.
    /// For these definitions, each span query or growth step walks at most 1,024 tracks per child.
    pub const MAX_TRACKS: usize = 1_024;

    /// Clamps the child's attached position and spans to the available tracks.
    fn cell(tree: &UiTree, child: NodeId, columns: usize, rows: usize) -> Cell {
        Cell {
            columns: Span::new(
                Self::column(tree, child),
                Self::column_span(tree, child),
                columns,
            ),
            rows: Span::new(Self::row(tree, child), Self::row_span(tree, child), rows),
        }
    }

    /// Initializes both axes from the current definitions.
    fn tracks(&self, available: Size) -> Tracks {
        let columns = self.column_definitions.get();
        let rows = self.row_definitions.get();
        Tracks {
            columns: Axis::new(
                columns.items.iter().map(|column| column.width),
                available.width,
            ),
            rows: Axis::new(rows.items.iter().map(|row| row.height), available.height),
        }
    }
}

impl ElementImpl for Grid {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let mut tracks = self.tracks(available);
        let children: Vec<_> = cx
            .children()
            .map(|node| tracks.child(cx.tree(), node))
            .collect();
        for (index, child) in children.iter().enumerate() {
            if child.horizontal == Kind::Auto
                || (child.horizontal == Kind::Fixed && child.vertical != Kind::Star)
            {
                let desired = tracks.measure(cx, child);
                tracks
                    .columns
                    .grow(index, child.cell.columns, desired.width);
                tracks.rows.grow(index, child.cell.rows, desired.height);
            }
        }
        tracks.columns.resolve();
        for (index, child) in children.iter().enumerate() {
            if child.horizontal == Kind::Star && child.vertical != Kind::Star {
                let desired = tracks.measure(cx, child);
                tracks.columns.require(child.cell.columns, desired.width);
                tracks.rows.grow(index, child.cell.rows, desired.height);
            }
        }
        tracks.rows.resolve();
        for child in &children {
            if child.vertical == Kind::Star {
                let desired = tracks.measure(cx, child);
                if child.horizontal == Kind::Star {
                    tracks.columns.require(child.cell.columns, desired.width);
                }
                tracks.rows.require(child.cell.rows, desired.height);
            }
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
                fallback = self.tracks(size);
                &fallback
            }
        };
        let columns = tracks.columns.offsets(size.width);
        let rows = tracks.rows.offsets(size.height);
        for child in cx.children() {
            let cell = Self::cell(cx.tree(), child, columns.len() - 1, rows.len() - 1);
            let x = columns[cell.columns.start];
            let y = rows[cell.rows.start];
            cx.arrange(
                child,
                Rect::new(x, y, columns[cell.columns.end] - x, rows[cell.rows.end] - y),
            );
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
