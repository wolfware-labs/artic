mod definitions;

pub use definitions::{ColumnDefinition, ColumnDefinitions, RowDefinition, RowDefinitions};

use crate::Panel;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_macros::element;
use artic_render::SceneBuilder;
use std::num::NonZeroUsize;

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

impl ElementImpl for Grid {
    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
