// Grid layout through the same element cast table as a running window.

use artic_controls::{Border, Grid};
use artic_core::tree::NodeId;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{LayoutManager, LayoutStats};
use artic_render::{Color, Command};
use artic_test::layout::Headless;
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

criterion_group!(benches, passes, record, spans, infinite, nested, row_change);
criterion_main!(benches);
