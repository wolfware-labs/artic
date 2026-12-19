// The cost of building a clock, reading it once and timing a closure with two readings.
// Compare against main with the same bench in both checkouts:
//
//   cargo bench -p artic-core --bench time -- --save-baseline main
//   cargo bench -p artic-core --bench time -- --baseline main

use artic_core::testing::scripted;
use artic_core::time::Clock;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Checks the epoch, the frozen reading and a scripted interval before timing each operation.
fn host_clock(c: &mut Criterion) {
    let start = Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("an instant one minute ago is representable");
    let clock = Clock::new(move || start.elapsed());
    assert!(clock.now() >= Duration::from_secs(60));

    assert_eq!(Clock::frozen().now(), Duration::ZERO);
    let (value, span) = scripted(&[3, 5]).measure(|| 42);
    assert_eq!((value, span), (42, Duration::from_millis(2)));
    let mut group = c.benchmark_group("clock");
    group.bench_function("now", |b| b.iter(|| black_box(&clock).now()));
    group.bench_function("new", |b| {
        b.iter_with_large_drop(|| Clock::new(move || start.elapsed()))
    });
    group.bench_function("frozen", |b| b.iter_with_large_drop(Clock::frozen));
    group.bench_function("measure", |b| b.iter(|| clock.measure(|| black_box(42))));
    group.finish();
}

criterion_group!(time, host_clock);
criterion_main!(time);
