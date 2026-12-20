// Grid layout through the same element cast table as a running window.

use artic_controls::{Border, Grid};
use artic_core::tree::NodeId;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{LayoutManager, LayoutStats};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::num::NonZeroUsize;

const WINDOW: Size = Size::new(800.0, 600.0);

/// The grid and its children, ready for repeated layout passes.
struct Case {
    layout: Headless,
    root: NodeId,
    children: Vec<NodeId>,
}

impl Case {
    /// Each group of four children exercises fixed, Auto and weighted star columns.
    fn new(count: usize) -> Self {
        let mut layout = Headless::new();
        layout.set_snap(false);
        let grid = Grid::default();
        grid.column_definitions
            .set("40,Auto,*,2*".parse().expect("columns"));
        grid.row_definitions.set("Auto,Auto".parse().expect("rows"));
        let mut children = Vec::with_capacity(count);
        for index in 0..count {
            let border = Border::default();
            border.layout.width.set(Some(20.0));
            border.layout.height.set(Some(10.0));
            let child = layout.add("border", border);
            Grid::set_column(layout.tree(), child, index % 4);
            Grid::set_row(layout.tree(), child, index / 4 % 2);
            children.push(child);
        }
        let root = layout.parent("grid", grid, &children);
        Self {
            layout,
            root,
            children,
        }
    }

    /// Starts a new manager on the existing tree.
    fn cold(&mut self, available: Size) -> LayoutStats {
        *self.layout.manager() = LayoutManager::default();
        self.layout.run(self.root, available, 1.0)
    }

    /// Invalidates every node before laying out the same tree.
    fn relayout(&mut self) -> LayoutStats {
        let tree = self.layout.tree();
        LayoutManager::invalidate_measure(tree, self.root);
        for &child in &self.children {
            LayoutManager::invalidate_measure(tree, child);
        }
        self.layout.run(self.root, WINDOW, 1.0)
    }
}

// The first measure and a full relayout of the same grid.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = Case::new(count);
        let nodes = u32::try_from(count + 1).expect("small tree");
        assert_eq!(case.cold(WINDOW).measured, nodes);
        c.bench_with_input(BenchmarkId::new("grid/cold", count), &count, |b, _| {
            b.iter(|| case.cold(WINDOW));
        });
        assert_eq!(case.relayout().measured, nodes);
        c.bench_with_input(BenchmarkId::new("grid/relayout", count), &count, |b, _| {
            b.iter(|| case.relayout());
        });
    }
}

// Record the background of a grid after laying out its children once.
fn record(c: &mut Criterion) {
    let mut case = Case::new(100);
    let color = Color::rgb(12, 34, 56);
    case.layout
        .tree()
        .get_as::<Grid>(case.root)
        .expect("grid")
        .panel
        .background
        .set(Some(color.into()));
    case.cold(WINDOW);
    assert!(matches!(case.layout.record(case.root).as_slice(),
        [Command::Fill { brush, .. }, ..] if *brush == color.into()
    ));
    c.bench_function("grid/record", |b| b.iter(|| case.layout.record(case.root)));
}

// Overlapping spans include a wide child that grows its Auto column.
fn spans(c: &mut Criterion) {
    let mut case = Case::new(100);
    let span = NonZeroUsize::new(2).expect("two");
    let tree = case.layout.tree();
    tree.get_as::<Border>(case.children[0])
        .expect("border")
        .layout
        .width
        .set(Some(80.0));
    for &child in &case.children {
        Grid::set_column_span(tree, child, span);
        Grid::set_row_span(tree, child, span);
    }
    assert_eq!(case.cold(WINDOW).measured, 101);
    c.bench_function("grid/spans", |b| b.iter(|| case.cold(WINDOW)));
}

// Each wider leaf grows every Auto column in the longest list a definition string allows.
fn wide_auto_spans(c: &mut Criterion) {
    let count = 32_768;
    let span = NonZeroUsize::new(Grid::MAX_TRACKS).expect("tracks");
    let available = Size::new(Grid::MAX_TRACKS as f32, 10.0);
    let mut layout = Headless::new();
    layout.set_snap(false);
    let grid = Grid::default();
    grid.column_definitions.set(
        vec!["Auto"; Grid::MAX_TRACKS]
            .join(",")
            .parse()
            .expect("columns"),
    );
    let mut children = Vec::with_capacity(count + Grid::MAX_TRACKS);
    let width = |i: usize| 1.0 + i as f32 / Grid::MAX_TRACKS as f32;
    for i in 0..count {
        let leaf = layout.add("leaf", Fixed::new(width(i), available.height));
        Grid::set_column_span(layout.tree(), leaf, span);
        children.push(leaf);
    }
    for column in 0..Grid::MAX_TRACKS {
        let marker = layout.add("column", Fixed::new(0.0, 0.0));
        Grid::set_column(layout.tree(), marker, column);
        children.push(marker);
    }
    let root = layout.parent("grid", grid, &children);
    let mut case = Case {
        layout,
        root,
        children,
    };
    case.cold(available);
    let widest = width(count - 1);
    let track = widest / Grid::MAX_TRACKS as f32;
    for (column, marker) in case.children.drain(count..).enumerate() {
        case.layout.assert_rect(
            marker,
            Rect::new(column as f32 * track, 0.0, track, available.height),
        );
        case.layout.tree().free(marker);
    }
    let measures = u32::try_from(2 * count + 1).expect("two per leaf and one for the grid");
    assert_eq!(case.cold(available).measured, measures);
    case.layout
        .assert_desired(root, Size::new(widest, available.height));
    let mut group = c.benchmark_group("grid");
    group.sample_size(10);
    group.bench_function("wide_auto_spans", |b| b.iter(|| case.cold(available)));
    group.finish();
}

// Measures star columns at infinity so they take their content minimums.
fn infinite(c: &mut Criterion) {
    let mut case = Case::new(100);
    let available = Size::new(f32::INFINITY, WINDOW.height);
    assert_eq!(case.cold(available).measured, 101);
    case.layout
        .assert_desired(case.root, Size::new(100.0, 20.0));
    c.bench_function("grid/infinite", |b| b.iter(|| case.cold(available)));
}

// A leaf under three nested Auto tracks costs one measure per node.
fn nested(c: &mut Criterion) {
    let mut layout = Headless::new();
    let mut root = layout.add("leaf", Border::default());
    for _ in 0..3 {
        let grid = Grid::default();
        grid.column_definitions.set("Auto".parse().expect("column"));
        grid.row_definitions.set("Auto".parse().expect("row"));
        root = layout.parent("grid", grid, &[root]);
    }
    let mut case = Case {
        layout,
        root,
        children: Vec::new(),
    };
    assert_eq!(case.cold(WINDOW).measured, 4);
    c.bench_function("grid/nested", |b| b.iter(|| case.cold(WINDOW)));
}

// Moving a child between identical rows only remeasures the grid.
fn row_change(c: &mut Criterion) {
    let mut case = Case::new(100);
    case.cold(WINDOW);
    let child = case.children[0];
    let mut row = 0;
    let mut change = |case: &mut Case| {
        row ^= 1;
        Grid::set_row(case.layout.tree(), child, row);
        case.layout.run(case.root, WINDOW, 1.0)
    };
    assert_eq!(change(&mut case).measured, 1);
    case.layout
        .assert_rect(child, Rect::new(10.0, 10.0, 20.0, 10.0));
    c.bench_function("grid/row_change", |b| b.iter(|| change(&mut case)));
}

criterion_group!(
    benches,
    passes,
    record,
    spans,
    wide_auto_spans,
    infinite,
    nested,
    row_change
);
criterion_main!(benches);
