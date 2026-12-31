use artic_macros::{UiEnum, UiType, ui_static};

#[derive(Debug, Clone, Copy, PartialEq, UiEnum)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Default, PartialEq, UiType)]
#[ui(value)]
pub struct Size {
    #[ui]
    width: f32,
}

#[ui_static]
pub const WIDE: f32 = 16.0;

#[ui_static(expose)]
pub static TALL: f32 = 24.0;

#[ui_static]
pub const SIDE: Side = Side::Left;

#[ui_static]
pub static SIZE: Size = Size { width: WIDE };

#[ui_static(expose)]
pub const EMPTY: String = String::new();

fn main() {
    assert_eq!(SIZE.width, WIDE);
    assert_eq!(TALL, 24.0);
    assert_eq!(SIDE, Side::Left);
    assert!(EMPTY.is_empty());
}
