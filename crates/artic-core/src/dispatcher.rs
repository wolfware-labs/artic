//! The UI thread's task queue.
//!
//! Everything that touches the UI runs as a task on the UI thread: an input handler, a binding
//! update, the continuation of background work. [`Dispatcher::post_local`] queues a task and
//! [`Dispatcher::run_pending`] runs the queue in order, flushing effects after each task, so every
//! task is one flush point and its writes reach effects once.
//!
//! ```
//! use artic_core::dispatcher::Dispatcher;
//! use artic_core::reactive::{Signal, effect};
//! use std::cell::Cell;
//! use std::rc::Rc;
//!
//! let count = Signal::new(0);
//! let runs = Rc::new(Cell::new(0));
//! let runs_in_effect = Rc::clone(&runs);
//! effect(move || {
//!     count.get();
//!     runs_in_effect.set(runs_in_effect.get() + 1);
//! });
//!
//! Dispatcher::post_local(move || {
//!     count.set(1);
//!     count.set(2);
//! });
//! Dispatcher::run_pending();
//! assert_eq!(runs.get(), 2, "one run on creation, one for the whole task");
//! ```
//!
//! The queue belongs to the thread that posts to it. Posting from another thread with `post_local`
//! fills that thread's own queue, which the UI never runs. Work from other threads reaches the UI
//! through [`Dispatcher::post`], which takes only `Send` tasks: they wait in one process-wide queue
//! for the thread that installed the wake hook with [`Dispatcher::set_wake`], the UI thread, whose
//! next `run_pending` runs them. Each post calls the hook, which wakes the UI thread's loop, until
//! the [`WakeHook`] it returned drops. The process has one hook at a time: `set_wake` refuses with
//! [`WakeTaken`] until the live hook drops.

use crate::defer::defer;
use crate::reactive::flush_effects;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

type Task = Box<dyn FnOnce()>;
type SendTask = Box<dyn FnOnce() + Send>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Tasks posted from any thread, waiting for the thread that installed `wake` to run them.
struct Posted {
    tasks: VecDeque<SendTask>,
    wake: Option<Wake>,
    owner: Option<ThreadId>,
}

static POSTED: Mutex<Posted> = Mutex::new(Posted {
    tasks: VecDeque::new(),
    wake: None,
    owner: None,
});

/// Locks the posted queue. A panic can't leave it half changed, since no code runs under the lock
/// but pushes, pops and assignments, so a poisoned lock is still sound to use.
fn posted() -> MutexGuard<'static, Posted> {
    POSTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Moves the posted tasks onto the current thread's queue, if it owns them.
fn receive_posted() {
    let tasks = {
        let mut posted = posted();
        if posted.tasks.is_empty() || posted.owner != Some(thread::current().id()) {
            return;
        }
        std::mem::take(&mut posted.tasks)
    };
    QUEUE.with(|queue| {
        queue
            .tasks
            .borrow_mut()
            .extend(tasks.into_iter().map(|task| -> Task { task }));
    });
}

struct Queue {
    tasks: RefCell<VecDeque<Task>>,
    is_running: Cell<bool>,
}

thread_local! {
    static QUEUE: Queue = const {
        Queue {
            tasks: RefCell::new(VecDeque::new()),
            is_running: Cell::new(false),
        }
    };
}

/// The queue of work waiting to run on the UI thread.
///
/// `Dispatcher` has no instances: its functions work on a queue that belongs to the current thread,
/// so any code on the UI thread can post work, including code running inside a task.
#[derive(Debug)]
pub struct Dispatcher(PhantomData<*const ()>);

impl Dispatcher {
    /// Adds `task` to the end of the current thread's queue.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::dispatcher::Dispatcher;
    ///
    /// assert!(Dispatcher::is_idle());
    /// Dispatcher::post_local(|| println!("later, on the UI thread"));
    /// assert!(!Dispatcher::is_idle());
    /// ```
    pub fn post_local(task: impl FnOnce() + 'static) {
        QUEUE.with(|queue| queue.tasks.borrow_mut().push_back(Box::new(task)));
    }

