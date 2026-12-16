// What it costs to format a launcher's error with two causes when main fails.
//
//   cargo bench -p artic --bench report -- --save-baseline main
//   cargo bench -p artic --bench report -- --baseline main

#[path = "../tests/common/report.rs"]
mod common;

use artic::Report;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn debug(c: &mut Criterion) {
    let report = Report::from(common::failure());
    assert_eq!(format!("{report:?}"), "outer: middle: inner");

    c.bench_function("report/debug", |b| {
        b.iter(|| format!("{:?}", black_box(&report)));
    });
}

criterion_group!(benches, debug);
criterion_main!(benches);
