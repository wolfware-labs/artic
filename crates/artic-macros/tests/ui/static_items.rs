use artic_macros::ui_static;

#[ui_static]
pub fn value() -> f32 {
    2.0
}

#[ui_static]
pub static mut CHANGING: f32 = 2.0;

#[ui_static]
const PRIVATE: f32 = 2.0;

#[ui_static]
pub(crate) static RESTRICTED: f32 = 2.0;

#[ui_static]
pub const _: f32 = 2.0;

#[ui_static(public)]
pub const UNKNOWN: f32 = 2.0;

#[ui_static(expose, expose)]
pub const REPEATED: f32 = 2.0;

fn main() {}
