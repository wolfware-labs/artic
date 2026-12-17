use artic_core::Object;
use artic_core::tree::NodeId;
use artic_layout::LayoutStats;
use artic_layout::geometry::Size;
use artic_render::Command;
use artic_test::layout::{Fixed, Headless};
use criterion::{BenchmarkId, Criterion};

pub(super) const WINDOW: Size = Size::new(800.0, 600.0);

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

    /// Checks that the panel and each leaf have been measured before timing this size.
    pub(super) fn bench_cold(&mut self, c: &mut Criterion, name: &str) {
        let count = self.children.len();
        let nodes = u32::try_from(count + 1).expect("small tree");
        assert_eq!(self.cold(WINDOW).measured, nodes);
        c.bench_with_input(BenchmarkId::new(name, count), &count, |b, _| {
            b.iter(|| self.cold(WINDOW));
        });
    }

    /// Records one background fill at the panel's arranged size.
    pub(super) fn bench_record(&mut self, c: &mut Criterion, name: &str) {
        self.cold(WINDOW);
        assert!(matches!(
            self.layout.record(self.root).as_slice(),
            [Command::Fill { .. }]
        ));
        c.bench_function(name, |b| b.iter(|| self.layout.record(self.root)));
    }
}
