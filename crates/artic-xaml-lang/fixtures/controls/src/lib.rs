//! A control crate the fixture app's namespace map names and no view uses, so its types reach the
//! app's registry only through the generated files' `use` lines.

use artic_core::property::Property;
use artic_macros::{UiEnum, UiType, ui_static};

/// The shape of the gauge's scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, UiEnum)]
pub enum GaugeStyle {
    /// A round dial.
    #[default]
    Dial,
    /// A row of bars.
    Bars,
}

/// An exposed number.
#[ui_static(expose)]
pub const WIDE: f32 = 36.0;

/// An exposed integer stored in a static.
#[ui_static(expose)]
pub static LAYER: i32 = 3;

/// An exposed flag.
#[ui_static(expose)]
pub const ENABLED: bool = true;

/// An exposed enum value.
#[ui_static(expose)]
pub const STYLE: GaugeStyle = GaugeStyle::Bars;

/// A number only compiled views and hot reload can name.
#[ui_static]
pub const PRIVATE: f32 = 48.0;

/// A control no view uses.
#[derive(Debug, UiType)]
pub struct Gauge {
    /// The value shown.
    #[ui]
    pub value: Property<f32>,
}
