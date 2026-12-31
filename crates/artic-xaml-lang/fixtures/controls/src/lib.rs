//! A gauge and the registered items its fixture sets on all three kinds of properties.

use artic_core::property::Property;
use artic_macros::{UiEnum, UiProperties, UiType, ui_static};

/// The shape of the gauge's scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, UiEnum)]
pub enum GaugeStyle {
    /// A round dial.
    #[default]
    Dial,
    /// A row of bars.
    Bars,
}

/// A tick mark on the scale.
#[derive(Debug, Clone, Default, PartialEq, UiType)]
#[ui(value)]
pub struct Tick {
    /// The length of the mark.
    #[ui]
    pub length: f32,
}

/// An exposed tick mark.
#[ui_static(expose)]
pub static MAJOR: Tick = Tick { length: 12.0 };

/// An exposed number.
/// Keep its path, type and exposure in sync with `WIDE` in `artic-xaml-lang/tests/snapshots.rs`.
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

/// A group of properties controlling the scale.
#[derive(Debug, UiProperties)]
pub struct Scale {
    /// Where the scale starts.
    #[ui]
    pub minimum: Property<f32>,
    /// The number of tick marks.
    #[ui]
    pub ticks: Property<i32>,
    /// Whether the scale shows its tick marks.
    #[ui]
    pub marked: Property<bool>,
    /// The shape of the scale.
    #[ui]
    pub pattern: Property<GaugeStyle>,
}

/// A gauge with its own, grouped and attached properties.
#[derive(Debug, UiType)]
#[ui(attached(name = "Offset", ty = Option<f32>, target = any))]
#[ui(attached(name = "Index", ty = i32, target = any))]
#[ui(attached(name = "Pinned", ty = bool, target = any))]
#[ui(attached(name = "Display", ty = GaugeStyle, target = any))]
pub struct Gauge {
    /// The scale settings.
    #[ui(flatten)]
    pub scale: Scale,
    /// The level shown.
    #[ui]
    pub level: Property<i32>,
    /// Whether the gauge is active.
    #[ui]
    pub active: Property<bool>,
    /// The gauge style.
    #[ui]
    pub style: Property<GaugeStyle>,
    /// The value shown.
    #[ui]
    pub value: Property<f32>,
    /// Where the scale ends, if set.
    #[ui]
    pub maximum: Property<Option<f32>>,
    /// The mark at each numbered division.
    #[ui]
    pub major_tick: Property<Tick>,
    /// The mark between numbered divisions.
    #[ui]
    pub minor_tick: Property<Tick>,
}
