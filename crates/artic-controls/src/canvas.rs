use crate::Panel;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::MeasureCx;
use artic_layout::geometry::Size;
use artic_macros::element;
use artic_render::SceneBuilder;

/// A panel whose children choose their own sizes and offsets from its edges.
/// It measures each child without constraints and asks for zero space itself.
#[element]
#[ui(attached(name = "Left", ty = Option<f32>, affects = parent_arrange, target = children))]
#[ui(attached(name = "Top", ty = Option<f32>, affects = parent_arrange, target = children))]
#[ui(attached(name = "Right", ty = Option<f32>, affects = parent_arrange, target = children))]
#[ui(attached(name = "Bottom", ty = Option<f32>, affects = parent_arrange, target = children))]
#[derive(Debug)]
pub struct Canvas {
    /// The background.
    #[ui(flatten)]
    pub panel: Panel,
    /// The children, in order.
    #[ui(content)]
    pub children: Children,
}

impl ElementImpl for Canvas {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, _available: Size) -> Size {
        for child in cx.children() {
            cx.measure(child, Size::INFINITY);
        }
        Size::ZERO
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
