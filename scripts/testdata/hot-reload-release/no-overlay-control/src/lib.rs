/// The watcher's thread name.
#[cfg(feature = "testing")]
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}
