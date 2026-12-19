use crate::geometry::{Point, Rect};
use std::sync::Arc;

/// One step of a [`Path`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathElement {
    /// Starts a figure at the point.
    MoveTo(Point),
    /// A straight line to the point.
    LineTo(Point),
    /// A quadratic Bézier curve, pulled toward the control point, to the end point.
    QuadTo(Point, Point),
    /// A cubic Bézier curve, pulled toward two control points, to the end point.
    CubicTo(Point, Point, Point),
    /// A straight line back to the figure's start, which closes it.
    Close,
}

impl PathElement {
    fn points(self) -> impl Iterator<Item = Point> {
        let (points, count) = match self {
            PathElement::MoveTo(point) | PathElement::LineTo(point) => ([point; 3], 1),
            PathElement::QuadTo(control, end) => ([control, end, end], 2),
            PathElement::CubicTo(first, second, end) => ([first, second, end], 3),
            PathElement::Close => ([Point::ZERO; 3], 0),
        };
        points.into_iter().take(count)
    }
}

/// Which areas of a [`Path`] are inside it where its outline crosses itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FillRule {
    /// A point is inside when a ray from it crosses the outline an odd number of times, so where
    /// figures overlap they cancel out.
    #[default]
    EvenOdd,
    /// A point is inside when the outline winds around it, in either direction, so overlaps stay
    /// filled.
    NonZero,
}

/// An outline of straight lines and curves, in one or more figures, with the rule that decides
/// what's inside it.
///
/// A fill or a clip treats an open figure as closed by a straight line back to its start; a stroke
/// leaves it open. Cloning a path shares its elements rather than copying them.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    elements: Arc<[PathElement]>,
    fill_rule: FillRule,
}

impl Path {
    /// Starts a path whose first figure begins at `start`.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_layout::geometry::{FillRule, Path, Point};
    ///
    /// let triangle = Path::builder(Point::new(50.0, 0.0))
    ///     .line_to(Point::new(100.0, 100.0))
    ///     .line_to(Point::new(0.0, 100.0))
    ///     .close()
    ///     .fill_rule(FillRule::NonZero)
    ///     .build();
    /// assert_eq!(triangle.elements().len(), 4);
    /// ```
    #[must_use]
    pub fn builder(start: Point) -> PathBuilder {
        PathBuilder {
            elements: vec![PathElement::MoveTo(start)],
            start,
            closed: false,
            fill_rule: FillRule::default(),
        }
    }

    /// The elements, in order. The first is always a `MoveTo`, and a segment never directly follows
    /// a `Close`.
    #[must_use]
    pub fn elements(&self) -> &[PathElement] {
        &self.elements
    }

    /// The rule that decides what's inside where the path crosses itself.
    #[must_use]
    pub fn fill_rule(&self) -> FillRule {
        self.fill_rule
    }

    /// The smallest rectangle holding the path: its points and the furthest reach of each curve,
    /// which can be well inside its control points.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        let mut reached = Vec::with_capacity(self.elements.len());
        let (mut figure, mut current) = (Point::ZERO, Point::ZERO);
        for element in self.elements.iter().copied() {
            match element {
                PathElement::MoveTo(point) => figure = point,
                PathElement::QuadTo(control, end) => {
                    let at = |t| quad_at(current, control, end, t);
                    reached.extend(quad_turns(current.x, control.x, end.x).map(at));
                    reached.extend(quad_turns(current.y, control.y, end.y).map(at));
                }
                PathElement::CubicTo(first, second, end) => {
                    let at = |t| cubic_at(current, first, second, end, t);
                    reached.extend(cubic_turns(current.x, first.x, second.x, end.x).map(at));
                    reached.extend(cubic_turns(current.y, first.y, second.y, end.y).map(at));
                }
                PathElement::LineTo(_) | PathElement::Close => {}
            }
            current = element.points().last().unwrap_or(figure);
            reached.push(current);
        }
        point_bounds(reached.into_iter())
    }

    /// Whether a fill covers the point, closing open figures and applying the path's fill rule.
    ///
    /// Curves are flattened to a tolerance of 1/64 of a logical pixel, up to 256 segments per
    /// curve. Points on or near the outline can fall on either side. A path with a nonfinite
    /// vertex or control point covers nothing.
    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        let mut finite = true;
        let bounds = point_bounds(self.points().inspect(|point| finite &= point.is_finite()));
        if !finite || !bounds.contains(point) {
            return false;
        }
        let mut winding = 0;
        let (mut figure, mut current) = (Point::ZERO, Point::ZERO);
        for element in self.elements.iter().copied() {
            let start = current;
            let mut line = |end| {
                winding += crossing(point, current, end);
                current = end;
            };
            match element {
                PathElement::MoveTo(next) => {
                    line(figure);
                    figure = next;
                    current = next;
                }
                PathElement::LineTo(end) => line(end),
                PathElement::QuadTo(control, end) => {
                    let estimate = quad_estimate(start, control, end);
                    flatten(estimate, |t| quad_at(start, control, end, t), line);
                }
                PathElement::CubicTo(first, second, end) => {
                    let estimate = cubic_estimate(start, first, second, end);
                    flatten(estimate, |t| cubic_at(start, first, second, end, t), line);
                }
                PathElement::Close => line(figure),
            }
        }
        winding += crossing(point, current, figure);
        match self.fill_rule {
            FillRule::EvenOdd => winding % 2 != 0,
            FillRule::NonZero => winding != 0,
        }
    }

    /// Whether every point, control points included, is finite: no NaN or infinite coordinate.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.points().all(Point::is_finite)
    }

    /// Visits each vertex and control point in element order.
    #[must_use = "the iterator visits points only when consumed"]
    fn points(&self) -> impl Iterator<Item = Point> {
        self.elements.iter().flat_map(|element| element.points())
    }
}

