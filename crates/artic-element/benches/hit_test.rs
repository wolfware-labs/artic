//! Point queries on laid-out trees. Each case checks the target before timing.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::Object;
use artic_core::tree::NodeId;
use artic_element::HitCache;
use artic_layout::geometry::{
    CornerRadius, Path, Point, Rect, RoundedRect, Size, Thickness, Transform,
};
use artic_render::Shape;
use common::{Board, Clipped, Fixture, laid_out};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

/// Checks the hit, then measures just the walk.
fn walk(c: &mut Criterion, name: &str, ui: &Fixture, point: Point, expected: NodeId) {
    let nodes = ui.nodes();
    assert_eq!(
        nodes.hit_test(&ui.tree, ui.root, point).unwrap().node,
        expected
    );
    c.bench_function(&format!("hit_test/{name}"), |b| {
        b.iter(|| nodes.hit_test(&ui.tree, ui.root, black_box(point)));
    });
}

/// A board of 8 by 8 tiles in rows of 100. Its first tile is tested last.
fn wide(count: usize) -> (Fixture, NodeId) {
    let size = Size::new(800.0, 8.0 * (count / 100) as f32);
    let mut ui = laid_out(Board::default(), size);
    let tile = |index: usize| {
        let x = (index % 100) as f32 * 8.0;
        let y = (index / 100) as f32 * 8.0;
        let tile = Board::default();
        tile.layout.margin.set(Thickness::new(
            x,
            y,
            size.width - x - 8.0,
            size.height - y - 8.0,
        ));
        tile
    };
    let first = ui.add(ui.root, tile(0));
    for index in 1..count {
        ui.add(ui.root, tile(index));
    }
    ui.run(size);
    (ui, first)
}

/// Compare the walk, a repeat and a change of point within the first tile.
fn siblings(c: &mut Criterion) {
    let point = Point::new(4.0, 4.0);
    for count in [100, 1000, 10_000] {
        let (ui, first) = wide(count);
        walk(c, &format!("wide/{count}"), &ui, point, first);
    }
    let (ui, first) = wide(1000);
    let nodes = ui.nodes();
    let mut cache = HitCache::default();
    let mut query = |point| cache.hit_test(&nodes, &ui.tree, ui.root, point);
    assert_eq!(query(point).unwrap().node, first);
    c.bench_function("hit_test/cached/1000", |b| {
        b.iter(|| query(black_box(point)));
    });
    let mut points = [point, Point::new(5.0, 4.0)];
    for point in points {
        assert_eq!(query(point).unwrap().node, first);
    }
    c.bench_function("hit_test/cache_miss/1000", |b| {
        b.iter(|| {
            points.swap(0, 1);
            query(black_box(points[1]))
        });
    });
}

/// Nested elements sharing a center, each with a half-pixel margin.
fn chain<T: Object>(depth: usize, element: impl Fn() -> T) -> (Fixture, NodeId) {
    let size = Size::new(512.0, 512.0);
    let mut ui = laid_out(element(), size);
    let mut parent = ui.root;
    for _ in 1..depth {
        parent = ui.add(parent, element());
    }
    ui.run(size);
    (ui, parent)
}

/// Cost per level with an offset alone or with both a transform and clip.
fn nested(c: &mut Criterion) {
    let center = Point::new(256.0, 256.0);
    for depth in [16, 64, 256] {
        let (ui, leaf) = chain(depth, || {
            let board = Board::default();
            board.layout.margin.set(Thickness::uniform(0.5));
            board
        });
        walk(c, &format!("deep/{depth}"), &ui, center, leaf);
    }
    let transform = Transform::rotate(0.05).then(Transform::scale(1.01, 1.01));
    let (ui, leaf) = chain(64, || {
        let clipped = Clipped::to(Rect::new(0.0, 0.0, 512.0, 512.0));
        clipped.layout.margin.set(Thickness::uniform(0.5));
        clipped.appearance.render_transform.set(Some(transform));
        clipped
    });
    walk(c, "transformed/64", &ui, center, leaf);
}

/// Closed paths around the center of a 100 by 100 box.
fn outlines(segments: usize) -> [(&'static str, Path); 2] {
    let vertex = |i: usize, radius: f32| {
        let angle = std::f32::consts::TAU * (i % segments) as f32 / segments as f32;
        Point::new(50.0 + radius * angle.cos(), 50.0 + radius * angle.sin())
    };
    let mut lines = Path::builder(vertex(0, 40.0));
    let mut cubics = Path::builder(vertex(0, 40.0));
    for i in 0..segments {
        let end = vertex(i + 1, 40.0);
        lines = lines.line_to(end);
        cubics = cubics.cubic_to(vertex(i, 41.0), vertex(i + 1, 41.0), end);
    }
    [
        ("lines", lines.close().build()),
        ("cubics", cubics.close().build()),
    ]
}

/// A child behind a clip can win only after the clip accepts the point.
fn clips(c: &mut Criterion) {
    let size = Size::new(100.0, 100.0);
    let mut clipped = |name: &str, shape: Shape, point| {
        let mut ui = laid_out(Clipped::to(shape), size);
        let child = ui.add(ui.root, Board::default());
        ui.run(size);
        walk(c, name, &ui, point, child);
    };
    for count in [16, 256] {
        for (kind, path) in outlines(count) {
            clipped(
                &format!("path_clip/{kind}/{count}"),
                Shape::Path(path),
                Point::new(50.0, 50.0),
            );
        }
    }
    let rounded = RoundedRect::new(Rect::from_size(size), CornerRadius::uniform(8.0));
    clipped(
        "rounded_clip",
        Shape::RoundedRect(rounded),
        Point::new(3.0, 3.0),
    );
}

criterion_group!(benches, siblings, nested, clips);
criterion_main!(benches);
