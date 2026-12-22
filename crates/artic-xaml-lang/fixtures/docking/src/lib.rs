//! The fixture app's `Dock` has a `Palette` of brushes and an attached `Slot` property that only
//! its children may carry. `Swatches` is a node that holds brushes as its content.

use artic_core::property::Property;
use artic_element::Children;
use artic_macros::UiType;
use artic_render::{Brush, Color};

/// The panel's optional accents and its ordered collection of brushes.
#[derive(Debug, Clone, Default, PartialEq, UiType)]
#[ui(value)]
#[non_exhaustive]
pub struct Palette {
    /// A number written as text.
    #[ui]
    pub weight: Option<f32>,
    /// An explicitly nullable brush.
    #[ui]
    pub tint: Option<Brush>,
    /// A brush written as an object.
    #[ui]
    pub accent: Option<Brush>,
    /// One item for each brush element in the collection.
    #[ui(content)]
    pub items: Vec<Brush>,
    revision: u32,
}

impl Palette {
    /// The private revision that markup leaves at its default.
    pub fn revision(&self) -> u32 {
        self.revision
    }
}

/// A preset with one default brush and room for two brushes in markup.
#[derive(Debug, Clone, PartialEq, UiType)]
#[ui(value)]
pub struct Shades {
    /// The brushes in the preset.
    #[ui(content(max = 2))]
    pub brushes: Vec<Brush>,
}

impl Default for Shades {
    fn default() -> Self {
        Self {
            brushes: vec![Brush::from(Color::rgb(0, 255, 0))],
        }
    }
}

/// A node with an ordered collection of brushes.
#[derive(Debug, UiType)]
pub struct Swatches {
    /// The preset written as a property element.
    #[ui]
    pub preset: Property<Shades>,
    /// The brushes written inside the element.
    #[ui(content)]
    pub brushes: Vec<Brush>,
}

/// Holds children, each placed in the slot its attached `Dock.Slot` gives.
#[derive(Debug, UiType)]
#[ui(attached(name = "Slot", ty = usize, target = children))]
pub struct Dock {
    /// The panel's palette.
    #[ui]
    pub palette: Property<Palette>,
    /// The children.
    #[ui(content)]
    pub children: Children,
}
