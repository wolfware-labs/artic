// Integration tests for `Dispatcher::post`, which reaches the UI thread from other threads. The
// posted queue is process-wide, so these tests live in a file of their own and take turns.

use artic_core::dispatcher::{Dispatcher, WakeHook};
use artic_core::testing::{rerun, run_child};
use pretty_assertions::assert_eq;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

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

/// A wake hook's capture that posts from another thread as it drops, and records in `got_through`
/// whether that post finished within five seconds, which it can't while the posted queue is locked.
struct PostsWhenDropped {
  got_through: Arc<AtomicBool>,
}

impl Drop for PostsWhenDropped {
  fn drop(&mut self) {
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
      Dispatcher::post(|| {});
      let _ = done.send(());
    });
    let got_through = finished.recv_timeout(Duration::from_secs(5)).is_ok();
    self.got_through.store(got_through, Ordering::Relaxed);
  }
}

/// Installs a wake hook holding a [`PostsWhenDropped`] that records in `got_through`.
fn hook_that_posts_when_dropped(got_through: &Arc<AtomicBool>) -> WakeHook {
  let capture = PostsWhenDropped {
    got_through: Arc::clone(got_through),
  };
  Dispatcher::set_wake(move || {
    let _keep = &capture;
  })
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
  let _hook = Dispatcher::set_wake(|| {});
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
  let _hook = Dispatcher::set_wake(|| {});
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
  let _hook = Dispatcher::set_wake(|| {});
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
  let _hook = Dispatcher::set_wake(move || {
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

    let _hook = Dispatcher::set_wake(|| {});
    assert!(log.lock().unwrap().is_empty(), "installing the hook ran a posted task");
    Dispatcher::run_pending();
    assert_eq!(*log.lock().unwrap(), ["posted"]);
    return;
  }
  run_child(&mut rerun(
    "task_posted_before_any_wake_hook_waits_for_the_first",
    NO_HOOK_CHILD,
  ));
}

// Dropping the hook removes it: a later post doesn't call it, and the hook's captures are released.
#[test]
fn dropping_the_hook_stops_its_wakes_and_releases_its_captures() {
  let _turn = take_turn();
  let wakes = Arc::new(AtomicUsize::new(0));
  let hook_wakes = Arc::clone(&wakes);
  let hook = Dispatcher::set_wake(move || {
    hook_wakes.fetch_add(1, Ordering::Relaxed);
  });

  drop(hook);
  assert_eq!(Arc::strong_count(&wakes), 1, "the dropped hook still holds its captures");
  let log = Log::default();
  post_from_another_thread(append(&log, "posted"));

  assert_eq!(wakes.load(Ordering::Relaxed), 0);
  let _next = Dispatcher::set_wake(|| {});
  Dispatcher::run_pending();
}

// Dropping a hook that a later `set_wake` replaced leaves the later hook and its thread in place.
#[test]
fn dropping_a_replaced_hook_leaves_the_newer_one() {
  let _turn = take_turn();
  let older = Dispatcher::set_wake(|| {});
  let wakes = Arc::new(AtomicUsize::new(0));
  let hook_wakes = Arc::clone(&wakes);
  let _newer = Dispatcher::set_wake(move || {
    hook_wakes.fetch_add(1, Ordering::Relaxed);
  });

  drop(older);
  let log = Log::default();
  post_from_another_thread(append(&log, "posted"));
  Dispatcher::run_pending();

  assert_eq!(wakes.load(Ordering::Relaxed), 1);
  assert_eq!(*log.lock().unwrap(), ["posted"]);
}

// A task posted after the hook dropped waits, even on the thread that held it, and runs on the
// thread of the next hook, at its next `run_pending`.
#[test]
fn task_posted_after_the_hook_dropped_waits_for_the_next_hook() {
  let _turn = take_turn();
  drop(Dispatcher::set_wake(|| {}));
  let log = Log::default();
  post_from_another_thread(append(&log, "posted"));

  Dispatcher::run_pending();
  assert!(log.lock().unwrap().is_empty(), "a posted task ran with no hook installed");

  let next_log = Arc::clone(&log);
  thread::spawn(move || {
    let _hook = Dispatcher::set_wake(|| {});
    Dispatcher::run_pending();
    assert_eq!(*next_log.lock().unwrap(), ["posted"]);
  })
  .join()
  .unwrap();
}

// A task posted before the hook dropped, which its thread never ran, waits for the next hook and
// runs on that hook's thread, at its next `run_pending`.
#[test]
fn task_posted_before_the_hook_dropped_waits_for_the_next_hook() {
  let _turn = take_turn();
  let hook = Dispatcher::set_wake(|| {});
  let log = Log::default();
  post_from_another_thread(append(&log, "posted"));

  drop(hook);

  let next_log = Arc::clone(&log);
  thread::spawn(move || {
    let _hook = Dispatcher::set_wake(|| {});
    Dispatcher::run_pending();
    assert_eq!(*next_log.lock().unwrap(), ["posted"]);
  })
  .join()
  .unwrap();
}

// A dropped hook is released outside the posted queue's lock, so its captures may post as they drop.
#[test]
fn dropped_hook_is_released_outside_the_lock() {
  let _turn = take_turn();
  let got_through = Arc::new(AtomicBool::new(false));
  let hook = hook_that_posts_when_dropped(&got_through);

  drop(hook);

  assert!(
    got_through.load(Ordering::Relaxed),
    "the dropped hook's captures couldn't post"
  );
  let _next = Dispatcher::set_wake(|| {});
  Dispatcher::run_pending();
}

// A hook a later `set_wake` replaced is released outside the posted queue's lock, so its captures
// may post as they drop.
#[test]
fn replaced_hook_is_released_outside_the_lock() {
  let _turn = take_turn();
  let got_through = Arc::new(AtomicBool::new(false));
  let _older = hook_that_posts_when_dropped(&got_through);

  let _newer = Dispatcher::set_wake(|| {});

  assert!(
    got_through.load(Ordering::Relaxed),
    "the replaced hook's captures couldn't post"
  );
  Dispatcher::run_pending();
}