    /// Adds `task` to the UI thread's work from any thread, and calls the wake hook so the UI
    /// thread's loop runs it.
    ///
    /// The task runs on the thread that installed the hook with [`set_wake`](Dispatcher::set_wake),
    /// in that thread's next [`run_pending`](Dispatcher::run_pending), after the tasks already in
    /// its queue. While no hook is installed, before the first or after one drops, posted tasks
    /// wait. The hook runs after the task is queued and the queue released, on the posting thread,
    /// so a hook may post again.
    ///
    /// The task must be `Send`, so it can't carry the tree, signals or anything else that belongs
    /// to the UI thread:
    ///
    /// ```compile_fail,E0277
    /// use artic_core::dispatcher::Dispatcher;
    /// use std::rc::Rc;
    ///
    /// let shared = Rc::new(1);
    /// Dispatcher::post(move || drop(shared));
    /// ```
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::dispatcher::Dispatcher;
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    ///
    /// let _hook = Dispatcher::set_wake(|| {}).unwrap();
    /// let done = Arc::new(AtomicBool::new(false));
    /// let done_in_task = Arc::clone(&done);
    /// std::thread::spawn(move || {
    ///     Dispatcher::post(move || done_in_task.store(true, Ordering::Relaxed))
    /// })
    /// .join()
    /// .unwrap();
    ///
    /// Dispatcher::run_pending();
    /// assert!(done.load(Ordering::Relaxed));
    /// ```
    pub fn post(task: impl FnOnce() + Send + 'static) {
        let wake = {
            let mut posted = posted();
            posted.tasks.push_back(Box::new(task));
            posted.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Makes the current thread the one that runs tasks [`post`](Dispatcher::post)ed from any
    /// thread, and `wake` the hook each post calls to wake its loop, until the returned
    /// [`WakeHook`] drops; the hook can't leave this thread. The runner calls it, with a hook that
    /// wakes its host's loop, before the app is built or when the loop starts, and holds the hook
    /// while it lives. The process has one hook at a time: while one is installed, a call from any
    /// thread, the one that installed it included, is refused.
    ///
    /// Once the hook drops, posts wake no one and their tasks wait, with those still in the posted
    /// queue, for the next thread that installs a hook, whose next `run_pending` runs them. Tasks
    /// the thread already took into its own queue, such as those after a task that panicked, stay
    /// there.
    ///
    /// # Errors
    ///
    /// [`WakeTaken`], naming the thread that installed it, while a hook from an earlier call is
    /// installed. The hook and its thread stay in place, and `wake` is dropped outside the queue's
    /// lock, so its captures may post.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::dispatcher::{Dispatcher, WakeTaken};
    ///
    /// let hook = Dispatcher::set_wake(|| {}).unwrap();
    /// let owner = std::thread::current().id();
    /// assert_eq!(Dispatcher::set_wake(|| {}).unwrap_err(), WakeTaken { owner });
    ///
    /// drop(hook);
    /// assert!(Dispatcher::set_wake(|| {}).is_ok());
    /// ```
    pub fn set_wake(wake: impl Fn() + Send + Sync + 'static) -> Result<WakeHook, WakeTaken> {
        let mut posted = posted();
        if let Some(owner) = posted.owner {
            return Err(WakeTaken { owner });
        }
        posted.wake = Some(Arc::new(wake));
        posted.owner = Some(thread::current().id());
        Ok(WakeHook(PhantomData))
    }

    /// Runs the current thread's tasks in the order they were posted, flushing effects after each
    /// one, until the queue is empty.
    ///
    /// Each task is a flush point: the writes it makes reach effects once, when it returns, as if
    /// it ran inside [`batch`](crate::reactive::batch). A task posted while the queue runs joins
    /// the end of the queue and runs in the same call, so a task that always posts itself again
    /// keeps this call from returning.
    ///
    /// On the thread that installed the wake hook, the tasks [`post`](Dispatcher::post)ed from
    /// other threads join the end of the queue when the call starts, and again each time the queue
    /// empties. Other threads leave them queued.
    ///
    /// Calling `run_pending` from inside a task does nothing: the call already running drains the
    /// queue.
    ///
    /// # Panics
    ///
    /// If a task panics, the panic continues to the caller without flushing effects, and the tasks
    /// after it stay queued. The dispatcher stays usable: the next call runs them, and its flushes
    /// deliver the panicked task's writes.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::dispatcher::Dispatcher;
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// let log = Rc::new(RefCell::new(Vec::new()));
    /// let first = Rc::clone(&log);
    /// let second = Rc::clone(&log);
    /// Dispatcher::post_local(move || first.borrow_mut().push("first"));
    /// Dispatcher::post_local(move || second.borrow_mut().push("second"));
    ///
    /// Dispatcher::run_pending();
    /// assert_eq!(*log.borrow(), ["first", "second"]);
    /// assert!(Dispatcher::is_idle());
    /// ```
    pub fn run_pending() {
        if QUEUE.with(|queue| queue.is_running.replace(true)) {
            return;
        }
        let _running = defer(|| QUEUE.with(|queue| queue.is_running.set(false)));
        receive_posted();
        let next = || QUEUE.with(|queue| queue.tasks.borrow_mut().pop_front());
        while let Some(task) = next().or_else(|| {
            receive_posted();
            next()
        }) {
            task();
            flush_effects();
        }
    }

    /// Returns `true` if the current thread's queue holds no task.
    #[must_use]
    pub fn is_idle() -> bool {
        QUEUE.with(|queue| queue.tasks.borrow().is_empty())
    }
}

/// The wake hook [`Dispatcher::set_wake`] installed, removed when this drops.
///
/// Until it drops, `set_wake` refuses. Dropping it removes the hook and the thread that runs posted
/// tasks, so the next `set_wake`, from any thread, may install its own, and drops the hook outside
/// the queue's lock, so the hook's captures may post. Tasks posted after it drops, and those still
/// in the posted queue, wait for the next hook; those its thread already took into its own queue
/// stay there. A post already under way when it drops may still call the hook once afterwards, and
/// may then release the hook's captures on the posting thread.
///
/// It stays on the thread that installed it, the one posted tasks run on, so it can't be sent to
/// another thread, whose loop would be woken for tasks that never run there:
///
/// ```compile_fail,E0277
/// use artic_core::dispatcher::Dispatcher;
///
/// let hook = Dispatcher::set_wake(|| {}).unwrap();
/// std::thread::spawn(move || drop(hook));
/// ```
#[derive(Debug)]
#[must_use = "the hook is removed when this drops"]
pub struct WakeHook(PhantomData<*const ()>);

impl Drop for WakeHook {
    fn drop(&mut self) {
        let wake = {
            let mut posted = posted();
            posted.owner = None;
            posted.wake.take()
        };
        drop(wake);
    }
}

/// Why [`Dispatcher::set_wake`] refused: a hook from an earlier call is still installed, until its
/// [`WakeHook`] drops.
#[derive(Debug, Clone, Eq, PartialEq, thiserror::Error)]
#[error("the wake hook is taken by thread {owner:?}")]
pub struct WakeTaken {
    /// The thread that installed the live hook.
    pub owner: ThreadId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::{Signal, effect};
    use pretty_assertions::assert_eq;
    use static_assertions::assert_not_impl_any;
    use std::panic::catch_unwind;
    use std::rc::Rc;

    assert_not_impl_any!(Dispatcher: Send, Sync);

    // Posting a task makes the queue busy.
    #[test]
    fn posting_makes_the_queue_busy() {
        assert!(Dispatcher::is_idle());

        Dispatcher::post_local(|| {});

        assert!(!Dispatcher::is_idle());
    }

    type Log = Rc<RefCell<Vec<&'static str>>>;

    /// Returns a task that appends `entry` to `log`.
    fn append(log: &Log, entry: &'static str) -> impl FnOnce() + 'static {
        let log = Rc::clone(log);
        move || log.borrow_mut().push(entry)
    }

    // Tasks run in the order they were posted, and the queue is idle afterwards.
    #[test]
    fn tasks_run_in_fifo_order() {
        let log = Log::default();
        Dispatcher::post_local(append(&log, "a"));
        Dispatcher::post_local(append(&log, "b"));
        Dispatcher::post_local(append(&log, "c"));

        Dispatcher::run_pending();

        assert_eq!(*log.borrow(), ["a", "b", "c"]);
        assert!(Dispatcher::is_idle());
    }

    // A task posted by a running task runs in the same call, after the tasks already queued.
    #[test]
    fn task_posted_during_run_executes() {
        let log = Log::default();
        let posted = append(&log, "posted");
        let first = append(&log, "first");
        Dispatcher::post_local(move || {
            first();
            Dispatcher::post_local(posted);
        });
        Dispatcher::post_local(append(&log, "second"));

        Dispatcher::run_pending();

        assert_eq!(*log.borrow(), ["first", "second", "posted"]);
    }

    // Effects flush once after each task: two writes in one task run an effect once, and a second
    // task runs it again.
    #[test]
    fn effects_flush_after_each_task() {
        let name = Signal::new("");
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_in_effect = Rc::clone(&seen);
        effect(move || seen_in_effect.borrow_mut().push(name.get()));
        Dispatcher::post_local(move || {
            name.set("Ada");
            name.set("Ada L.");
        });
        Dispatcher::post_local(move || name.set("Grace"));

        Dispatcher::run_pending();

        assert_eq!(*seen.borrow(), ["", "Ada L.", "Grace"]);
    }

    // Calling `run_pending` from inside a task does nothing: the task finishes before the next one
    // starts.
    #[test]
    fn nested_run_pending_does_nothing() {
        let log = Log::default();
        let (start, end) = (append(&log, "first starts"), append(&log, "first ends"));
        Dispatcher::post_local(move || {
            start();
            Dispatcher::run_pending();
            end();
        });
        Dispatcher::post_local(append(&log, "second"));

        Dispatcher::run_pending();

        assert_eq!(*log.borrow(), ["first starts", "first ends", "second"]);
    }

    // A panicking task stops the call without flushing, leaves the later tasks queued, and the next
    // call runs them and flushes the panicked task's writes.
    #[test]
    fn panicking_task_leaves_the_dispatcher_usable() {
        let count = Signal::new(0);
        let seen = Rc::new(Cell::new(0));
        let seen_in_effect = Rc::clone(&seen);
        effect(move || seen_in_effect.set(count.get()));
        let log = Log::default();
        Dispatcher::post_local(move || {
            count.set(1);
            panic!("task failed");
        });
        Dispatcher::post_local(append(&log, "after"));

        let result = catch_unwind(Dispatcher::run_pending);
        assert!(result.is_err());
        assert_eq!(seen.get(), 0, "no flush after a panicking task");
        assert!(!Dispatcher::is_idle());

        Dispatcher::run_pending();
        assert_eq!(*log.borrow(), ["after"]);
        assert_eq!(seen.get(), 1);
    }
}
