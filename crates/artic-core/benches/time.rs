// What it costs to read a host clock and to build one over the driver's start time.
// Compare against main with the same bench in both checkouts:
//
//   cargo bench -p artic-core --bench time -- --save-baseline main
//   cargo bench -p artic-core --bench time -- --baseline main

use artic_core::time::Clock;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Checks the clock's epoch before measuring reads and construction separately.
fn host_clock(c: &mut Criterion) {
    let start = Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("an instant one minute ago is representable");
    let clock = Clock::new(move || start.elapsed());
    assert!(clock.now() >= Duration::from_secs(60));

    assert_eq!(Clock::frozen().now(), Duration::ZERO);
    let mut group = c.benchmark_group("clock");
    group.bench_function("now", |b| b.iter(|| black_box(&clock).now()));
    group.bench_function("new", |b| {
        b.iter_with_large_drop(|| Clock::new(move || start.elapsed()))
    });
    group.bench_function("frozen", |b| b.iter_with_large_drop(Clock::frozen));
    group.finish();
}

criterion_group!(time, host_clock);
criterion_main!(time);
