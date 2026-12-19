// What another thread's work costs the UI thread on its way in: `Dispatcher::post` of a batch of
// 100 tasks, then the `run_pending` that moves them onto the local queue and runs them, each one
// followed by an effects flush. The bench posts from the thread that installed the wake hook, so
// the posting thread's handoff is timed without a second thread's scheduling noise.
//
// Compare against main as the reactive benches do:
//
//   cargo bench -p artic-core --bench dispatcher -- --save-baseline main
//   cargo bench -p artic-core --bench dispatcher -- --baseline main
//
// The bench installs its own wake hook, so that it runs alone under a name filter, and checks once,
// before it's timed, that a batch runs every task and wakes once per post.
//
// `set_wake` times what a runner pays for the hook over its life: installing a hook that holds a
// waker's captures, and dropping it, which removes the hook and releases them. It checks once,
// before it's timed, that the drop releases them. `set_wake_refused` times what a second app pays
// while another runner holds the hook: the refusal, which drops the hook it was given. It checks
// once, before it's timed, that the call is refused and the live hook stays.
//
// Before timing, `priorities` checks that a batch drains in priority order and preserves the
// posting order within each queue. `run_idle` checks that the whole background batch runs, with
// one idle call per job.
//
// `spawn` detaches a batch of tasks and checks that all run and release their captures. `task_drop`
// drops the handles before polling and checks that none run and all captures are released.
// `wake` checks the count of self-wakes and `task_await` checks the sum of the child results.
// `wake_from_thread` checks that every task finishes and the worker wakes the hook once per task.
//
// `timer` checks that one clock advance wakes the entire batch. `timer_drop` checks the registered
// deadline before cancellation and that no deadline remains afterward.

use artic_core::dispatcher::{Dispatcher, Priority, Task};
use artic_core::testing::{ManualClock, counting_wake_hook};
use criterion::{Criterion, criterion_group, criterion_main};
use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::{Poll, Waker};
use std::thread;
use std::time::Duration;

/// The tasks one batch posts.
const BATCH: u64 = 100;

/// Posts a batch of tasks that each bump `ran`, then runs them.
fn post_batch(ran: &Arc<AtomicU64>) {
    for _ in 0..BATCH {
        let ran = Arc::clone(ran);
        Dispatcher::post(move || {
            ran.fetch_add(1, Ordering::Relaxed);
        });
    }
    Dispatcher::run_pending();
}

/// A batch of posted tasks run on the thread that owns them.
fn post(c: &mut Criterion) {
    let wakes = Arc::new(AtomicU64::new(0));
    let hook_wakes = Arc::clone(&wakes);
    let _hook = Dispatcher::set_wake(move || {
        hook_wakes.fetch_add(1, Ordering::Relaxed);
    })
    .expect("no other hook is live");
    let ran = Arc::new(AtomicU64::new(0));
    post_batch(&ran);
    assert_eq!(ran.load(Ordering::Relaxed), BATCH);
    assert_eq!(wakes.load(Ordering::Relaxed), BATCH);

    let mut group = c.benchmark_group("dispatcher");
    group.bench_function("post", |b| b.iter(|| post_batch(black_box(&ran))));
    group.finish();
}

/// Installs a hook holding `captures` and drops it.
fn install_and_drop(captures: &Arc<AtomicU64>) {
    let captures = Arc::clone(captures);
    drop(
        Dispatcher::set_wake(move || {
            captures.fetch_add(1, Ordering::Relaxed);
        })
        .expect("no other hook is live"),
    );
}

/// A wake hook installed and dropped, as a runner does over its life.
fn set_wake(c: &mut Criterion) {
    let captures = Arc::new(AtomicU64::new(0));
    install_and_drop(&captures);
    assert_eq!(Arc::strong_count(&captures), 1);

    let mut group = c.benchmark_group("dispatcher");
    group.bench_function("set_wake", |b| {
        b.iter(|| install_and_drop(black_box(&captures)))
    });
    group.finish();
}

