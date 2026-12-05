// A dropped runner and the thread other threads post to. The dispatcher's posted queue is
// process-wide, so this test lives in a file of its own.

mod common;

use artic_core::dispatcher::Dispatcher;
use artic_platform::{AppHandler, Waker};
use common::{Context, Counter, one_window};
use pretty_assertions::assert_eq;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

/// A waker that counts its wakes in `wakes`.
fn counting(wakes: &Arc<AtomicUsize>) -> Waker {
  let wakes = Arc::clone(wakes);
  Waker::new(move || {
    wakes.fetch_add(1, Ordering::Relaxed);
  })
}

// A dropped runner no longer wakes its host or holds its waker, and a task posted after the drop
// waits for the next runner, which runs it.
#[test]
fn dropped_runner_stops_waking_and_leaves_posts_for_the_next() {
  let mut cx = Context::default();
  let first_wakes = Arc::new(AtomicUsize::new(0));
  let mut first = one_window(Counter::default());
  first.started(&mut cx, counting(&first_wakes));
  thread::spawn(|| Dispatcher::post(|| {})).join().unwrap();
  assert_eq!(
    first_wakes.load(Ordering::Relaxed),
    1,
    "the started runner didn't wake its host"
  );
  first.woken(&mut cx);

  drop(first);
  assert_eq!(Arc::strong_count(&first_wakes), 1, "the dropped runner's waker is still held");
  let ran = Arc::new(AtomicBool::new(false));
  let task_ran = Arc::clone(&ran);
  thread::spawn(move || Dispatcher::post(move || task_ran.store(true, Ordering::Relaxed)))
    .join()
    .unwrap();
  assert_eq!(first_wakes.load(Ordering::Relaxed), 1, "the dropped runner woke its host");

  let second_wakes = Arc::new(AtomicUsize::new(0));
  let mut second = one_window(Counter::default());
  second.started(&mut cx, counting(&second_wakes));
  assert!(ran.load(Ordering::Relaxed), "the next runner didn't run the waiting task");
}
