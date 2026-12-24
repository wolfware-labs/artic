/// The watcher's thread name.
#[cfg(feature = "testing")]
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}

/// The overlay root's name.
#[cfg(feature = "xaml-hot-reload")]
pub fn overlay_name() -> &'static str {
    "artic-reload-overlay"
}
