//! Waking a host's loop from another thread.

use artic_core::dispatcher::{Dispatcher, WakeHook, WakeTaken};
use std::fmt::{Debug, Formatter, Result};
use std::sync::{Arc, Mutex, PoisonError};

/// Wakes a host's loop from any thread, so it calls
/// [`AppHandler::woken`](crate::AppHandler::woken) there.
///
/// A host builds one in its loop and hands it to
/// [`AppHandler::started`](crate::AppHandler::started), and another thread wakes the loop through
/// it, such as when it posts work for the UI thread. The hook is the host's: `artic-winit` sends an
/// event through winit's loop proxy.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// A waker that runs `wake` on each [`wake`](Waker::wake), from whichever thread calls it.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Waker {
        Waker(Arc::new(wake))
    }

    /// Wakes the loop.
    pub fn wake(&self) {
        (self.0)();
    }
}

impl Debug for Waker {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str("Waker")
    }
}

/// The dispatcher's wake hook, claimed before a host starts, so the app that will run on this
/// thread has it before anything of the app is built.
///
/// [`Runner::hold_wake`](crate::Runner::hold_wake) gives the claim to the app's runner, which hands
/// it the host's [`Waker`] when the loop starts. Until then a post from another thread wakes no
/// one, and its task waits for the start, whose first drain runs it. Dropping the claim, or the
/// runner that holds it, removes the hook. Posted tasks run on the thread that took the claim, so
/// it can't be sent to another thread: the runner that holds it runs there.
#[derive(Debug)]
pub struct WakeClaim {
    _hook: WakeHook,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl WakeClaim {
    /// Claims the wake hook for the current thread.
    ///
    /// # Errors
    ///
    /// [`WakeTaken`] while another hook is installed, from any thread, such as another app's
    /// runner.
    pub fn take() -> std::result::Result<WakeClaim, WakeTaken> {
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let forward = Arc::clone(&waker);
        let hook = Dispatcher::set_wake(move || {
            let waker = forward
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(waker) = waker {
                waker.wake();
            }
        })?;
        Ok(WakeClaim { _hook: hook, waker })
    }

    /// Makes `waker` the one each post wakes from now on.
    pub(crate) fn connect(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use static_assertions::{assert_impl_all, assert_not_impl_any};
    use std::sync::atomic::{AtomicUsize, Ordering};

    assert_impl_all!(Waker: Send, Sync, Clone);
    assert_not_impl_any!(WakeClaim: Send, Sync);

    // A waker cloned to another thread runs its hook there.
    #[test]
    fn waker_is_send_and_runs_its_hook() {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&count);
        let waker = Waker::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });

        let clone = waker.clone();
        std::thread::spawn(move || clone.wake()).join().unwrap();

        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}
