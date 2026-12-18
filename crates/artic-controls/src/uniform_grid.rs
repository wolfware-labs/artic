use crate::Panel;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::finite;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, MeasureCx};
use artic_macros::element;
use artic_render::SceneBuilder;
use std::num::NonZeroUsize;

/// Places children in equal cells, filling each row from left to right.
/// Collapsed children take no cell. Children past the last cell get no layout.
///
/// With one count set, the other is the smallest positive count that fits all the children.
/// With neither set, the number of columns is the square root of the child count rounded up,
/// at least one. The rows then fit the children. Five children get three columns and two rows.
#[element]
#[derive(Debug)]
pub struct UniformGrid {
    /// The background.
    #[ui(flatten)]
    pub panel: Panel,
    /// The children, in order.
    #[ui(content)]
    pub children: Children,
    /// The number of rows. Unset by default.
    #[ui(affects = layout)]
    pub rows: Property<Option<NonZeroUsize>>,
    /// The number of columns. Unset by default.
    #[ui(affects = layout)]
    pub columns: Property<Option<NonZeroUsize>>,
}

/// The grid's row and column counts after filling in any missing counts.
struct Cells {
    rows: usize,
    columns: usize,
}

impl Cells {
    /// Keeps the specified counts and derives any others from the number of children.
    fn new(count: usize, rows: Option<NonZeroUsize>, columns: Option<NonZeroUsize>) -> Self {
        let count = count.max(1);
        let columns = match (columns, rows) {
            (Some(columns), _) => columns.get(),
            (None, Some(rows)) => count.div_ceil(rows.get()),
            (None, None) => {
                let side = count.isqrt();
                side + usize::from(side * side < count)
            }
        };
        let rows = rows.map_or_else(|| count.div_ceil(columns), NonZeroUsize::get);
        Self { rows, columns }
    }

    /// The number of cells, capped at `usize::MAX`.
    fn capacity(&self) -> usize {
        self.rows.saturating_mul(self.columns)
    }

    /// The size of one cell when the grid divides `size` evenly.
    fn cell_size(&self, size: Size) -> Size {
        Size::new(
            size.width / self.columns as f32,
            size.height / self.rows as f32,
        )
    }
}

impl UniformGrid {
    /// The grid dimensions for `count` children that take part in layout.
    fn cells(&self, count: usize) -> Cells {
        Cells::new(count, self.rows.get(), self.columns.get())
    }
}

impl ElementImpl for UniformGrid {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let cells = self.cells(cx.children().count());
        let offer = cells.cell_size(available);
        let mut largest = Size::ZERO;
        for child in cx.children().take(cells.capacity()) {
            let desired = cx.measure(child, offer);
            largest.width = largest.width.max(desired.width);
            largest.height = largest.height.max(desired.height);
        }
        Size::new(
            (largest.width * cells.columns as f32).min(f32::MAX),
            (largest.height * cells.rows as f32).min(f32::MAX),
        )
    }

    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        let cells = self.cells(cx.children().count());
        let cell = cells.cell_size(size);
        let mut x = 0.0;
        let mut y = 0.0;
        for (index, child) in cx.children().take(cells.capacity()).enumerate() {
            if index > 0 && index.is_multiple_of(cells.columns) {
                x = 0.0;
                y = finite::add(y, cell.height);
            }
            cx.arrange(child, Rect::new(x, y, cell.width, cell.height));
            x = finite::add(x, cell.width);
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The width rounds up to the next whole square root. The final row can be short.
    #[test]
    fn derives_both_counts_without_rounding_through_a_float() {
        let side = 1usize << (usize::BITS / 2);
        for (count, rows, columns) in [
            (0, 1, 1),
            (1, 1, 1),
            (2, 1, 2),
            (4, 2, 2),
            (5, 2, 3),
            (10, 3, 4),
            (usize::MAX, side, side),
        ] {
            let cells = Cells::new(count, None, None);
            assert_eq!(
                (cells.rows, cells.columns),
                (rows, columns),
                "{count} children"
            );
            assert!(cells.capacity() >= count);
        }
    }

    // Either fixed dimension leaves the other just large enough, with a minimum of one.
    #[test]
    fn derives_one_count_without_overflow() {
        let three = NonZeroUsize::new(3);
        for (count, other) in [
            (0, 1),
            (1, 1),
            (2, 1),
            (4, 2),
            (5, 2),
            (10, 4),
            (usize::MAX, usize::MAX / 3),
        ] {
            let by_row = Cells::new(count, three, None);
            let by_column = Cells::new(count, None, three);
            assert_eq!(
                (by_row.rows, by_row.columns),
                (3, other),
                "{count} children"
            );
            assert_eq!(
                (by_column.rows, by_column.columns),
                (other, 3),
                "{count} children"
            );
        }
    }
}
