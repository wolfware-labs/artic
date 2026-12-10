/// A function whose build holds no thread name even with `testing`, as when the service's thread
/// is renamed and the check's marker no longer names it.
pub fn compiled() -> u32 {
    7
}
