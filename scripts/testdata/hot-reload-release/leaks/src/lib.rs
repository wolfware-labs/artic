/// A function whose release build holds the service's thread name, as if the service were compiled
/// in.
pub fn thread_name() -> &'static str {
    "artic-hot-reload"
}
