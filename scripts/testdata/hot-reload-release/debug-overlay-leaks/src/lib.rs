/// The watcher's thread name.
#[cfg(feature = "testing")]
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}

/// The overlay root's name.
#[cfg(any(feature = "testing", all(debug_assertions, not(feature = "xaml-hot-reload"))))]
pub fn overlay_name() -> &'static str {
    "artic-reload-overlay"
}
