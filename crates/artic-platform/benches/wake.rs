// What a runner pays for the dispatcher's wake hook when it holds a claim, as `artic::run`'s runner
// does: `claim` times taking a `WakeClaim` and dropping it, which installs a hook that forwards to
// the host's waker and removes it; `post` times a batch of 100 tasks posted through a started
// runner's claim, each post forwarding to the host's waker, then the drain that runs them.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic-platform --bench wake -- --save-baseline main
//   cargo bench -p artic-platform --bench wake -- --baseline main
//
// Each bench takes and drops its own claim, so that it runs alone under a name filter, and checks
// once, before it's timed, that a batch runs every task and wakes the host once per post.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::dispatcher::Dispatcher;
use artic_platform::{AppHandler, WakeClaim};
use common::{Context, Counter, counting, one_window};
use criterion::{Criterion, criterion_group, criterion_main};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// The tasks one batch posts.
const BATCH: u64 = 100;

/// A wake hook claimed and dropped.
fn claim(c: &mut Criterion) {
    drop(WakeClaim::take().expect("no other hook is live"));

    let mut group = c.benchmark_group("wake");
    group.bench_function("claim", |b| {
        b.iter(|| drop(WakeClaim::take().expect("no other hook is live")))
    });
    group.finish();
}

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

/// A batch of tasks posted through a started runner's claim, and run.
fn post(c: &mut Criterion) {
    let mut runner = one_window(Counter::default());
    runner.hold_wake(WakeClaim::take().expect("no other hook is live"));
    let wakes = Arc::new(AtomicUsize::new(0));
    runner.started(&mut Context::default(), counting(&wakes));
    let ran = Arc::new(AtomicU64::new(0));
    post_batch(&ran);
    assert_eq!(ran.load(Ordering::Relaxed), BATCH);
    assert_eq!(wakes.load(Ordering::Relaxed), BATCH as usize);

    let mut group = c.benchmark_group("wake");
    group.bench_function("post", |b| {
        b.iter(|| post_batch(std::hint::black_box(&ran)))
    });
    group.finish();
}

criterion_group!(wake, claim, post);
criterion_main!(wake);
