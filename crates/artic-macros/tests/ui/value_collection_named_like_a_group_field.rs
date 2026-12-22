use artic_core::property::Property;
use artic_macros::{UiProperties, UiType};

#[derive(Debug, Clone, Default, UiType)]
#[ui(value)]
struct Stop {
    #[ui]
    offset: f32,
}

#[derive(Debug, UiProperties)]
struct Settings {
    #[ui]
    stops: Property<usize>,
}

#[derive(Debug, UiType)]
struct Rack {
    #[ui(flatten)]
    settings: Settings,
    #[ui(content)]
    stops: Vec<Stop>,
}

fn main() {}