/// Builds a [`Path`] one segment at a time. [`Path::builder`] makes one.
#[derive(Debug, Clone)]
pub struct PathBuilder {
    elements: Vec<PathElement>,
    start: Point,
    closed: bool,
    fill_rule: FillRule,
}

impl PathBuilder {
    /// Starts another figure at `point`.
    #[must_use]
    pub fn move_to(mut self, point: Point) -> PathBuilder {
        self.elements.push(PathElement::MoveTo(point));
        self.start = point;
        self.closed = false;
        self
    }

    /// Adds a straight line to `point`.
    #[must_use]
    pub fn line_to(self, point: Point) -> PathBuilder {
        self.segment(PathElement::LineTo(point))
    }

    /// Adds a quadratic Bézier curve, pulled toward `control`, to `end`.
    #[must_use]
    pub fn quad_to(self, control: Point, end: Point) -> PathBuilder {
        self.segment(PathElement::QuadTo(control, end))
    }

    /// Adds a cubic Bézier curve, pulled toward `first` and then `second`, to `end`.
    #[must_use]
    pub fn cubic_to(self, first: Point, second: Point, end: Point) -> PathBuilder {
        self.segment(PathElement::CubicTo(first, second, end))
    }

    /// Closes the figure with a straight line back to its start. A segment added after it starts
    /// from that start again, as in SVG.
    #[must_use]
    pub fn close(mut self) -> PathBuilder {
        self.elements.push(PathElement::Close);
        self.closed = true;
        self
    }

    /// Sets the rule that decides what's inside where the path crosses itself: `EvenOdd` unless
    /// set.
    #[must_use]
    pub fn fill_rule(mut self, fill_rule: FillRule) -> PathBuilder {
        self.fill_rule = fill_rule;
        self
    }

    /// The finished path.
    #[must_use]
    pub fn build(self) -> Path {
        Path {
            elements: self.elements.into(),
            fill_rule: self.fill_rule,
        }
    }

    /// Adds `element` to the figure, first starting it again at its start if it was closed.
    fn segment(self, element: PathElement) -> PathBuilder {
        let start = self.start;
        let mut builder = if self.closed {
            self.move_to(start)
        } else {
            self
        };
        builder.elements.push(element);
        builder
    }
}

/// Returns the box of the given points. Including controls encloses the whole curve.
#[must_use]
fn point_bounds(mut points: impl Iterator<Item = Point>) -> Rect {
    let first = points.next().unwrap_or_default();
    let (min, max) = points.fold((first, first), |(min, max), point| {
        (
            Point::new(min.x.min(point.x), min.y.min(point.y)),
            Point::new(max.x.max(point.x), max.y.max(point.y)),
        )
    });
    Rect::new(min.x, min.y, max.x - min.x, max.y - min.y)
}

/// The signed crossing of a ray to the right, counting a shared vertex only at its upper end.
#[must_use]
fn crossing(point: Point, start: Point, end: Point) -> i64 {
    if (start.y > point.y) == (end.y > point.y) {
        return 0;
    }
    let [x, y, x0, y0, x1, y1] = [point.x, point.y, start.x, start.y, end.x, end.y].map(f64::from);
    let t = (y - y0) / (y1 - y0);
    if x0 + t * (x1 - x0) <= x {
        0
    } else if y1 > y0 {
        1
    } else {
        -1
    }
}

