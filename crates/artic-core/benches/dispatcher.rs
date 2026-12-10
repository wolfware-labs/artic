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

use artic_core::dispatcher::Dispatcher;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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

criterion_group!(dispatcher, post, set_wake, set_wake_refused);
criterion_main!(dispatcher);
