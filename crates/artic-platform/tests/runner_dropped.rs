// A dropped runner and the thread other threads post to. The dispatcher's posted queue is
// process-wide, so this test lives in a file of its own.

mod common;

use artic_core::dispatcher::Dispatcher;
use artic_platform::AppHandler;
use common::{Context, Counter, counting, one_window};
use pretty_assertions::assert_eq;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

/// Posts a task from another thread that sets `ran` when it runs.
fn post_setting(ran: &Arc<AtomicBool>) {
    let task_ran = Arc::clone(ran);
    thread::spawn(move || Dispatcher::post(move || task_ran.store(true, Ordering::Relaxed)))
        .join()
        .unwrap();
}

// A dropped runner no longer wakes its host or holds its waker, and the tasks posted before the
// drop that it never ran, and after the drop, wait for the next runner, which runs them.
#[test]
fn dropped_runner_stops_waking_and_leaves_posts_for_the_next() {
    let mut cx = Context::default();
    let first_wakes = Arc::new(AtomicUsize::new(0));
    let mut first = one_window(Counter::default());
    first.started(&mut cx, counting(&first_wakes));
    let before = Arc::new(AtomicBool::new(false));
    post_setting(&before);
    assert_eq!(
        first_wakes.load(Ordering::Relaxed),
        1,
        "the started runner didn't wake its host"
    );

    drop(first);
    assert_eq!(
        Arc::strong_count(&first_wakes),
        1,
        "the dropped runner's waker is still held"
    );
    let after = Arc::new(AtomicBool::new(false));
    post_setting(&after);
    assert_eq!(
        first_wakes.load(Ordering::Relaxed),
        1,
        "the dropped runner woke its host"
    );

    let second_wakes = Arc::new(AtomicUsize::new(0));
    let mut second = one_window(Counter::default());
    second.started(&mut cx, counting(&second_wakes));
    assert!(
        before.load(Ordering::Relaxed),
        "the next runner didn't run the task posted before the drop"
    );
    assert!(
        after.load(Ordering::Relaxed),
        "the next runner didn't run the task posted after the drop"
    );
}
