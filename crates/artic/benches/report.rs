// What it costs to wrap a launcher's error with two causes and to format the report.
//
//   cargo bench -p artic --bench report -- --save-baseline main
//   cargo bench -p artic --bench report -- --baseline main

#[path = "../tests/common/report.rs"]
mod common;

use artic::Report;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn report(c: &mut Criterion) {
    let report = Report::from(common::failure());
    assert_eq!(format!("{report:?}"), "outer: middle: inner");

    c.bench_function("report/from", |b| {
        b.iter_batched(
            common::failure,
            |error| Report::from(black_box(error)),
            BatchSize::SmallInput,
        );
    });
    c.bench_function("report/debug", |b| {
        b.iter(|| format!("{:?}", black_box(&report)));
    });
}

criterion_group!(benches, report);
criterion_main!(benches);
