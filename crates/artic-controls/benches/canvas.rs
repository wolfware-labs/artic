// Canvas layout, offset changes and background drawing through a headless tree.

mod common;

use artic_controls::Canvas;
use artic_render::Color;
use artic_test::layout::{Fixed, Headless};
use common::{Case, WINDOW};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};

/// Each group of four children covers all four corners.
fn canvas(count: usize) -> Case {
    let mut layout = Headless::new();
    layout.set_snap(false);
    let mut children = Vec::with_capacity(count);
    for index in 0..count {
        let child = layout.add("child", Fixed::new(4.0, 2.0));
        if index.is_multiple_of(2) {
            Canvas::set_left(layout.tree(), child, Some(20.0));
        } else {
            Canvas::set_right(layout.tree(), child, Some(20.0));
        }
        if index % 4 < 2 {
            Canvas::set_top(layout.tree(), child, Some(10.0));
        } else {
            Canvas::set_bottom(layout.tree(), child, Some(10.0));
        }
        children.push(child);
    }
    let canvas = Canvas::default();
    canvas
        .panel
        .background
        .set(Some(Color::rgb(32, 56, 84).into()));
    let root = layout.parent("canvas", canvas, &children);
    Case {
        layout,
        root,
        children,
    }
}

/// Cold layout and full relayout measure every node. Moving one child only arranges two nodes.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = canvas(count);
        case.bench_cold(c, "canvas/cold");
        case.bench_relayout(c, "canvas/relayout");

        let child = case.children[0];
        let mut left = 20.0;
        let mut change = || {
            left = -left;
            Canvas::set_left(case.layout.tree(), child, Some(left));
            case.layout.run(case.root, WINDOW, 1.0)
        };
        let stats = change();
        assert_eq!(stats.measured, 0);
        assert_eq!(stats.arranged, 2);
        c.bench_with_input(
            BenchmarkId::new("canvas/offset_change", count),
            &count,
            |b, _| b.iter(&mut change),
        );
    }
}

/// Records the canvas background as one fill.
fn record(c: &mut Criterion) {
    canvas(10).bench_record(c, "canvas/record");
}

criterion_group!(benches, passes, record);
criterion_main!(benches);
