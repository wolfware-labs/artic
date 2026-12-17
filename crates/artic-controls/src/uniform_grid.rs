use crate::Panel;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, MeasureCx};
use artic_macros::element;
use artic_render::SceneBuilder;
use std::num::NonZeroUsize;

/// Places children in equal cells, filling each row from left to right.
/// Collapsed children take no cell. Children past the last cell get no layout.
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

struct Cells {
    rows: usize,
    columns: usize,
}

impl Cells {
    fn capacity(&self) -> usize {
        self.rows.saturating_mul(self.columns)
    }

    fn cell_size(&self, size: Size) -> Size {
        Size::new(
            size.width / self.columns as f32,
            size.height / self.rows as f32,
        )
    }
}

impl UniformGrid {
    fn cells(&self) -> Cells {
        Cells {
            rows: self.rows.get().map_or(1, NonZeroUsize::get),
            columns: self.columns.get().map_or(1, NonZeroUsize::get),
        }
    }
}

impl ElementImpl for UniformGrid {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let cells = self.cells();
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
        let cells = self.cells();
        let cell = cells.cell_size(size);
        for (index, child) in cx.children().take(cells.capacity()).enumerate() {
            let x = (index % cells.columns) as f32 * cell.width;
            let y = (index / cells.columns) as f32 * cell.height;
            cx.arrange(child, Rect::new(x, y, cell.width, cell.height));
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
