// DockPanel layout, invalidation and background drawing through a headless tree.

use artic_controls::{Dock, DockPanel};
use artic_core::tree::NodeId;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{LayoutManager, LayoutStats};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};

const WINDOW: Size = Size::new(800.0, 600.0);
const CHILD: Size = Size::new(4.0, 2.0);
const EDGES: [Dock; 4] = [Dock::Left, Dock::Top, Dock::Right, Dock::Bottom];

/// One panel with fixed requests, ready for repeated layout passes.
struct Case {
    layout: Headless,
    root: NodeId,
    children: Vec<NodeId>,
}

impl Case {
    /// Repeats the edges in order, with the last child filling the rest.
    fn new(count: usize, edges: &[Dock]) -> Self {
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
        Self {
            layout,
            root,
            children,
        }
    }

    /// Starts a new manager on the same tree.
    fn cold(&mut self, available: Size) -> LayoutStats {
        *self.layout.manager() = LayoutManager::default();
        self.layout.run(self.root, available, 1.0)
    }

    /// Invalidates the panel and every strip.
    fn relayout(&mut self) -> LayoutStats {
        let tree = self.layout.tree();
        LayoutManager::invalidate_measure(tree, self.root);
        for &child in &self.children {
            LayoutManager::invalidate_measure(tree, child);
        }
        self.layout.run(self.root, WINDOW, 1.0)
    }
}

/// Cold layout and a full relayout each measure every node once.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = Case::new(count, &EDGES);
        let nodes = u32::try_from(count + 1).expect("small tree");
        assert_eq!(case.cold(WINDOW).measured, nodes);
        c.bench_with_input(
            BenchmarkId::new("dock_panel/cold", count),
            &count,
            |b, _| {
                b.iter(|| case.cold(WINDOW));
            },
        );
        assert_eq!(case.relayout().measured, nodes);
        c.bench_with_input(
            BenchmarkId::new("dock_panel/relayout", count),
            &count,
            |b, _| {
                b.iter(|| case.relayout());
            },
        );
    }
}

/// Under infinite width the panel asks for every strip's width, including the fill.
fn infinite(c: &mut Criterion) {
    let mut case = Case::new(100, &[Dock::Left, Dock::Right]);
    let available = Size::new(f32::INFINITY, WINDOW.height);
    let width = case.children.iter().map(|_| CHILD.width).sum();
    assert_eq!(case.cold(available).measured, 101);
    case.layout
        .assert_desired(case.root, Size::new(width, CHILD.height));
    c.bench_function("dock_panel/infinite", |b| b.iter(|| case.cold(available)));
}

/// Moving the strip before the fill remeasures the panel and the fill alone.
fn dock_change(c: &mut Criterion) {
    let mut case = Case::new(10, &EDGES);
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
    let mut case = Case::new(100, &EDGES);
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
    let mut case = Case::new(10, &EDGES);
    case.cold(WINDOW);
    assert!(matches!(
        case.layout.record(case.root).as_slice(),
        [Command::Fill { .. }]
    ));
    c.bench_function("dock_panel/record", |b| {
        b.iter(|| case.layout.record(case.root))
    });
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
