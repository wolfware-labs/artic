// A wait for a count shared by the facade's tests.

/// Whether `read` returns `count` within two seconds, read every 10 ms.
pub fn reaches(count: usize, read: fn() -> usize) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while read() != count {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}
