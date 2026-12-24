/// A function whose release build holds no hot reload service, and, built with `testing`, one that
/// holds the service's thread name, as the facade's `testing` feature compiles the service in.
pub fn compiled() -> u32 {
    7
}

/// The thread name, only in the build the check makes as its positive control.
#[cfg(feature = "testing")]
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}

/// The overlay name in the positive control.
#[cfg(feature = "testing")]
pub fn overlay_name() -> &'static str {
    "artic-reload-overlay"
}
