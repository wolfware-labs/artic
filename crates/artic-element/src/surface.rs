//! The roots a host presents: an [`Application`] and its [`Surface`]s, and the [`Desktop`] settings
//! a desktop host applies to them.

use crate::{AccessCx, Child, Children, ElementImpl};
use artic_core::property::Property;
use artic_layout::MeasureCx;
use artic_layout::geometry::Size;
use artic_macros::{UiEnum, UiType, element};

/// The root of an app's tree. Its logical children are the [`Surface`]s the host presents, and a
/// [`Desktop`] setting on it reaches every one of them. The host lays out each surface on its own,
/// so the application itself is never laid out.
#[element]
#[ui(code_type_root)]
#[derive(Debug)]
pub struct Application {
    /// The surfaces, in order.
    #[ui(content)]
    pub surfaces: Children,
}

impl ElementImpl for Application {}

/// A root the host presents as a window on a desktop or the whole screen on a phone.
///
/// The optional content fills the surface and determines its desired size. Overlays are visual
/// children only. They follow the content and share the surface's layout box.
///
/// Only an [`Application`]'s logical children are presented. Settings that mean something to one
/// platform family are attached properties of that family's owner, such as [`Desktop`].
#[element]
#[derive(Debug)]
pub struct Surface {
    /// The content, which fills the surface.
    #[ui(content)]
    pub child: Child,
    /// What the surface is called: its window's title, and its name to assistive technology.
    #[ui(affects = render)]
    pub title: Property<String>,
    /// Whether the host presents it. The user closing its window sets it to `false`; setting it
    /// to `true` again presents it again.
    #[ui(default = true)]
    pub is_open: Property<bool>,
}

impl ElementImpl for Surface {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let content = Child::get(cx.tree(), cx.node());
        let mut children = cx.children().peekable();
        let desired = children
            .next_if(|child| Some(*child) == content)
            .map_or(Size::ZERO, |child| cx.measure(child, available));
        let overlay_space = Size::new(
            if available.width.is_infinite() {
                desired.width
            } else {
                available.width
            },
            if available.height.is_infinite() {
                desired.height
            } else {
                available.height
            },
        );
        for child in children {
            cx.measure(child, overlay_space);
        }
        desired
    }

    fn accessibility(&self, _cx: &AccessCx<'_>, node: &mut accesskit::Node) {
        node.set_role(accesskit::Role::Window);
        node.set_label(self.title.get());
    }
}

/// The settings a desktop host applies to a [`Surface`]'s window, as attached properties.
///
/// Each inherits: set on the [`Application`], it reaches every surface; a style on `Surface` or a
/// local value overrides it for some. A host that isn't a desktop never reads them.
#[derive(Debug, UiType)]
#[ui(attached(name = "Width", ty = Option<f32>, target = any, inherits))]
#[ui(attached(name = "Height", ty = Option<f32>, target = any, inherits))]
#[ui(attached(name = "SizeToContent", ty = SizeToContent, affects = layout, target = any, inherits))]
#[ui(attached(name = "Chrome", ty = Chrome, target = any, inherits))]
pub struct Desktop;

/// Which axes of a window its content sizes. The user can't resize those axes.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, UiEnum)]
pub enum SizeToContent {
    /// Neither: the window has the size `Desktop.Width` and `Desktop.Height` give, or the host's.
    #[default]
    Manual,
    /// The width.
    Width,
    /// The height.
    Height,
    /// Both.
    WidthAndHeight,
}

impl SizeToContent {
    /// Whether content sizes the width.
    #[must_use]
    pub const fn width(self) -> bool {
        matches!(self, SizeToContent::Width | SizeToContent::WidthAndHeight)
    }

    /// Whether content sizes the height.
    #[must_use]
    pub const fn height(self) -> bool {
        matches!(self, SizeToContent::Height | SizeToContent::WidthAndHeight)
    }
}

/// Who draws a window's frame.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, UiEnum)]
pub enum Chrome {
    /// The OS draws the title bar and borders.
    #[default]
    System,
    /// The app draws everything.
    None,
}
