// DockPanel layout, invalidation and background drawing through a headless tree.

mod common;

use artic_controls::{Dock, DockPanel};
use artic_layout::geometry::{Rect, Size};
use artic_render::Color;
use artic_test::layout::{Fixed, Headless};
use common::{Case, WINDOW};
use criterion::{Criterion, criterion_group, criterion_main};

const CHILD: Size = Size::new(4.0, 2.0);
const EDGES: [Dock; 4] = [Dock::Left, Dock::Top, Dock::Right, Dock::Bottom];

/// Repeats the edges in order, with the last child filling the rest.
fn docked(count: usize, edges: &[Dock]) -> Case {
    let mut layout = Headless::new();
    layout.set_snap(false);
    let children: Vec<_> = edges
        .iter()
        .cycle()
        .take(count)
        .map(|&edge| {
            let child = layout.add("strip", Fixed::new(CHILD.width, CHILD.height));
            DockPanel::set_dock(layout.tree(), child, edge);
            child
        })
        .collect();
    let panel = DockPanel::default();
    panel
        .panel
        .background
        .set(Some(Color::rgb(32, 56, 84).into()));
    let root = layout.parent("panel", panel, &children);
    Case {
        layout,
        root,
        children,
    }
}

/// Cold layout and a full relayout each measure every node once.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = docked(count, &EDGES);
        case.bench_cold(c, "dock_panel/cold");
        case.bench_relayout(c, "dock_panel/relayout");
    }
}

/// Under infinite width the panel asks for every strip's width, including the fill.
fn infinite(c: &mut Criterion) {
    let mut case = docked(100, &[Dock::Left, Dock::Right]);
    let available = Size::new(f32::INFINITY, WINDOW.height);
    let width = case.children.iter().map(|_| CHILD.width).sum();
    assert_eq!(case.cold(available).measured, 101);
    case.layout
        .assert_desired(case.root, Size::new(width, CHILD.height));
    c.bench_function("dock_panel/infinite", |b| b.iter(|| case.cold(available)));
}

/// Moving the strip before the fill remeasures the panel and the fill alone.
fn dock_change(c: &mut Criterion) {
    let mut case = docked(10, &EDGES);
    case.cold(WINDOW);
    let strip = case.children[8];
    let mut edge = Dock::Left;
    let mut change = |case: &mut Case| {
        edge = if edge == Dock::Left {
            Dock::Top
        } else {
            Dock::Left
        };
        DockPanel::set_dock(case.layout.tree(), strip, edge);
        case.layout.run(case.root, WINDOW, 1.0)
    };
    case.layout
        .assert_rect(strip, Rect::new(8.0, 4.0, 4.0, 592.0));
    assert_eq!(change(&mut case).measured, 2);
    case.layout
        .assert_rect(strip, Rect::new(8.0, 4.0, 784.0, 2.0));
    c.bench_function("dock_panel/dock_change", |b| b.iter(|| change(&mut case)));
}

/// A fill change leaves every child's measure cached.
fn last_child_fill(c: &mut Criterion) {
    let mut case = docked(100, &EDGES);
    case.cold(WINDOW);
    let fill = case
        .layout
        .tree()
        .get_as::<DockPanel>(case.root)
        .expect("panel")
        .last_child_fill;
    let mut change = || {
        fill.set(!fill.get());
        case.layout.run(case.root, WINDOW, 1.0)
    };
    assert_eq!(change().measured, 1);
    c.bench_function("dock_panel/last_child_fill", |b| b.iter(&mut change));
}

/// Records just the panel's own background.
fn record(c: &mut Criterion) {
    docked(10, &EDGES).bench_record(c, "dock_panel/record");
}

criterion_group!(
    benches,
    passes,
    infinite,
    dock_change,
    last_child_fill,
    record
);
criterion_main!(benches);
