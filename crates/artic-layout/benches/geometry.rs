//! Geometry work in hit testing, with the paths built before timing.

use artic_layout::geometry::{
    CornerRadius, Path, PathBuilder, Point, Rect, RoundedRect, Transform,
};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

/// A closed outline with 256 segments around the origin.
fn radial_path(segment: impl Fn(PathBuilder, Point, Point) -> PathBuilder) -> Path {
    let vertex = |i: usize| {
        let (sin, cos) = (std::f32::consts::TAU * (i % 256) as f32 / 256.0).sin_cos();
        Point::new(100.0 * cos, 100.0 * sin)
    };
    (0..256)
        .fold(Path::builder(vertex(0)), |path, i| {
            segment(path, vertex(i), vertex(i + 1))
        })
        .close()
        .build()
}

/// A rectangle, a point in a corner square, and three paths that require a full walk.
fn contains(c: &mut Criterion) {
    let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
    let rounded = RoundedRect::new(rect, CornerRadius::uniform(10.0));
    let point = Point::new(4.0, 4.0);
    assert!(rect.contains(point), "point must lie inside the rectangle");
    assert!(rounded.contains(point), "point must lie inside the arc");
    let mut group = c.benchmark_group("geometry/contains");
    group.bench_function("rect", |b| {
        b.iter(|| black_box(rect).contains(black_box(point)));
    });
    group.bench_function("rounded_rect", |b| {
        b.iter(|| black_box(rounded).contains(black_box(point)));
    });
    let lines = radial_path(|path, _, end| path.line_to(end));
    let control = |p: Point| Point::new(p.x * 1.01, p.y * 1.01);
    let quads = radial_path(|path, start, end| path.quad_to(control(start), end));
    let cubics = radial_path(|path, start, end| path.cubic_to(control(start), control(end), end));
    for (name, path) in [
        ("path_lines/256", lines),
        ("path_quads/256", quads),
        ("path_cubics/256", cubics),
    ] {
        assert!(path.contains(point), "point must lie inside {name}");
        group.bench_function(name, |b| {
            b.iter(|| black_box(&path).contains(black_box(point)));
        });
    }
    group.finish();
}

/// Undo a transform that changes every coefficient.
fn invert(c: &mut Criterion) {
    let transform = Transform::rotate(0.7)
        .then(Transform::scale(2.0, 3.0))
        .then(Transform::translate(5.0, 12.0));
    assert!(transform.invert().is_some(), "transform must be invertible");
    c.bench_function("geometry/invert", |b| {
        b.iter(|| black_box(transform).invert())
    });
}

criterion_group!(geometry, contains, invert);
criterion_main!(geometry);
