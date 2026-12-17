// WrapPanel layout with natural or fixed slots, a changing width and background drawing.

mod common;

use artic_controls::WrapPanel;
use artic_layout::geometry::{Rect, Size};
use artic_layout::{LayoutStats, Orientation};
use artic_render::Color;
use common::{Case, WINDOW};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};

impl Case {
    /// Measures the panel and all its children again at the same size.
    fn relayout(&mut self) -> LayoutStats {
        self.layout
            .invalidate_measure(self.children.iter().copied().chain([self.root]));
        self.layout.run(self.root, WINDOW, 1.0)
    }
}

/// Cold layout and full relayout of the same fixed leaves.
fn passes(c: &mut Criterion) {
    for count in [10, 100, 1000] {
        let mut case = Case::new(WrapPanel::default(), count);
        case.bench_cold(c, "wrap_panel/cold");
        assert_eq!(
            case.relayout().measured,
            u32::try_from(count + 1).expect("small tree")
        );
        c.bench_with_input(
            BenchmarkId::new("wrap_panel/relayout", count),
            &count,
            |b, _| {
                b.iter(|| case.relayout());
            },
        );
    }
}

/// The fixed height puts twenty items in each column.
fn item_size(c: &mut Criterion) {
    let panel = WrapPanel::default();
    panel.orientation.set(Orientation::Vertical);
    panel.item_width.set(Some(50.0));
    panel.item_height.set(Some(30.0));
    let mut case = Case::new(panel, 100);
    assert_eq!(case.cold(WINDOW).measured, 101);
    case.layout
        .assert_desired(case.root, Size::new(250.0, 600.0));
    case.layout
        .assert_rect(case.children[99], Rect::new(200.0, 570.0, 50.0, 30.0));
    c.bench_function("wrap_panel/item_size", |b| b.iter(|| case.cold(WINDOW)));
}

/// Unlimited width keeps all hundred children on the first line.
fn infinite(c: &mut Criterion) {
    let mut case = Case::new(WrapPanel::default(), 100);
    let available = Size::new(f32::INFINITY, WINDOW.height);
    assert_eq!(case.cold(available).measured, 101);
    case.layout
        .assert_desired(case.root, Size::new(4000.0, 20.0));
    case.layout
        .assert_rect(case.children[99], Rect::new(3960.0, 0.0, 40.0, 20.0));
    c.bench_function("wrap_panel/infinite", |b| b.iter(|| case.cold(available)));
}

/// Halving and restoring the width moves the last item between rows ten and five.
fn resize(c: &mut Criterion) {
    let mut case = Case::new(WrapPanel::default(), 100);
    case.cold(WINDOW);
    let mut widths = [400.0, WINDOW.width];
    let mut resize = |case: &mut Case| {
        let available = Size::new(widths[0], WINDOW.height);
        widths.swap(0, 1);
        case.layout.run(case.root, available, 1.0)
    };
    for (x, y) in [(360.0, 180.0), (760.0, 80.0)] {
        assert!(resize(&mut case).arranged > 1);
        case.layout
            .assert_rect(case.children[99], Rect::new(x, y, 40.0, 20.0));
    }
    c.bench_function("wrap_panel/resize", |b| b.iter(|| resize(&mut case)));
}

/// Draws the panel behind the rows.
fn record(c: &mut Criterion) {
    let panel = WrapPanel::default();
    panel
        .panel
        .background
        .set(Some(Color::rgb(32, 56, 84).into()));
    Case::new(panel, 100).bench_record(c, "wrap_panel/record");
}

criterion_group!(benches, passes, item_size, infinite, resize, record);
criterion_main!(benches);