/// The length of a second difference in Wang's formula for uniform subdivision.
#[must_use]
fn second_difference(a: Point, b: Point, c: Point) -> f32 {
    (a.x + c.x - 2.0 * b.x).hypot(a.y + c.y - 2.0 * b.y)
}

/// Returns Wang's segment estimate for a quadratic curve at tolerance 1/64.
#[must_use]
fn quad_estimate(start: Point, control: Point, end: Point) -> f32 {
    (16.0 * second_difference(start, control, end)).sqrt()
}

/// Wang's segment estimate at tolerance 1/64, using the larger second difference.
#[must_use]
fn cubic_estimate(start: Point, first: Point, second: Point, end: Point) -> f32 {
    let a = second_difference(start, first, second);
    let b = second_difference(first, second, end);
    if a.is_nan() || b.is_nan() {
        return f32::NAN;
    }
    (48.0 * a.max(b)).sqrt()
}

/// Bounds the work even if the estimate overflowed or lost precision.
#[must_use]
fn curve_pieces(estimate: f32) -> usize {
    const CAP: usize = 256;
    if estimate.is_finite() {
        (estimate.ceil() as usize).clamp(1, CAP)
    } else {
        CAP
    }
}

/// Emits each successive endpoint, including the end of the curve.
fn flatten(estimate: f32, at: impl Fn(f32) -> Point, mut line: impl FnMut(Point)) {
    let pieces = curve_pieces(estimate);
    for step in 1..=pieces {
        line(at(step as f32 / pieces as f32));
    }
}

fn quad_turns(start: f32, control: f32, end: f32) -> impl Iterator<Item = f32> {
    let [start, control, end] = [start, control, end].map(f64::from);
    let t = (start - control) / (start - 2.0 * control + end);
    Some(t)
        .filter(|t| (0.0..=1.0).contains(t))
        .map(|t| t as f32)
        .into_iter()
}

fn cubic_turns(start: f32, first: f32, second: f32, end: f32) -> impl Iterator<Item = f32> {
    let [start, first, second, end] = [start, first, second, end].map(f64::from);
    let (a, b, c) = (first - start, second - first, end - second);
    let (qa, qb, qc) = (a - 2.0 * b + c, 2.0 * (b - a), a);
    let q = -0.5 * (qb + (qb * qb - 4.0 * qa * qc).sqrt().copysign(qb));
    [q / qa, qc / q]
        .into_iter()
        .filter(|t| (0.0..=1.0).contains(t))
        .map(|t| t as f32)
}

fn lerp(from: Point, to: Point, t: f32) -> Point {
    let t = f64::from(t);
    let at = |from: f32, to: f32| (f64::from(from) * (1.0 - t) + f64::from(to) * t) as f32;
    Point::new(at(from.x, to.x), at(from.y, to.y))
}

fn quad_at(start: Point, control: Point, end: Point, t: f32) -> Point {
    lerp(lerp(start, control, t), lerp(control, end, t), t)
}

