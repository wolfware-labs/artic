//! The host's monotonic time source.
//!
//! The dispatcher's timers (#79) and the frame's stage times (#477) read it.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Monotonic time since an epoch chosen by the host. Clones share the same time source.
/// Like `artic_platform::Waker`, a clock is `Send + Sync` so a clone can travel with work sent
/// to another thread. If a source isn't thread-safe, the function can look it up on each read
/// without capturing it. A browser host reads `performance.now()` from the window each time.
/// Its readings share an origin with the window's `requestAnimationFrame` timestamps.
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> Duration + Send + Sync>);

impl Clock {
    /// Makes a clock from a function that returns elapsed time since a fixed epoch.
    /// The function must never return an earlier time than its previous reading.
    #[must_use]
    pub fn new(read: impl Fn() -> Duration + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    /// A clock that always reads zero, for tests and for use before the host starts.
    #[must_use]
    pub fn frozen() -> Clock {
        Clock::new(|| Duration::ZERO)
    }

    /// Reads the clock before and after running `run`. Returns its result and the time
    /// between those two readings, saturating at zero.
    #[must_use]
    pub fn measure<T>(&self, run: impl FnOnce() -> T) -> (T, Duration) {
        let start = self.now();
        let result = run();
        (result, self.now().saturating_sub(start))
    }

    /// Reads the time elapsed since this clock's epoch.
    #[must_use]
    pub fn now(&self) -> Duration {
        (self.0)()
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Clock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static_assertions::assert_impl_all!(Clock: Clone, Send, Sync);

    // A frozen clock and its clones always read zero.
    #[test]
    fn frozen_reads_zero_every_time() {
        let clock = Clock::frozen();
        assert_eq!(clock.now(), Duration::ZERO);
        assert_eq!(clock.now(), Duration::ZERO);
        assert_eq!(clock.clone().now(), Duration::ZERO);
    }

    // Measuring runs the closure between exactly two readings and returns its value.
    #[test]
    fn measure_returns_the_value_and_elapsed_time() {
        let clock = crate::testing::scripted(&[2, 9]);
        let value = String::from("frame");
        let (result, spent) = clock.measure(move || value);

        assert_eq!(result, "frame");
        assert_eq!(spent, Duration::from_millis(7));
    }

    // A reading preserves the full duration the host supplies.
    #[test]
    fn now_returns_the_hosts_reading() {
        let clock = Clock::new(|| Duration::from_nanos(123));
        assert_eq!(clock.now(), Duration::from_nanos(123));
    }

    // Formatting a clock never calls its time source.
    #[test]
    fn debug_leaves_the_clock_alone() {
        let clock = Clock::new(|| panic!("unexpected time read"));
        assert_eq!(format!("{clock:?}"), "Clock");
    }
}
