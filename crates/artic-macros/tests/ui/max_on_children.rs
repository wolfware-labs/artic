use artic_element::Children;
use artic_macros::UiType;

#[derive(Debug, UiType)]
struct Panel {
    #[ui(content(max = 2))]
    children: Children,
}

fn main() {}
