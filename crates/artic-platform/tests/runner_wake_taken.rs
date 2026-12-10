// A runner, and a claim on the wake hook, while another wake hook lives. The dispatcher's wake hook
// is process-wide, so these tests live in a file of their own and take turns.

mod common;

use artic_core::dispatcher::{Dispatcher, WakeTaken};
use artic_core::testing::{counting_wake_hook, wake_turn};
use artic_platform::{AppHandler, Error, Host, WakeClaim, Waker, run};
use artic_render::TargetKind;
use common::{Context, Counter, counting, one_window};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::error::Error as _;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, ThreadId};

/// A host whose loop records that it started, then starts the app and ends.
struct Starts {
    started: Rc<Cell<bool>>,
}

impl Host for Starts {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        self.started.set(true);
        app.started(&mut Context::default(), Waker::new(|| {}));
        Ok(())
    }
}

/// What running a one-window app on [`Starts`] left behind.
struct Ended {
    result: Result<(), Error>,
    host_started: bool,
    reported: u32,
}

/// Runs a one-window app on [`Starts`], counting what reaches its `on_error` hooks.
fn run_one_window() -> Ended {
    let mut runner = one_window(Counter::default());
    let reported = Rc::new(Cell::new(0));
    let hook_reported = Rc::clone(&reported);
    runner
        .hooks()
        .on_error(move |_| hook_reported.set(hook_reported.get() + 1));
    let started = Rc::new(Cell::new(false));
    let result = run(
        Starts {
            started: Rc::clone(&started),
        },
        runner,
    );
    Ended {
        result,
        host_started: started.get(),
        reported: reported.get(),
    }
}

/// Checks that `error` is `Error::WakeTaken` with the refusal of the hook `owner` installed as its
/// source.
fn assert_wake_taken(error: &Error, owner: ThreadId) {
    assert!(matches!(error, Error::WakeTaken(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        "the runner couldn't install the dispatcher's wake hook"
    );
    let source = error
        .source()
        .and_then(|source| source.downcast_ref::<WakeTaken>());
    assert_eq!(source, Some(&WakeTaken { owner }));
}

/// Checks that `ended` is a run refused for the hook `owner` installed: it returned
/// `Error::WakeTaken` before the host started, so nothing was presented, and reported nothing,
/// as before any start.
fn assert_refused(ended: Ended, owner: ThreadId) {
    let Err(error) = ended.result else {
        panic!("the run didn't fail");
    };
    assert_wake_taken(&error, owner);
    assert!(!ended.host_started, "the refused run started its host");
    assert_eq!(
        ended.reported, 0,
        "a refusal before the host starts reached on_error"
    );
}

/// Posts a task from another thread that bumps `ran` when it runs.
fn post_counting(ran: &Arc<AtomicUsize>) {
    let task_ran = Arc::clone(ran);
    thread::spawn(move || {
        Dispatcher::post(move || {
            task_ran.fetch_add(1, Ordering::Relaxed);
        });
    })
    .join()
    .unwrap();
}

/// Checks that the hook counting in `wakes`, installed by this thread, still takes posts.
fn assert_hook_in_place(wakes: &Arc<AtomicUsize>) {
    let ran = Arc::new(AtomicUsize::new(0));
    post_counting(&ran);
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        1,
        "the first hook wasn't called"
    );
    Dispatcher::run_pending();
    assert_eq!(
        ran.load(Ordering::Relaxed),
        1,
        "the first hook's thread didn't run the task"
    );
}

// `run` on the thread that holds a live wake hook returns `Error::WakeTaken` before its host
// starts, and leaves the hook and its thread in place.
#[test]
fn run_on_the_hooks_thread_returns_wake_taken_before_the_host_starts() {
    let _turn = wake_turn();
    let wakes = Arc::new(AtomicUsize::new(0));
    let _first = counting_wake_hook(&wakes);

    let ended = run_one_window();

    assert_refused(ended, thread::current().id());
    assert_hook_in_place(&wakes);
}

// `run` on another thread while a wake hook lives returns `Error::WakeTaken` naming the hook's
// thread before its host starts, and leaves the hook and its thread in place.
#[test]
fn run_on_another_thread_returns_wake_taken_before_the_host_starts() {
    let _turn = wake_turn();
    let wakes = Arc::new(AtomicUsize::new(0));
    let _first = counting_wake_hook(&wakes);
    let owner = thread::current().id();

    thread::spawn(move || assert_refused(run_one_window(), owner))
        .join()
        .unwrap();

    assert_hook_in_place(&wakes);
}

// A runner a host starts itself, without `run`, while a wake hook lives reports `Error::WakeTaken`
// once, asks the host to exit and presents nothing.
#[test]
fn runner_started_directly_while_a_hook_lives_exits_without_presenting() {
    let _turn = wake_turn();
    let wakes = Arc::new(AtomicUsize::new(0));
    let _first = counting_wake_hook(&wakes);
    let mut runner = one_window(Counter::default());
    let reported = Rc::new(RefCell::new(Vec::new()));
    let hook_reported = Rc::clone(&reported);
    runner
        .hooks()
        .on_error(move |error| hook_reported.borrow_mut().push(error.to_string()));
    let mut cx = Context::default();

    runner.started(&mut cx, Waker::new(|| {}));

    assert_eq!(
        *reported.borrow(),
        ["the runner couldn't install the dispatcher's wake hook"]
    );
    assert!(cx.exited, "the runner didn't ask the host to exit");
    assert!(
        cx.opened.is_empty(),
        "the refused runner presented a window"
    );
    assert_hook_in_place(&wakes);
}

// A claim taken while a wake hook lives is refused and names the hook's thread.
#[test]
fn claim_is_refused_while_a_hook_lives() {
    let _turn = wake_turn();
    let wakes = Arc::new(AtomicUsize::new(0));
    let _first = counting_wake_hook(&wakes);

    let refused = WakeClaim::take().map(drop);

    assert_eq!(
        refused,
        Err(WakeTaken {
            owner: thread::current().id()
        })
    );
    assert_hook_in_place(&wakes);
}

// A runner holding a claim taken before it was built keeps the hook until it drops: a post before
// the host starts wakes no one and runs at the start, and posts after it wake the host's loop.
#[test]
fn claimed_runner_hands_wakes_to_the_host_once_started() {
    let _turn = wake_turn();
    let claim = WakeClaim::take().unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    post_counting(&ran);
    let mut runner = one_window(Counter::default());
    runner.hold_wake(claim);
    assert!(
        WakeClaim::take().is_err(),
        "the runner didn't keep the claim"
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut cx = Context::default();

    runner.started(&mut cx, counting(&wakes));
    assert_eq!(
        ran.load(Ordering::Relaxed),
        1,
        "the task posted before the start didn't run"
    );
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        0,
        "the post before the start woke the host"
    );
    post_counting(&ran);

    assert_eq!(
        wakes.load(Ordering::Relaxed),
        1,
        "the post after the start didn't wake the host"
    );
    assert!(!cx.exited, "the claimed runner asked the host to exit");
    drop(runner);
    assert!(
        WakeClaim::take().is_ok(),
        "the dropped runner kept the hook"
    );
}
