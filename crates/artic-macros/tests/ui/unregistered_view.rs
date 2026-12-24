use artic_macros::UiType;

#[derive(Debug, UiType)]
#[ui(unregistered, view = views)]
struct LocalType;

fn main() {}
