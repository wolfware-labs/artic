//! Test utilities for artic: golden images, headless layout, shared scenes, the test text engine,
//! a renderer and a host context that do nothing, and a windowless host whose loop wakes the app
//! when its waker runs, and helpers that build another cargo project against this checkout
//! ([`workspace`]). [`serialize_tree`] prints a tree for comparison. A headless host
//! (`TestHost`, #101) is planned.

pub use artic_core::reactive::{LiveCounts, assert_no_reactive_leaks, live_counts};

pub mod doubles;
pub mod golden;
pub mod layout;
pub mod require;
pub mod scenes;
mod serialize;
pub use serialize::serialize_tree;
pub mod text;
pub mod workspace;

/// Whether the environment variable `name` is `1`.
fn flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| value == "1")
}

#[doc(hidden)]
pub mod __private {
    pub use accesskit;
    pub use artic_element::{AccessCx, Element, RenderCx, element_type};
    pub use artic_render::SceneBuilder;
}
