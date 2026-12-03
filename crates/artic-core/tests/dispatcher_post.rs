// Integration tests for `Dispatcher::post`, which reaches the UI thread from other threads. The
// posted queue is process-wide, so these tests live in a file of their own and take turns.

use artic_core::dispatcher::Dispatcher;
use pretty_assertions::assert_eq;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

type Log = Arc<Mutex<Vec<&'static str>>>;

/// Makes the calling test the only one using the process-wide posted queue until the guard drops.
fn take_turn() -> MutexGuard<'static, ()> {
  static TURN: Mutex<()> = Mutex::new(());
  TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns a task that appends `entry` to `log`, from whichever thread runs it.
fn append(log: &Log, entry: &'static str) -> impl FnOnce() + Send + 'static {
  let log = Arc::clone(log);
  move || log.lock().unwrap().push(entry)
}

/// Posts `task` from a thread of its own and waits for that thread to finish.
fn post_from_another_thread(task: impl FnOnce() + Send + 'static) {
  thread::spawn(move || Dispatcher::post(task)).join().unwrap();
}

// A task posted from another thread runs on the thread that installed the wake hook, after the
// local tasks already queued and before those posted while the queue runs.
#[test]
fn posted_task_runs_on_the_owning_thread_before_later_local_tasks() {
  let _turn = take_turn();
  Dispatcher::set_wake(|| {});
  let log = Log::default();
  let later = append(&log, "local, posted while running");
  let first = append(&log, "local, queued before");
  Dispatcher::post_local(move || {
    first();
    Dispatcher::post_local(later);
  });
  post_from_another_thread(append(&log, "from another thread"));

  Dispatcher::run_pending();

  assert_eq!(
    *log.lock().unwrap(),
    ["local, queued before", "from another thread", "local, posted while running"]
  );
}

// A thread that didn't install the wake hook runs only its own queue, and leaves posted tasks for
// the owning thread.
#[test]
fn another_threads_run_pending_leaves_posted_tasks_queued() {
  let _turn = take_turn();
  Dispatcher::set_wake(|| {});
  let log = Log::default();
  post_from_another_thread(append(&log, "posted"));

  thread::spawn(Dispatcher::run_pending).join().unwrap();
  assert!(log.lock().unwrap().is_empty(), "another thread ran a posted task");

  Dispatcher::run_pending();
  assert_eq!(*log.lock().unwrap(), ["posted"]);
}

// A task posted while the owning thread's queue runs, here by one of its local tasks, joins the
// queue once it empties and runs in the same `run_pending`.
#[test]
fn task_posted_while_the_queue_runs_runs_in_the_same_call() {
  let _turn = take_turn();
  Dispatcher::set_wake(|| {});
  let log = Log::default();
  let posted = append(&log, "posted while running");
  Dispatcher::post_local(move || Dispatcher::post(posted));

  Dispatcher::run_pending();

  assert_eq!(*log.lock().unwrap(), ["posted while running"]);
}

// The wake hook runs once for each post, after the queue is released, so a hook that posts again
// doesn't deadlock.
#[test]
fn wake_hook_runs_once_per_post_and_may_post_again() {
  let _turn = take_turn();
  let log = Log::default();
  let wakes = Arc::new(AtomicUsize::new(0));
  let hook_wakes = Arc::clone(&wakes);
  let hook_log = Arc::clone(&log);
  Dispatcher::set_wake(move || {
    if hook_wakes.fetch_add(1, Ordering::Relaxed) == 0 {
      Dispatcher::post(append(&hook_log, "posted by the hook"));
    }
  });

  post_from_another_thread(append(&log, "posted"));
  Dispatcher::run_pending();

  assert_eq!(wakes.load(Ordering::Relaxed), 2);
  assert_eq!(*log.lock().unwrap(), ["posted", "posted by the hook"]);
}

/// Set in the child that `task_posted_before_any_wake_hook_waits_for_the_first` runs.
const NO_HOOK_CHILD: &str = "ARTIC_NO_HOOK_CHILD";

// A task posted before any thread installed a wake hook waits, and runs on the first thread that
// installs one, at its next `run_pending`. No other test may have installed a hook first, so the
// test runs itself again as a child process, alone.
#[test]
fn task_posted_before_any_wake_hook_waits_for_the_first() {
  if std::env::var_os(NO_HOOK_CHILD).is_some() {
    let log = Log::default();
    post_from_another_thread(append(&log, "posted"));
    Dispatcher::run_pending();
    assert!(log.lock().unwrap().is_empty(), "a posted task ran before any wake hook");

    Dispatcher::set_wake(|| {});
    assert!(log.lock().unwrap().is_empty(), "installing the hook ran a posted task");
    Dispatcher::run_pending();
    assert_eq!(*log.lock().unwrap(), ["posted"]);
    return;
  }
  let output = Command::new(std::env::current_exe().expect("the test binary"))
    .args([
      "task_posted_before_any_wake_hook_waits_for_the_first",
      "--exact",
      "--test-threads=1",
    ])
    .env(NO_HOOK_CHILD, "1")
    .output()
    .expect("the test binary runs");
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "{stdout}\n{stderr}");
  assert!(stdout.contains("1 passed"), "the child ran no test: {stdout}");
}
