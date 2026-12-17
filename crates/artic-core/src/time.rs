//! A time source for measuring work in a frame.
//!
//! Dispatcher timers, warnings about long tasks and browser tasks can use the same clock.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Monotonic time since an epoch chosen by the host. Clones share the same time source.
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> Duration + Send + Sync>);

impl Clock {
    /// Makes a clock from a function that returns elapsed time since a fixed epoch.
    /// The function must never return an earlier time than its previous reading.
    #[must_use]
    pub fn new(read: impl Fn() -> Duration + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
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
