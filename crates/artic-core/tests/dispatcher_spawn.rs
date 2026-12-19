// A wake from another thread uses the process-wide queue and its one wake hook.

use artic_core::dispatcher::Dispatcher;
use artic_core::testing::{counting_wake_hook, wake_turn};
use std::cell::Cell;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Poll, Waker};
use std::thread;

/// Starts a local future that hands out its first waker and finishes on its next poll.
fn pending_task() -> (Waker, Rc<Cell<bool>>) {
    let (send, receive) = mpsc::channel();
    let done = Rc::new(Cell::new(false));
    let result = Rc::clone(&done);
    let mut first = true;
    Dispatcher::spawn(poll_fn(move |cx| {
        if std::mem::take(&mut first) {
            send.send(cx.waker().clone()).unwrap();
            Poll::Pending
        } else {
            result.set(true);
            Poll::Ready(())
        }
    }))
    .detach();
    Dispatcher::run_pending();
    (receive.try_recv().unwrap(), done)
}

// A worker queues a single poll on the thread that owns the task.
#[test]
fn spawn_future_polled_after_wake() {
    let _turn = wake_turn();
    let wakes = Arc::new(AtomicUsize::new(0));
    let _hook = counting_wake_hook(&wakes);
    let (waker, done) = pending_task();

    thread::spawn(move || {
        waker.wake_by_ref();
        waker.wake();
    })
    .join()
    .unwrap();
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(!done.get());
    Dispatcher::run_pending();
    assert!(done.get());
}

// A misrouted wake cannot poll a different task, and a later local wake can retry.
#[test]
fn a_wake_routed_to_another_thread_still_reaches_the_owner() {
    let _turn = wake_turn();
    let (waker, done) = pending_task();
    let worker = waker.clone();

    thread::spawn(move || {
        let _hook = Dispatcher::set_wake(|| {}).unwrap();
        let (_, other) = pending_task();
        thread::spawn(move || worker.wake()).join().unwrap();
        Dispatcher::run_pending();
        assert!(!other.get());
    })
    .join()
    .unwrap();
    Dispatcher::run_pending();
    assert!(!done.get());
    waker.wake();
    Dispatcher::run_pending();
    assert!(done.get());
}

// With no hook the post stays queued, including across a local wake of the same task.
#[test]
fn a_wake_without_a_hook_waits_for_the_hook() {
    let _turn = wake_turn();
    let (waker, done) = pending_task();
    let worker = waker.clone();
    thread::spawn(move || worker.wake()).join().unwrap();
    waker.wake();
    Dispatcher::run_pending();
    assert!(!done.get());

    let _hook = Dispatcher::set_wake(|| {}).unwrap();
    Dispatcher::run_pending();
    assert!(done.get());
}
