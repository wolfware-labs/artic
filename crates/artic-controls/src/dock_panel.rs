use crate::Panel;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::geometry::{Rect, Size, Thickness};
use artic_layout::{ArrangeCx, MeasureCx, finite};
use artic_macros::{UiEnum, element};
use artic_render::SceneBuilder;

/// The edge of the remaining space that a child of a [`DockPanel`] takes a strip from.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, UiEnum)]
pub enum Dock {
    /// The left edge, the default.
    #[default]
    Left,
    /// The top edge.
    Top,
    /// The right edge.
    Right,
    /// The bottom edge.
    Bottom,
}

/// Docks each child in order to its edge of the space left by earlier children.
/// A child without an explicit `Dock` docks to the left.
#[element]
#[ui(attached(name = "Dock", ty = Dock, affects = parent_layout, target = children))]
#[derive(Debug)]
pub struct DockPanel {
    /// The background.
    #[ui(flatten)]
    pub panel: Panel,
    /// The children, in docking order.
    #[ui(content)]
    pub children: Children,
    /// Whether the last child in layout fills the remaining space regardless of its edge.
    /// True by default.
    #[ui(affects = layout, default = true)]
    pub last_child_fill: Property<bool>,
}

impl ElementImpl for DockPanel {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let mut used = Size::ZERO;
        let mut extent = Size::ZERO;
        for child in cx.children() {
            let remaining = Size::new(
                finite::add(available.width, -used.width).max(0.0),
                finite::add(available.height, -used.height).max(0.0),
            );
            let desired = cx.measure(child, remaining);
            let width = finite::add(used.width, desired.width);
            let height = finite::add(used.height, desired.height);
            match Self::dock(cx.tree(), child) {
                Dock::Left | Dock::Right => {
                    used.width = width;
                    extent.height = extent.height.max(height);
                }
                Dock::Top | Dock::Bottom => {
                    used.height = height;
                    extent.width = extent.width.max(width);
                }
            }
        }
        Size::new(used.width.max(extent.width), used.height.max(extent.height))
    }

    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        let fill = self.last_child_fill.get();
        let mut remaining = Rect::from_size(size);
        let mut children = cx.children().peekable();
        while let Some(child) = children.next() {
            if fill && children.peek().is_none() {
                cx.arrange(child, remaining);
                break;
            }
            let desired = cx.desired(child);
            let width = desired.width.min(remaining.width);
            let height = desired.height.min(remaining.height);
            let (strip, taken) = match Self::dock(cx.tree(), child) {
                Dock::Left => (
                    Rect { width, ..remaining },
                    Thickness::new(width, 0.0, 0.0, 0.0),
                ),
                Dock::Top => (
                    Rect {
                        height,
                        ..remaining
                    },
                    Thickness::new(0.0, height, 0.0, 0.0),
                ),
                Dock::Right => (
                    Rect {
                        x: finite::add(remaining.x, remaining.width - width),
                        width,
                        ..remaining
                    },
                    Thickness::new(0.0, 0.0, width, 0.0),
                ),
                Dock::Bottom => (
                    Rect {
                        y: finite::add(remaining.y, remaining.height - height),
                        height,
                        ..remaining
                    },
                    Thickness::new(0.0, 0.0, 0.0, height),
                ),
            };
            cx.arrange(child, strip);
            remaining = remaining.deflate(taken);
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
