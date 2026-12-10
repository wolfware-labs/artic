// The runner as the thread other threads post to. The dispatcher takes one wake hook at a time,
// process-wide, and a started runner holds it, so this test lives in a file of its own.

mod common;

use artic_core::dispatcher::Dispatcher;
use artic_platform::AppHandler;
use common::{Context, Counter, counting, one_window};
use pretty_assertions::assert_eq;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

// A started runner wakes the host's loop when another thread posts, and runs the task when the
// loop calls it back.
#[test]
fn post_from_another_thread_wakes_the_loop_and_runs() {
    let mut runner = one_window(Counter::default());
    let mut cx = Context::default();
    let wakes = Arc::new(AtomicUsize::new(0));
    runner.started(&mut cx, counting(&wakes));
    let ran = Arc::new(AtomicBool::new(false));
    let task_ran = Arc::clone(&ran);

    thread::spawn(move || Dispatcher::post(move || task_ran.store(true, Ordering::Relaxed)))
        .join()
        .unwrap();
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(!ran.load(Ordering::Relaxed), "the task waits for the loop");

    runner.woken(&mut cx);
    assert!(ran.load(Ordering::Relaxed));
}
