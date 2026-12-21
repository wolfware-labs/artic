use crate::Panel;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, MeasureCx, finite};
use artic_macros::element;
use artic_render::SceneBuilder;

/// A panel whose children choose their own sizes and offsets from its edges.
/// It measures each child without constraints and asks for zero space itself.
/// Children keep their natural size and may extend outside the canvas. Left takes priority over
/// Right and Top over Bottom. Non-finite offsets count as unset. With neither offset set on an
/// axis, the child starts at zero.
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

    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        for child in cx.children() {
            let desired = cx.desired(child);
            let tree = cx.tree();
            let x = place(
                offset(Self::left(tree, child)),
                offset(Self::right(tree, child)),
                size.width,
                desired.width,
            );
            let y = place(
                offset(Self::top(tree, child)),
                offset(Self::bottom(tree, child)),
                size.height,
                desired.height,
            );
            cx.arrange(child, Rect::new(x, y, desired.width, desired.height));
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}

/// Only a finite offset selects an edge.
fn offset(value: Option<f32>) -> Option<f32> {
    value.filter(|offset| offset.is_finite())
}

/// The child's start coordinate along one axis, measured from the chosen edge.
fn place(start: Option<f32>, end: Option<f32>, extent: f32, length: f32) -> f32 {
    match (start, end) {
        (Some(start), _) => start,
        (None, Some(end)) => finite::add(finite::add(extent, -length), -end),
        (None, None) => 0.0,
    }
}
