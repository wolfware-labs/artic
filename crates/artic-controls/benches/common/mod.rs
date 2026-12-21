#![allow(dead_code, reason = "each bench binary uses part of it")]

use artic_controls::Panel;
use artic_core::Object;
use artic_core::tree::NodeId;
use artic_layout::LayoutStats;
use artic_layout::geometry::Size;
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use criterion::{BenchmarkId, Criterion};

pub(super) const WINDOW: Size = Size::new(800.0, 600.0);

/// The fill color for the panel recording benchmarks.
const BACKGROUND: Color = Color::rgb(32, 56, 84);

/// Gives a panel the background `Case::bench_record` draws.
pub(super) fn paint(panel: &Panel) {
    panel.background.set(Some(BACKGROUND.into()));
}

/// A panel and its fixed leaves, ready to lay out repeatedly.
pub(super) struct Case {
    pub(super) layout: Headless,
    pub(super) root: NodeId,
    pub(super) children: Vec<NodeId>,
}

impl Case {
    /// Leaves request 40 by 20 logical pixels before the panel applies its own rules.
    pub(super) fn new(panel: impl Object, count: usize) -> Self {
        let mut layout = Headless::new();
        layout.set_snap(false);
        let children: Vec<_> = (0..count)
            .map(|_| layout.add("child", Fixed::new(40.0, 20.0)))
            .collect();
        let root = layout.parent("panel", panel, &children);
        Self {
            layout,
            root,
            children,
        }
    }

    /// A new manager lays out the existing tree.
    pub(super) fn cold(&mut self, available: Size) -> LayoutStats {
        self.layout.run_fresh(self.root, available, 1.0)
    }

    /// Invalidates the panel and every leaf before laying out the same tree.
    fn relayout(&mut self) -> LayoutStats {
        self.layout
            .invalidate_measure(self.children.iter().copied().chain([self.root]));
        self.layout.run(self.root, WINDOW, 1.0)
    }

    /// Times a fresh layout manager on the same tree.
    pub(super) fn bench_cold(&mut self, c: &mut Criterion, name: &str) {
        self.bench_pass(c, name, |case| case.cold(WINDOW));
    }

    /// Times a full measure and arrange after invalidation.
    pub(super) fn bench_relayout(&mut self, c: &mut Criterion, name: &str) {
        self.bench_pass(c, name, Self::relayout);
    }

    /// Checks that the pass measures the panel and each leaf before timing it.
    fn bench_pass(
        &mut self,
        c: &mut Criterion,
        name: &str,
        pass: impl Fn(&mut Self) -> LayoutStats,
    ) {
        let count = self.children.len();
        let nodes = u32::try_from(count + 1).expect("small tree");
        assert_eq!(pass(self).measured, nodes);
        c.bench_with_input(BenchmarkId::new(name, count), &count, |b, _| {
            b.iter(|| pass(self));
        });
    }

    /// Records one background fill at the panel's arranged size.
    /// The builder paints the panel with [`paint`] first.
    pub(super) fn bench_record(&mut self, c: &mut Criterion, name: &str) {
        self.cold(WINDOW);
        assert!(matches!(
            self.layout.record(self.root).as_slice(),
            [Command::Fill { .. }]
        ));
        c.bench_function(name, |b| b.iter(|| self.layout.record(self.root)));
    }
}
