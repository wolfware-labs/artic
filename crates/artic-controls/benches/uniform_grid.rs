// UniformGrid layout with derived and explicit counts, skipped subtrees and a background.

mod common;

use artic_controls::UniformGrid;
use artic_layout::geometry::Rect;
use artic_render::Color;
use artic_test::layout::{Fixed, Headless, Stack};
use common::{Case, WINDOW};
use criterion::{Criterion, criterion_group, criterion_main};
use std::num::NonZeroUsize;

/// Cold layout and full relayout derive both counts for each tree.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = Case::new(UniformGrid::default(), count);
        case.bench_cold(c, "uniform_grid/cold");
        case.bench_relayout(c, "uniform_grid/relayout");
    }
}

/// Setting either count or both gives a ten by ten grid.
fn explicit(c: &mut Criterion) {
    let ten = NonZeroUsize::new(10);
    for (name, rows, columns) in [
        ("uniform_grid/explicit", ten, ten),
        ("uniform_grid/rows_only", ten, None),
        ("uniform_grid/columns_only", None, ten),
    ] {
        let grid = UniformGrid::default();
        grid.rows.set(rows);
        grid.columns.set(columns);
        let mut case = Case::new(grid, 100);
        assert_eq!(case.cold(WINDOW).measured, 101);
        case.layout
            .assert_rect(case.children[99], Rect::new(720.0, 540.0, 80.0, 60.0));
        c.bench_function(name, |b| b.iter(|| case.cold(WINDOW)));
    }
}

/// Layout visits each skipped stack and its two leaves to forget their layout records.
fn overflow(c: &mut Criterion) {
    let mut layout = Headless::new();
    layout.set_snap(false);
    let grid = UniformGrid::default();
    grid.rows.set(NonZeroUsize::new(4));
    grid.columns.set(NonZeroUsize::new(5));
    let capacity = 20;
    let children: Vec<_> = (0..100)
        .map(|index| {
            let first = layout.add("leaf", Fixed::new(40.0, 20.0));
            if index < capacity {
                first
            } else {
                let second = layout.add("leaf", Fixed::new(40.0, 20.0));
                layout.parent("skipped", Stack::new(), &[first, second])
            }
        })
        .collect();
    let root = layout.parent("grid", grid, &children);
    let mut case = Case {
        layout,
        root,
        children,
    };
    let nodes = u32::try_from(capacity + 1).expect("small grid");
    let stats = case.cold(WINDOW);
    assert_eq!(stats.measured, nodes);
    assert_eq!(stats.arranged, nodes);
    assert_eq!(case.layout.manager().desired(case.children[capacity]), None);
    assert_eq!(case.layout.manager().rect(case.children[capacity]), None);
    c.bench_function("uniform_grid/overflow", |b| b.iter(|| case.cold(WINDOW)));
}

/// Draws the panel behind the cells.
fn record(c: &mut Criterion) {
    let panel = UniformGrid::default();
    panel
        .panel
        .background
        .set(Some(Color::rgb(32, 56, 84).into()));
    Case::new(panel, 100).bench_record(c, "uniform_grid/record");
}

criterion_group!(benches, passes, explicit, overflow, record);
criterion_main!(benches);
