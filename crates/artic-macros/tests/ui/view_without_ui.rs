use artic_macros::UiType;

mod login_view {
    #[derive(Debug)]
    pub struct View;
}

#[derive(Debug, UiType)]
#[ui(view = login_view)]
struct Login {
    #[ui(required)]
    session: login_view::View,
}

fn main() {}
