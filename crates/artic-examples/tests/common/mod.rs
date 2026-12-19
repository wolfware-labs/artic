use artic_core::error::Chain;
use artic_test::require;
use x11rb::rust_connection::RustConnection;

/// Checks that the test can open a window on an X server.
pub fn x11() -> bool {
    if cfg!(any(target_os = "macos", windows)) {
        require::no_display("the window test reads pixels from an X server");
        return false;
    }
    if let Err(error) = RustConnection::connect(None) {
        require::no_display(format!("no X server answers: {error}"));
        return false;
    }
    true
}

/// Opens a renderer or skips the test when no usable adapter is available.
pub fn renderer() -> Option<artic_vello::Renderer> {
    match artic_vello::Renderer::new() {
        Ok(renderer) => Some(renderer),
        Err(
            error @ (artic_vello::Error::Adapter(_) | artic_vello::Error::UnsupportedAdapter(_)),
        ) => {
            require::no_gpu(Chain(&error));
            None
        }
        Err(error) => panic!("the renderer failed to start: {}", Chain(&error)),
    }
}
