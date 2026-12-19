//! Polls thread-local futures through the dispatcher's normal queue.

use super::{Dispatcher, QUEUE};
use crate::arena::{Arena, SlotId};
use crate::defer::defer_unwind;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, ThreadId};

/// A live slot is empty only while its future is being polled.
type Slot = Option<Pin<Box<dyn Future<Output = ()>>>>;

thread_local! {
    static TASKS: RefCell<Arena<Slot>> = const { RefCell::new(Arena::new()) };
}

/// Counts the tasks that still hold a slot on this thread.
#[cfg(test)]
#[must_use]
pub(crate) fn live_tasks() -> usize {
    TASKS.with_borrow(Arena::len)
}

struct TaskState<T> {
    output: Cell<Option<T>>,
    waiter: Cell<Option<Waker>>,
}

/// The result of a future running on this thread. Await it once to take its output.
///
/// Dropping the handle cancels the task. If it is being polled, the future drops when that poll
/// returns. Use [`detach`](Self::detach) to let it finish without waiting for the result.
#[must_use = "dropping the task cancels it, await it or call detach"]
pub struct Task<T> {
    id: Option<SlotId>,
    state: Rc<TaskState<T>>,
}

impl<T> fmt::Debug for Task<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Task")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl<T> Task<T> {
    /// Lets the task run to completion and discards its result.
    pub fn detach(mut self) {
        self.id = None;
    }
}

impl<T> Future for Task<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        if let Some(value) = self.state.output.take() {
            return Poll::Ready(value);
        }
        self.state.waiter.set(Some(cx.waker().clone()));
        Poll::Pending
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            free(id);
        }
    }
}

/// Release the slot before dropping the future, which may itself own other tasks.
fn free(id: SlotId) {
    let _ = TASKS.try_with(|tasks| tasks.borrow_mut().free(id));
}

struct TaskWaker {
    id: SlotId,
    owner: ThreadId,
    queued: AtomicBool,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        if self.owner == thread::current().id() {
            let _ = QUEUE.try_with(|_| Dispatcher::post_local(move || self.poll()));
        } else {
            Dispatcher::post(move || self.poll());
        }
    }
}

impl TaskWaker {
    fn poll(self: Arc<Self>) {
        self.queued.swap(false, Ordering::Acquire);
        if self.owner != thread::current().id() {
            return;
        }
        let id = self.id;
        let Some(mut future) = TASKS.with_borrow_mut(|tasks| tasks.get_mut(id)?.take()) else {
            return;
        };
        let _guard = defer_unwind(|panicked| {
            if panicked {
                free(id);
            }
        });
        let waker = Waker::from(self);
        let mut cx = Context::from_waker(&waker);
        if future.as_mut().poll(&mut cx).is_ready() {
            free(id);
        } else {
            let mut pending = Some(future);
            TASKS.with_borrow_mut(|tasks| {
                if let Some(slot) = tasks.get_mut(id) {
                    *slot = pending.take();
                }
            });
        }
    }
}

impl Dispatcher {
    /// Queues a future for its first poll at normal priority on this thread.
    /// The future can hold UI state across an await. A wake on this thread queues another poll.
    /// A future that wakes itself on every poll can keep [`run_pending`](Self::run_pending)
    /// from returning.
    ///
    /// A wake from another thread goes through [`post`](Self::post). It reaches the task only
    /// if this thread runs the post. A different hook owner discards the wake. With no hook the
    /// post waits, and further wakes, even local ones, coalesce until that post runs.
    ///
    /// # Panics
    ///
    /// A panic while polling propagates out of the dispatcher. The future is dropped and its
    /// [`Task`] stays pending.
    pub fn spawn<T: 'static>(future: impl Future<Output = T> + 'static) -> Task<T> {
        let state = Rc::new(TaskState {
            output: Cell::new(None),
            waiter: Cell::new(None),
        });
        let result = Rc::clone(&state);
        let job = async move {
            result.output.set(Some(future.await));
            if let Some(waiter) = result.waiter.take() {
                waiter.wake();
            }
        };
        let id = TASKS.with_borrow_mut(|tasks| tasks.alloc(Some(Box::pin(job))));
        Arc::new(TaskWaker {
            id,
            owner: thread::current().id(),
            queued: AtomicBool::new(false),
        })
        .wake();
        Task {
            id: Some(id),
            state,
        }
    }
}
