// A runner started while another wake hook lives. The dispatcher's wake hook is process-wide, so
// these tests live in a file of their own and take turns.

mod common;

use artic_core::dispatcher::{Dispatcher, WakeHook, WakeTaken};
use artic_core::testing::wake_turn;
use artic_platform::{AppHandler, Error, Host, Waker, run};
use artic_render::TargetKind;
use common::{Context, Counter, one_window};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::error::Error as _;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, ThreadId};

/// A host whose loop starts the app, in a context the test reads after, and ends.
struct Starts {
  cx: Rc<RefCell<Context>>,
}

impl Host for Starts {
  type Error = std::convert::Infallible;

  fn targets(&self) -> TargetKind {
    TargetKind::Pixels
  }

  fn run(self, mut app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
    let mut cx = self.cx.borrow_mut();
    app.started(&mut *cx, Waker::new(|| {}));
    Ok(())
  }
}

/// Installs a wake hook that counts its calls in `wakes`.
fn counting_hook(wakes: &Arc<AtomicUsize>) -> WakeHook {
  let hook_wakes = Arc::clone(wakes);
  Dispatcher::set_wake(move || {
    hook_wakes.fetch_add(1, Ordering::Relaxed);
  })
  .unwrap()
}

/// What running a one-window app on [`Starts`] left behind.
struct Ended {
  result: Result<(), Error>,
  cx: Context,
  reported: u32,
}

/// Runs a one-window app on [`Starts`], counting what reaches its `on_error` hooks.
fn run_one_window() -> Ended {
  let mut runner = one_window(Counter::default());
  let reported = Rc::new(Cell::new(0));
  let hook_reported = Rc::clone(&reported);
  runner.hooks().on_error(move |_| hook_reported.set(hook_reported.get() + 1));
  let cx = Rc::new(RefCell::new(Context::default()));
  let result = run(Starts { cx: Rc::clone(&cx) }, runner);
  Ended {
    result,
    cx: cx.take(),
    reported: reported.get(),
  }
}

/// Checks that `ended` is a run refused for the hook `owner` installed: it returned
/// `Error::WakeTaken` naming `owner` as its source, reported it once, asked the host to exit and
/// presented no window.
fn assert_refused(ended: Ended, owner: ThreadId) {
  let Err(error) = ended.result else {
    panic!("the run didn't fail");
  };
  assert!(matches!(error, Error::WakeTaken(_)), "{error:?}");
  assert_eq!(error.to_string(), "the runner couldn't install the dispatcher's wake hook");
  let source = error.source().and_then(|source| source.downcast_ref::<WakeTaken>());
  assert_eq!(source, Some(&WakeTaken { owner }));
  assert_eq!(ended.reported, 1, "the refusal didn't reach on_error once");
  assert!(ended.cx.exited, "the runner didn't ask the host to exit");
  assert!(ended.cx.opened.is_empty(), "the refused runner presented a window");
}

/// Checks that the hook counting in `wakes`, installed by this thread, still takes posts.
fn assert_hook_in_place(wakes: &Arc<AtomicUsize>) {
  let ran = Arc::new(AtomicUsize::new(0));
  let task_ran = Arc::clone(&ran);
  thread::spawn(move || {
    Dispatcher::post(move || {
      task_ran.fetch_add(1, Ordering::Relaxed);
    });
  })
  .join()
  .unwrap();
  assert_eq!(wakes.load(Ordering::Relaxed), 1, "the first hook wasn't called");
  Dispatcher::run_pending();
  assert_eq!(ran.load(Ordering::Relaxed), 1, "the first hook's thread didn't run the task");
}

// A runner started on the thread that holds a live wake hook ends its run with
// `Error::WakeTaken`, without presenting, and leaves the hook and its thread in place.
#[test]
fn runner_on_the_hooks_thread_ends_with_wake_taken() {
  let _turn = wake_turn();
  let wakes = Arc::new(AtomicUsize::new(0));
  let _first = counting_hook(&wakes);

  let ended = run_one_window();

  assert_refused(ended, thread::current().id());
  assert_hook_in_place(&wakes);
}

// A runner started on another thread while a wake hook lives ends its run with
// `Error::WakeTaken` naming the hook's thread, and leaves the hook and its thread in place.
#[test]
fn runner_on_another_thread_ends_with_wake_taken() {
  let _turn = wake_turn();
  let wakes = Arc::new(AtomicUsize::new(0));
  let _first = counting_hook(&wakes);
  let owner = thread::current().id();

  thread::spawn(move || assert_refused(run_one_window(), owner)).join().unwrap();

  assert_hook_in_place(&wakes);
}
