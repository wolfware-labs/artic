//! Names the targets where winit supplies key text with all modifiers applied.

use cfg_aliases::cfg_aliases;

/// Mirrors winit's modifier supplement with both X11 and Wayland enabled.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    cfg_aliases! {
        modifier_supplement: { any(
            target_os = "windows",
            all(unix, not(any(target_os = "ios", target_os = "android", target_os = "emscripten")))
        ) },
    }
}