fn cubic_at(start: Point, first: Point, second: Point, end: Point, t: f32) -> Point {
    lerp(
        quad_at(start, first, second, t),
        quad_at(first, second, end, t),
        t,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    /// Draws the outer square and starts the inner one.
    #[must_use]
    fn nested_squares() -> PathBuilder {
        Path::builder(Point::ZERO)
            .line_to(Point::new(10.0, 0.0))
            .line_to(Point::new(10.0, 10.0))
            .line_to(Point::new(0.0, 10.0))
            .close()
            .move_to(Point::new(2.0, 2.0))
    }

    // Two figures wound alike cancel only under the even-odd rule.
    #[test]
    fn path_contains_follows_the_fill_rule() {
        let squares = nested_squares()
            .line_to(Point::new(8.0, 2.0))
            .line_to(Point::new(8.0, 8.0))
            .line_to(Point::new(2.0, 8.0))
            .close();
        let even_odd = squares.clone().build();
        let non_zero = squares.fill_rule(FillRule::NonZero).build();

        assert!(even_odd.contains(Point::new(1.0, 2.0)));
        assert!(!even_odd.contains(Point::new(5.0, 5.0)));
        assert!(non_zero.contains(Point::new(5.0, 5.0)));
        assert!(!non_zero.contains(Point::new(15.0, 5.0)));
    }

    // Opposite windings cancel in the hole and leave the band filled.
    #[test]
    fn path_contains_nonzero_respects_direction() {
        let ring = nested_squares()
            .line_to(Point::new(2.0, 8.0))
            .line_to(Point::new(8.0, 8.0))
            .line_to(Point::new(8.0, 2.0))
            .close()
            .fill_rule(FillRule::NonZero)
            .build();

        assert!(!ring.contains(Point::new(5.0, 5.0)));
        assert!(ring.contains(Point::new(1.0, 5.0)));
    }

    // The implicit closing edge completes the winding and cancels the left crossing.
    #[test]
    fn path_contains_nonzero_closes_the_last_figure() {
        let triangle = Path::builder(Point::new(5.0, 0.0))
            .line_to(Point::new(0.0, 10.0))
            .line_to(Point::new(10.0, 10.0))
            .fill_rule(FillRule::NonZero)
            .build();

        assert!(triangle.contains(Point::new(5.0, 5.0)));
        assert!(!triangle.contains(Point::new(1.0, 5.0)));
    }

    // A nonfinite vertex invalidates the outline under either fill rule.
    #[test]
    fn path_contains_rejects_nonfinite_vertices() {
        for rule in [FillRule::EvenOdd, FillRule::NonZero] {
            let left = Path::builder(Point::ZERO)
                .line_to(Point::new(f32::NAN, 10.0))
                .line_to(Point::new(10.0, 10.0))
                .line_to(Point::new(10.0, 0.0))
                .close()
                .fill_rule(rule)
                .build();
            let right = Path::builder(Point::ZERO)
                .line_to(Point::new(10.0, 0.0))
                .line_to(Point::new(f32::NAN, 10.0))
                .line_to(Point::new(0.0, 10.0))
                .close()
                .fill_rule(rule)
                .build();

            assert!(!left.contains(Point::new(5.0, 5.0)), "left edge, {rule:?}");
            assert!(
                !right.contains(Point::new(5.0, 5.0)),
                "right edge, {rule:?}"
            );
        }
    }

    // An invalid start or control invalidates even a separate, finite figure.
    #[test]
    fn path_contains_rejects_nonfinite_starts_and_controls() {
        let bad = Point::new(0.0, f32::INFINITY);
        for prefix in [
            Path::builder(bad),
            Path::builder(Point::ZERO).quad_to(bad, Point::ZERO),
            Path::builder(Point::ZERO).cubic_to(Point::ZERO, bad, Point::ZERO),
        ] {
            let path = prefix
                .move_to(Point::ZERO)
                .line_to(Point::new(10.0, 0.0))
                .line_to(Point::new(10.0, 10.0))
                .close()
                .build();

            assert!(!path.contains(Point::new(7.0, 3.0)));
        }
    }

    // A new figure and the end of the path each close the previous triangle.
    #[test]
    fn path_contains_closes_an_open_figure() {
        let triangle = Path::builder(Point::ZERO)
            .line_to(Point::new(0.0, 10.0))
            .line_to(Point::new(10.0, 10.0));

        for path in [
            triangle.clone().build(),
            triangle.move_to(Point::ZERO).build(),
        ] {
            assert!(path.contains(Point::new(2.0, 5.0)));
            assert!(!path.contains(Point::new(8.0, 5.0)));
        }
    }

    // A quadratic arch encloses points above its chord and below its peak.
    #[test]
    fn path_contains_follows_curves() {
        let path = Path::builder(Point::new(0.0, 10.0))
            .quad_to(Point::new(5.0, -10.0), Point::new(10.0, 10.0))
            .build();

        assert!(path.contains(Point::new(5.0, 2.0)));
        assert!(!path.contains(Point::new(5.0, -1.0)));
        assert!(!path.contains(Point::new(1.0, 2.0)));
    }

    // An arch whose estimate overflows still takes a bounded number of steps.
    #[test]
    fn path_contains_bounds_huge_curves() {
        let path = Path::builder(Point::ZERO)
            .cubic_to(
                Point::new(0.0, 3.4e38),
                Point::new(10.0, 3.4e38),
                Point::new(10.0, 0.0),
            )
            .build();

        assert!(path.contains(Point::new(5.0, 1e38)));
    }

    // A second difference of length 16 gives this quad exactly 16 pieces.
    #[test]
    fn quad_estimate_uses_the_second_difference() {
        let control = Point::new(8.0, 8.0);
        let end = Point::new(16.0, 0.0);
        let estimate = quad_estimate(Point::ZERO, control, end);

        assert_eq!(second_difference(Point::ZERO, control, end), 16.0);
        assert_eq!(estimate, 16.0);
        assert_eq!(curve_pieces(estimate), 16);
    }

    // Both second differences have length five, and the estimate rounds up to 16.
    #[test]
    fn cubic_estimate_uses_the_second_differences() {
        let first = Point::new(0.0, 3.0);
        let second = Point::new(4.0, 3.0);
        let end = Point::new(4.0, 0.0);
        let estimate = cubic_estimate(Point::ZERO, first, second, end);

        assert_eq!(second_difference(Point::ZERO, first, second), 5.0);
        assert_eq!(second_difference(first, second, end), 5.0);
        assert_eq!(estimate, 240.0_f32.sqrt());
        assert_eq!(curve_pieces(estimate), 16);
    }

    // A curve always contributes a segment, with a fixed ceiling even on overflow.
    #[test]
    fn curve_pieces_caps_inf_and_nan() {
        assert_eq!(curve_pieces(f32::INFINITY), 256);
        assert_eq!(curve_pieces(f32::NAN), 256);
        assert_eq!(curve_pieces(0.0), 1);
        assert_eq!(curve_pieces(1.1), 2);
        assert_eq!(curve_pieces(257.0), 256);
    }

    // A finite second difference must not hide overflow in the other one.
    #[test]
    fn path_contains_keeps_a_curve_when_one_difference_overflows() {
        let start = Point::new(3.4e38, 0.0);
        let first = Point::new(2e38, 0.01);
        let second = Point::new(1e38, 0.005);
        let end = Point::ZERO;
        let path = Path::builder(start).cubic_to(first, second, end).build();

        assert!(path.contains(Point::new(1.55e38, 0.003)));
    }

    // Overflow on both sides of a subtraction can leave a NaN estimate for a real arch.
    #[test]
    fn path_contains_keeps_a_curve_with_a_non_finite_estimate() {
        let start = Point::new(2e38, -2e38);
        let first = Point::new(2e38, -3.4e38);
        let second = Point::new(3.4e38, -3.4e38);
        let end = Point::new(3.4e38, -2e38);
        let path = Path::builder(start)
            .cubic_to(first, second, end)
            .close()
            .build();

        assert!(cubic_estimate(start, first, second, end).is_nan());
        assert!(path.contains(Point::new(2.7e38, -2.5e38)));
    }

    // The builder records each figure in order. A segment after `close` starts again from the
    // closed figure's start, written out as a `MoveTo`, and `move_to` starts another figure.
    #[test]
    fn path_builder_records_figures() {
        let [a, b, c, d] = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
            Point::new(0.0, 10.0),
        ];

        let path = Path::builder(a)
            .line_to(b)
            .quad_to(c, d)
            .close()
            .line_to(c)
            .move_to(d)
            .cubic_to(a, b, c)
            .build();

        assert_eq!(
            path.elements(),
            [
                PathElement::MoveTo(a),
                PathElement::LineTo(b),
                PathElement::QuadTo(c, d),
                PathElement::Close,
                PathElement::MoveTo(a),
                PathElement::LineTo(c),
                PathElement::MoveTo(d),
                PathElement::CubicTo(a, b, c),
            ]
        );
    }

    // A curve's box reaches as far as the curve does, not as far as its control points.
    #[test]
    fn path_bounds_include_curve_extrema() {
        let quad = Path::builder(Point::new(0.0, 0.0))
            .quad_to(Point::new(5.0, 10.0), Point::new(10.0, 0.0))
            .build();
        let cubic = Path::builder(Point::new(0.0, 0.0))
            .cubic_to(
                Point::new(0.0, 10.0),
                Point::new(10.0, 10.0),
                Point::new(10.0, 0.0),
            )
            .build();
        let lines = Path::builder(Point::new(2.0, 3.0))
            .line_to(Point::new(-1.0, 5.0))
            .line_to(Point::new(4.0, -2.0))
            .close()
            .build();

        assert_eq!(quad.bounds(), Rect::new(0.0, 0.0, 10.0, 5.0));
        assert_eq!(cubic.bounds(), Rect::new(0.0, 0.0, 10.0, 7.5));
        assert_eq!(lines.bounds(), Rect::new(-1.0, -2.0, 5.0, 7.0));
    }

    // A cubic whose turning points are symmetric around zero, so the linear term of its derivative
    // vanishes, still reaches its turn.
    #[test]
    fn path_bounds_reach_a_turn_without_a_linear_term() {
        let cubic = Path::builder(Point::new(0.0, 0.0))
            .cubic_to(
                Point::new(1.0, 1.0),
                Point::new(2.0, 2.0),
                Point::new(3.0, 1.0),
            )
            .build();

        let bounds = cubic.bounds();

        assert!(
            (bounds.height - std::f32::consts::SQRT_2).abs() < 1e-5,
            "{bounds}"
        );
    }

    // A cubic that rises, dips and rises again turns twice; its box reaches the higher turn, which
    // sits above its end.
    #[test]
    fn path_bounds_reach_the_higher_of_two_turns() {
        let cubic = Path::builder(Point::new(0.0, 0.0))
            .cubic_to(
                Point::new(1.0, 4.0),
                Point::new(2.0, 1.0),
                Point::new(3.0, 2.0),
            )
            .build();

        let bounds = cubic.bounds();

        assert!((bounds.height - 2.151_741_2).abs() < 1e-5, "{bounds}");
    }

    // A quadratic arch raised to a cubic, as SVG and font tools write one, has the quadratic's box,
    // though its cubic term is only rounding noise.
    #[test]
    fn path_bounds_reach_a_nearly_quadratic_peak() {
        for (start, control, end) in [(4.33, 78.0, 3.53), (0.1, 61.7, 0.7), (12.0, -40.3, 11.2)] {
            let [start, control, end] = [
                Point::new(0.0, start),
                Point::new(50.0, control),
                Point::new(100.0, end),
            ];
            let raise = |from: Point| lerp(from, control, 2.0 / 3.0);
            let quad = Path::builder(start).quad_to(control, end).build();
            let cubic = Path::builder(start)
                .cubic_to(raise(start), raise(end), end)
                .build();

            let (expected, actual) = (quad.bounds(), cubic.bounds());

            assert!(
                (expected.height - actual.height).abs() < 1e-3,
                "{expected} vs {actual}"
            );
        }
    }

    // Curves keep their box when their coordinates are near the largest finite `f32`, where the
    // differences between them would overflow.
    #[test]
    fn path_bounds_hold_for_huge_coordinates() {
        let quad = Path::builder(Point::new(0.0, -f32::MAX))
            .quad_to(Point::new(1.0, f32::MAX), Point::new(2.0, -f32::MAX))
            .build();
        let [low, high] = [-0.5 * f32::MAX, 0.75 * f32::MAX];
        let cubic = Path::builder(Point::new(0.0, low))
            .cubic_to(
                Point::new(1.0, high),
                Point::new(2.0, high),
                Point::new(3.0, low),
            )
            .build();

        assert_eq!(quad.bounds(), Rect::new(0.0, -f32::MAX, 2.0, f32::MAX));
        assert_eq!(cubic.bounds().y, low);
        assert!(
            (cubic.bounds().height / f32::MAX - 0.9375).abs() < 1e-6,
            "{}",
            cubic.bounds()
        );
    }

    // A path that is only its start point has a box of no size at that point.
    #[test]
    fn path_with_only_a_start_has_point_bounds() {
        let path = Path::builder(Point::new(3.0, 4.0)).build();

        assert_eq!(path.bounds(), Rect::new(3.0, 4.0, 0.0, 0.0));
    }

    // A path fills by the even-odd rule unless the builder sets another.
    #[test]
    fn path_fill_rule_defaults_to_even_odd() {
        let builder = Path::builder(Point::ZERO).line_to(Point::new(1.0, 1.0));

        assert_eq!(builder.clone().build().fill_rule(), FillRule::EvenOdd);
        assert_eq!(
            builder.fill_rule(FillRule::NonZero).build().fill_rule(),
            FillRule::NonZero
        );
    }

    // A path is finite only if every point, control points included, is.
    #[test]
    fn path_is_finite_checks_every_point() {
        let path = |control: Point| {
            Path::builder(Point::ZERO)
                .quad_to(control, Point::new(1.0, 1.0))
                .build()
        };

        assert!(path(Point::new(0.5, 2.0)).is_finite());
        assert!(!path(Point::new(f32::NAN, 2.0)).is_finite());
        assert!(!path(Point::new(0.5, f32::NEG_INFINITY)).is_finite());
    }

    // A clone shares its elements rather than copying them.
    #[test]
    fn path_clones_share_elements() {
        let path = Path::builder(Point::ZERO)
            .line_to(Point::new(1.0, 1.0))
            .build();

        let copy = path.clone();

        assert!(std::ptr::eq(path.elements(), copy.elements()));
    }
}
