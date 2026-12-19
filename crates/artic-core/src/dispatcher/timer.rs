//! Timer deadlines on the UI thread's host clock.

use super::Dispatcher;
use crate::time::Clock;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

type Key = (Duration, u64);

thread_local! {
    static CLOCK: RefCell<Option<Clock>> = const { RefCell::new(None) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static TIMERS: RefCell<BTreeMap<Key, Waker>> = const { RefCell::new(BTreeMap::new()) };
}

#[track_caller]
fn now() -> Duration {
    CLOCK
        .with_borrow(Clone::clone)
        .expect("set the dispatcher clock before creating a timer")
        .now()
}

/// Takes all due timers out of the map before calling any of their wakers.
pub(super) fn fire_due() {
    if TIMERS.with_borrow(BTreeMap::is_empty) {
        return;
    }
    let now = now();
    let due = TIMERS.with_borrow_mut(|timers| {
        let mut due = Vec::new();
        while let Some(entry) = timers.first_entry() {
            if entry.key().0 > now {
                break;
            }
            due.push(entry.remove());
        }
        due
    });
    for waker in due {
        waker.wake();
    }
}

#[derive(Debug)]
enum State {
    New(Duration),
    Registered(Key),
    Ready,
    Never,
}

/// A delay on the thread that created it. Dropping the timer removes its wake request.
#[derive(Debug)]
#[must_use = "a timer only requests a wake when polled"]
pub struct Timer {
    state: State,
    local: PhantomData<*const ()>,
}

impl Future for Timer {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        match self.state {
            State::New(deadline) => {
                let id = NEXT.get();
                NEXT.set(id.checked_add(1).expect("timer ids exhausted"));
                let key = (deadline, id);
                let waker = cx.waker().clone();
                TIMERS.with_borrow_mut(|timers| timers.insert(key, waker));
                self.state = State::Registered(key);
                Poll::Pending
            }
            State::Registered(key) => {
                let mut waker = cx.waker().clone();
                let waiting = TIMERS.with_borrow_mut(|timers| {
                    let current = timers.get_mut(&key)?;
                    std::mem::swap(current, &mut waker);
                    Some(())
                });
                if waiting.is_some() {
                    Poll::Pending
                } else {
                    self.state = State::Ready;
                    Poll::Ready(())
                }
            }
            State::Ready => Poll::Ready(()),
            State::Never => Poll::Pending,
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let State::Registered(key) = self.state {
            let _ = TIMERS.try_with(|timers| timers.borrow_mut().remove(&key));
        }
    }
}

impl Dispatcher {
    /// Sets this thread's time source until the next call, even if the host exits.
    /// Outstanding deadlines keep their numeric values and use the new clock's readings.
    pub fn set_clock(clock: Clock) {
        CLOCK.replace(Some(clock));
    }

    /// Returns a timer for `delay` from now. A zero delay is ready on the first poll.
    /// If the deadline would exceed [`Duration::MAX`], the timer never completes.
    ///
    /// The host sets the clock before the first drain. It stays set until the next
    /// [`set_clock`](Self::set_clock), which also changes the clock for existing deadlines.
    ///
    /// # Panics
    ///
    /// Panics if this thread has no dispatcher clock. During app construction, create the
    /// timer inside a [spawned future](Self::spawn) so it runs after the host starts.
    #[track_caller]
    pub fn timer(delay: Duration) -> Timer {
        let state = match now().checked_add(delay) {
            None => State::Never,
            Some(_) if delay.is_zero() => State::Ready,
            Some(deadline) => State::New(deadline),
        };
        Timer {
            state,
            local: PhantomData,
        }
    }

    /// The earliest registered timer deadline on this thread, in the host clock's time.
    #[must_use]
    pub fn next_deadline() -> Option<Duration> {
        TIMERS.with_borrow(|timers| timers.first_key_value().map(|(&(deadline, _), _)| deadline))
    }
}

#[cfg(test)]
mod tests {
    use crate::dispatcher::Dispatcher;
    use crate::dispatcher::tests::poll;
    use crate::testing::{ManualClock, scripted};
    use crate::time::Clock;
    use std::cell::Cell;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake, Waker};
    use std::time::Duration;

    const DELAY: Duration = Duration::from_millis(50);

    // The deadline starts at construction, even if the first poll comes later.
    #[test]
    fn timer_fires_after_duration() {
        let clock = ManualClock::default();
        Dispatcher::set_clock(clock.clock());
        let mut timer = Dispatcher::timer(DELAY);
        clock.advance(Duration::from_millis(49));
        assert!(poll(&mut timer).is_pending());
        Dispatcher::run_pending();
        assert!(poll(&mut timer).is_pending());

        clock.advance(Duration::from_millis(1));
        Dispatcher::run_pending();
        assert!(poll(&mut timer).is_ready());
        assert_eq!(Dispatcher::next_deadline(), None);
    }

    // A timer due after the drain starts wakes its task before the drain returns.
    #[test]
    fn timer_fires_during_a_drain() {
        let clock = ManualClock::default();
        Dispatcher::set_clock(clock.clock());
        let fired = Rc::new(Cell::new(false));
        let done = Rc::clone(&fired);
        Dispatcher::spawn(async move {
            let timer = Dispatcher::timer(DELAY);
            clock.advance(DELAY);
            timer.await;
            done.set(true);
        })
        .detach();

        Dispatcher::run_pending();
        assert!(fired.get());
    }

    // Earlier deadlines sort first, and a single drain wakes every timer due together.
    #[test]
    fn next_deadline_is_the_earliest() {
        let clock = ManualClock::default();
        Dispatcher::set_clock(clock.clock());
        let mut late = Dispatcher::spawn(Dispatcher::timer(DELAY * 2));
        let mut first = Dispatcher::spawn(Dispatcher::timer(DELAY));
        let mut second = Dispatcher::spawn(Dispatcher::timer(DELAY));
        Dispatcher::run_pending();
        assert_eq!(Dispatcher::next_deadline(), Some(DELAY));

        clock.advance(DELAY);
        Dispatcher::run_pending();
        assert!(poll(&mut first).is_ready());
        assert!(poll(&mut second).is_ready());
        assert!(poll(&mut late).is_pending());
        assert_eq!(Dispatcher::next_deadline(), Some(DELAY * 2));
    }

    // Dropping the only registered timer removes the wake request.
    #[test]
    fn dropped_timer_leaves_no_deadline() {
        Dispatcher::set_clock(Clock::frozen());
        let mut timer = Dispatcher::timer(DELAY);
        assert_eq!(Dispatcher::next_deadline(), None);
        assert!(poll(&mut timer).is_pending());
        assert_eq!(Dispatcher::next_deadline(), Some(DELAY));
        drop(timer);
        assert_eq!(Dispatcher::next_deadline(), None);
    }

    // A zero delay needs no dispatcher turn.
    #[test]
    fn zero_timer_is_ready_at_once() {
        Dispatcher::set_clock(Clock::frozen());
        assert!(poll(&mut Dispatcher::timer(Duration::ZERO)).is_ready());
        assert_eq!(Dispatcher::next_deadline(), None);
    }

    // An unrepresentable deadline never fires or asks the host to wake.
    #[test]
    fn overflowing_timer_stays_pending() {
        Dispatcher::set_clock(scripted(&[1]));
        let mut timer = Dispatcher::timer(Duration::MAX);
        assert!(poll(&mut timer).is_pending());
        Dispatcher::run_pending();
        assert!(poll(&mut timer).is_pending());
        assert_eq!(Dispatcher::next_deadline(), None);
    }

    // Timers need an epoch even before their first poll.
    #[test]
    #[should_panic(expected = "dispatcher clock")]
    fn timer_without_a_clock_panics() {
        drop(Dispatcher::timer(DELAY));
    }

    // Ordinary dispatch does not consume clock readings.
    #[test]
    fn no_timer_reads_no_clock() {
        Dispatcher::set_clock(scripted(&[]));
        Dispatcher::run_pending();
    }

    // Both new and outstanding deadlines are now judged against the second clock.
    #[test]
    fn a_second_set_clock_replaces_the_first() {
        let first = ManualClock::default();
        let second = ManualClock::default();
        Dispatcher::set_clock(first.clock());
        let mut old = Dispatcher::timer(DELAY);
        Dispatcher::set_clock(second.clock());
        let mut new = Dispatcher::timer(DELAY);
        assert!(poll(&mut old).is_pending());
        assert!(poll(&mut new).is_pending());

        first.advance(DELAY);
        Dispatcher::run_pending();
        assert!(poll(&mut old).is_pending());
        assert!(poll(&mut new).is_pending());
        second.advance(DELAY);
        Dispatcher::run_pending();
        assert!(poll(&mut old).is_ready());
        assert!(poll(&mut new).is_ready());
    }

    // Only the latest waker is called, after the timer map has been released.
    #[test]
    fn polling_again_replaces_the_waker() {
        #[derive(Default)]
        struct Counter(AtomicUsize);
        impl Wake for Counter {
            fn wake(self: Arc<Self>) {
                assert_eq!(Dispatcher::next_deadline(), None);
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        Dispatcher::set_clock(scripted(&[0, 50]));
        let mut timer = Dispatcher::timer(DELAY);
        assert!(poll(&mut timer).is_pending());
        let counter = Arc::new(Counter::default());
        let waker = Waker::from(Arc::clone(&counter));
        let mut cx = Context::from_waker(&waker);
        assert!(Pin::new(&mut timer).poll(&mut cx).is_pending());
        Dispatcher::run_pending();
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);
    }
}
