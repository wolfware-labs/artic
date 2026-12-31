use artic_core::tree::NodeId;
use artic_macros::{UiType, ui_static};

#[ui_static]
pub const OPTIONAL: Option<f32> = Some(2.0);

#[ui_static]
pub const TEXT: &'static str = "text";

#[ui_static]
pub static NODE: NodeId = panic!();

#[derive(Debug, UiType)]
pub struct Widget;

#[ui_static]
pub const WIDGET: Widget = Widget;

fn main() {}