/// Asks for a hook holding `captures` while another is live, which refuses it.
fn ask_refused(captures: &Arc<AtomicU64>) {
    let captures = Arc::clone(captures);
    Dispatcher::set_wake(move || {
        captures.fetch_add(1, Ordering::Relaxed);
    })
    .expect_err("another hook is live");
}

/// A wake hook refused while another is live, as for an app run while another app's runner lives.
fn set_wake_refused(c: &mut Criterion) {
    let wakes = Arc::new(AtomicU64::new(0));
    let hook_wakes = Arc::clone(&wakes);
    let _live = Dispatcher::set_wake(move || {
        hook_wakes.fetch_add(1, Ordering::Relaxed);
    })
    .expect("no other hook is live");
    let captures = Arc::new(AtomicU64::new(0));
    ask_refused(&captures);
    assert_eq!(
        Arc::strong_count(&captures),
        1,
        "the refused hook's captures were kept"
    );
    Dispatcher::post(|| {});
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        1,
        "the live hook was replaced"
    );
    Dispatcher::run_pending();

    let mut group = c.benchmark_group("dispatcher");
    group.bench_function("set_wake_refused", |b| {
        b.iter(|| ask_refused(black_box(&captures)))
    });
    group.finish();
}

/// A batch spread across the three foreground queues in reverse priority order.
fn priorities() -> Vec<u64> {
    let order = Rc::new(RefCell::new(Vec::with_capacity(BATCH as usize)));
    for index in 0..BATCH {
        let priority = [Priority::Normal, Priority::Render, Priority::Input][(index % 3) as usize];
        let log = Rc::clone(&order);
        Dispatcher::post_local_with(priority, move || log.borrow_mut().push(index));
    }
    Dispatcher::run_pending();
    order.take()
}

/// One background job per idle call.
fn run_idle() -> u64 {
    let count = Rc::new(Cell::new(0));
    for _ in 0..BATCH {
        let ran = Rc::clone(&count);
        Dispatcher::post_local_with(Priority::Background, move || ran.set(ran.get() + 1));
    }
    while Dispatcher::has_background_work() {
        Dispatcher::run_idle();
    }
    count.get()
}

/// Detach or cancel a batch of futures before the first poll.
fn spawn_batch(handle: impl Fn(Task<()>)) -> (usize, u64) {
    let count = Rc::new(Cell::new(0));
    for _ in 0..BATCH {
        let ran = Rc::clone(&count);
        handle(Dispatcher::spawn(async move { ran.set(ran.get() + 1) }));
    }
    Dispatcher::run_pending();
    (Rc::strong_count(&count), count.get())
}

/// A single task that requeues itself once per poll until the batch is complete.
fn wake() -> u64 {
    let count = Rc::new(Cell::new(0));
    let polls = Rc::clone(&count);
    Dispatcher::spawn(poll_fn(move |cx| {
        let n = polls.get();
        if n == BATCH {
            return Poll::Ready(());
        }
        polls.set(n + 1);
        cx.waker().wake_by_ref();
        Poll::Pending
    }))
    .detach();
    Dispatcher::run_pending();
    count.get()
}

/// One parent awaits the results of a batch of children.
fn task_await() -> u64 {
    let count = Rc::new(Cell::new(0));
    let ran = Rc::clone(&count);
    Dispatcher::spawn(async move {
        let tasks: Vec<_> = (0..BATCH)
            .map(|_| Dispatcher::spawn(async { 1_u64 }))
            .collect();
        for task in tasks {
            ran.set(ran.get() + task.await);
        }
    })
    .detach();
    Dispatcher::run_pending();
    count.get()
}

