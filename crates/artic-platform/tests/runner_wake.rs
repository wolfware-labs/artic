// The runner as the thread other threads post to. The dispatcher's posted queue belongs to the last
// thread that started a runner, so this test lives in a file of its own.

mod common;

use artic_core::dispatcher::Dispatcher;
use artic_core::tree::UiTree;
use artic_platform::{AppHandler, Runner, Waker};
use common::{Context, Counter, application, column, engine};
use pretty_assertions::assert_eq;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

// A started runner wakes the host's loop when another thread posts, and runs the task when the
// loop calls it back.
#[test]
fn post_from_another_thread_wakes_the_loop_and_runs() {
  let mut tree = UiTree::new();
  let (root, _) = column(&mut tree, &[]);
  let (application, _) = application(&mut tree, &[("main", root)]);
  let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
  let mut cx = Context::default();
  let wakes = Arc::new(AtomicUsize::new(0));
  let waker_wakes = Arc::clone(&wakes);
  runner.started(
    &mut cx,
    Waker::new(move || {
      waker_wakes.fetch_add(1, Ordering::Relaxed);
    }),
  );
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
