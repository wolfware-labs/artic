// Canvas layout, offset changes and background drawing through a headless tree.

use artic_controls::Canvas;
use artic_core::tree::NodeId;
use artic_layout::geometry::Size;
use artic_layout::{LayoutManager, LayoutStats};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};

const WINDOW: Size = Size::new(800.0, 600.0);

/// A canvas with fixed-size children, ready for repeated layout passes.
struct Case {
    layout: Headless,
    root: NodeId,
    children: Vec<NodeId>,
}

impl Case {
    /// Each group of four children covers all four corners.
    fn new(count: usize) -> Self {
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
        Self {
            layout,
            root,
            children,
        }
    }

    /// Lays out the tree in the same window on each pass.
    fn run(&mut self) -> LayoutStats {
        self.layout.run(self.root, WINDOW, 1.0)
    }

    /// Starts a new manager on the existing tree.
    fn cold(&mut self) -> LayoutStats {
        *self.layout.manager() = LayoutManager::default();
        self.run()
    }

    /// Invalidates every node before laying out the same canvas.
    fn relayout(&mut self) -> LayoutStats {
        let tree = self.layout.tree();
        for &node in self.children.iter().chain([&self.root]) {
            LayoutManager::invalidate_measure(tree, node);
        }
        self.run()
    }
}

/// Cold layout and full relayout measure every node. Moving one child only arranges two nodes.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = Case::new(count);
        let nodes = u32::try_from(count + 1).expect("small tree");
        assert_eq!(case.cold().measured, nodes);
        c.bench_with_input(BenchmarkId::new("canvas/cold", count), &count, |b, _| {
            b.iter(|| case.cold());
        });
        assert_eq!(case.relayout().measured, nodes);
        c.bench_with_input(
            BenchmarkId::new("canvas/relayout", count),
            &count,
            |b, _| {
                b.iter(|| case.relayout());
            },
        );

        let child = case.children[0];
        let mut left = 20.0;
        let mut change = || {
            left = -left;
            Canvas::set_left(case.layout.tree(), child, Some(left));
            case.run()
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
    let mut case = Case::new(10);
    case.cold();
    assert!(matches!(
        case.layout.record(case.root).as_slice(),
        [Command::Fill { .. }]
    ));
    c.bench_function("canvas/record", |b| {
        b.iter(|| case.layout.record(case.root))
    });
}

criterion_group!(benches, passes, record);
criterion_main!(benches);