/// Priority scheduling, local polls, awaiting results and cancellation.
fn local(c: &mut Criterion) {
    let expected: Vec<_> = (0..3).rev().flat_map(|n| (n..BATCH).step_by(3)).collect();
    assert_eq!(priorities(), expected);
    assert_eq!(run_idle(), BATCH);
    assert_eq!(spawn_batch(Task::detach), (1, BATCH));
    assert_eq!(wake(), BATCH);
    assert_eq!(task_await(), BATCH);
    assert_eq!(spawn_batch(drop), (1, 0));
    let mut group = c.benchmark_group("dispatcher");
    group.bench_function("priorities", |b| b.iter(priorities));
    group.bench_function("run_idle", |b| b.iter(run_idle));
    group.bench_function("spawn", |b| b.iter(|| spawn_batch(Task::detach)));
    group.bench_function("wake", |b| b.iter(wake));
    group.bench_function("task_await", |b| b.iter(task_await));
    group.bench_function("task_drop", |b| b.iter(|| spawn_batch(drop)));
    group.finish();
}

/// A single worker wakes a batch of pending futures on the thread holding the hook.
fn wake_from_thread(c: &mut Criterion) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let _hook = counting_wake_hook(&wakes);
    let (send, receive) = mpsc::channel::<Vec<Waker>>();
    let (reply, finished) = mpsc::channel();
    let worker = thread::spawn(move || {
        for batch in receive {
            for waker in batch {
                waker.wake();
            }
            reply.send(()).unwrap();
        }
    });
    let batch = || {
        let wakers = Rc::new(RefCell::new(Vec::with_capacity(BATCH as usize)));
        let count = Rc::new(Cell::new(0));
        for _ in 0..BATCH {
            let mut first = true;
            let pending = Rc::clone(&wakers);
            let ran = Rc::clone(&count);
            Dispatcher::spawn(poll_fn(move |cx| {
                if std::mem::take(&mut first) {
                    pending.borrow_mut().push(cx.waker().clone());
                    Poll::Pending
                } else {
                    ran.set(ran.get() + 1);
                    Poll::Ready(())
                }
            }))
            .detach();
        }
        Dispatcher::run_pending();
        send.send(wakers.take()).unwrap();
        finished.recv().unwrap();
        Dispatcher::run_pending();
        count.get()
    };
    assert_eq!(batch(), BATCH);
    assert_eq!(wakes.load(Ordering::Relaxed), BATCH as usize);
    c.bench_function("dispatcher/wake_from_thread", |b| b.iter(batch));
    drop(send);
    worker.join().unwrap();
}

const DELAY: Duration = Duration::from_millis(1);

/// A batch whose timers all become due on one clock advance.
fn timer(clock: &ManualClock) -> u64 {
    let count = Rc::new(Cell::new(0));
    for _ in 0..BATCH {
        let ran = Rc::clone(&count);
        Dispatcher::spawn(async move {
            Dispatcher::timer(DELAY).await;
            ran.set(ran.get() + 1);
        })
        .detach();
    }
    Dispatcher::run_pending();
    clock.advance(DELAY);
    Dispatcher::run_pending();
    count.get()
}

/// Cancel the tasks while their timers are registered.
fn timer_drop() -> Option<Duration> {
    let tasks: Vec<_> = (0..BATCH)
        .map(|_| Dispatcher::spawn(Dispatcher::timer(DELAY)))
        .collect();
    Dispatcher::run_pending();
    let before = Dispatcher::next_deadline();
    drop(tasks);
    before
}

/// The cost of waking a timer batch and of dropping one before it fires.
fn timers(c: &mut Criterion) {
    let clock = ManualClock::default();
    Dispatcher::set_clock(clock.clock());
    assert_eq!(timer(&clock), BATCH);
    assert_eq!(timer_drop(), Some(DELAY * 2));
    assert_eq!(Dispatcher::next_deadline(), None);
    let mut group = c.benchmark_group("dispatcher");
    group.bench_function("timer", |b| b.iter(|| timer(&clock)));
    group.bench_function("timer_drop", |b| b.iter(timer_drop));
    group.finish();
}

criterion_group!(
    dispatcher,
    post,
    set_wake,
    set_wake_refused,
    local,
    wake_from_thread,
    timers
);
criterion_main!(dispatcher);
