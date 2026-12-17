use crate::Panel;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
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
    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
