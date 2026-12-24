/// A function whose release build holds the service's thread name, as if the service were compiled
/// in.
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}

/// The overlay name in the positive control.
#[cfg(feature = "testing")]
pub fn overlay_name() -> &'static str {
    "artic-reload-overlay"
}
