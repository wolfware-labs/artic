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

/// A measured child with its two sizing rules and its cell.
struct Child {
    node: NodeId,
    cell: Cell,
    horizontal: Kind,
    vertical: Kind,
}

impl Tracks {
    /// Reads a child's attached values once before sizing the tracks.
    fn child(&self, tree: &UiTree, node: NodeId) -> Child {
        let cell = Grid::cell(tree, node, self.columns.len(), self.rows.len());
        Child {
            node,
            cell,
            horizontal: self.columns.kind(cell.columns),
            vertical: self.rows.kind(cell.rows),
        }
    }

    /// Measures content before star space is known.
    fn measure_content(&mut self, cx: &mut MeasureCx<'_>, child: &Child) {
        let Cell { columns, rows } = child.cell;
        let unconstrained = |axis: &Axis, span, kind| {
            if kind == Kind::Star {
                f32::INFINITY
            } else {
                axis.constraint(span, kind)
            }
        };
        let constraint = Size::new(
            unconstrained(&self.columns, columns, child.horizontal),
            unconstrained(&self.rows, rows, child.vertical),
        );
        let desired = cx.measure(child.node, constraint);
        self.columns.grow(columns, desired.width);
        self.rows.grow(rows, desired.height);
    }

    /// Measures at resolved star sizes and records the child's required share.
    fn measure_stars(&mut self, cx: &mut MeasureCx<'_>, child: &Child) {
        let Cell { columns, rows } = child.cell;
        let constraint = Size::new(
            self.columns.constraint(columns, child.horizontal),
            self.rows.constraint(rows, child.vertical),
        );
        let desired = cx.measure(child.node, constraint);
        if child.horizontal == Kind::Star {
            self.columns.require(columns, desired.width);
        }
        if child.vertical == Kind::Star {
            self.rows.require(rows, desired.height);
        }
    }
}

impl Grid {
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
        for child in &children {
            if child.horizontal == Kind::Auto
                || child.vertical == Kind::Auto
                || (child.horizontal == Kind::Fixed && child.vertical == Kind::Fixed)
            {
                tracks.measure_content(cx, child);
            }
        }
        tracks.columns.resolve();
        tracks.rows.resolve();
        for child in &children {
            if child.horizontal == Kind::Star || child.vertical == Kind::Star {
                tracks.measure_stars(cx, child);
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
