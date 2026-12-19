use artic_layout::geometry::{Path, Point, Rect, RoundedRect};

/// What a fill, a stroke or a clip covers.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A rectangle.
    Rect(Rect),
    /// A rectangle with rounded corners.
    RoundedRect(RoundedRect),
    /// Any outline of lines and curves.
    Path(Path),
}

impl Shape {
    /// The box a brush's relative points and radii resolve against: the rectangle, or the path's
    /// exact [bounds](Path::bounds).
    #[must_use]
    pub fn bounds(&self) -> Rect {
        match self {
            Shape::Rect(rect) => *rect,
            Shape::RoundedRect(rounded) => rounded.rect,
            Shape::Path(path) => path.bounds(),
        }
    }

    /// Whether a fill or clip covers the point. A shape that isn't [drawable](Self::drawable)
    /// covers nothing.
    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        self.drawable().is_some_and(|shape| match shape {
            Shape::Rect(rect) => rect.contains(point),
            Shape::RoundedRect(rounded) => rounded.contains(point),
            Shape::Path(path) => path.contains(point),
        })
    }

    /// The shape as it's drawn, or `None` when it draws nothing: it has a NaN or infinite
    /// coordinate, or it's a rectangle with a negative width or height. A rounded rectangle's radii
    /// are [fitted](RoundedRect::fitted).
    #[must_use]
    pub fn drawable(&self) -> Option<Shape> {
        match self {
            Shape::Rect(rect) => drawable_rect(*rect).map(Shape::Rect),
            Shape::RoundedRect(rounded) => {
                drawable_rect(rounded.rect).map(|_| Shape::RoundedRect(rounded.fitted()))
            }
            Shape::Path(path) => path.is_finite().then(|| Shape::Path(path.clone())),
        }
    }
}

impl From<Rect> for Shape {
    fn from(rect: Rect) -> Shape {
        Shape::Rect(rect)
    }
}

impl From<RoundedRect> for Shape {
    fn from(rounded: RoundedRect) -> Shape {
        Shape::RoundedRect(rounded)
    }
}

impl From<Path> for Shape {
    fn from(path: Path) -> Shape {
        Shape::Path(path)
    }
}

fn drawable_rect(rect: Rect) -> Option<Rect> {
    let Rect {
        x,
        y,
        width,
        height,
    } = rect;
    let finite = [x, y, width, height].iter().all(|value| value.is_finite());
    (finite && width >= 0.0 && height >= 0.0).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_layout::geometry::CornerRadius;
    use pretty_assertions::assert_eq;

    // A rectangle is its own box, a rounded one its rectangle's, and a path its exact bounds.
    #[test]
    fn shape_bounds_cover_each_variant() {
        let rect = Rect::new(1.0, 2.0, 3.0, 4.0);
        let arch = Path::builder(Point::new(0.0, 0.0))
            .quad_to(Point::new(5.0, 10.0), Point::new(10.0, 0.0))
            .build();

        assert_eq!(Shape::from(rect).bounds(), rect);
        assert_eq!(
            Shape::from(RoundedRect::new(rect, CornerRadius::uniform(1.0))).bounds(),
            rect
        );
        assert_eq!(Shape::from(arch).bounds(), Rect::new(0.0, 0.0, 10.0, 5.0));
    }

    /// Shapes with invalid coordinates or negative extents.
    fn undrawable_shapes() -> [Shape; 6] {
        let rounded = |rect| Shape::from(RoundedRect::new(rect, CornerRadius::ZERO));
        let broken_path = Path::builder(Point::ZERO)
            .line_to(Point::new(f32::NAN, 1.0))
            .build();

        [
            Shape::from(Rect::new(f32::NAN, 0.0, 1.0, 1.0)),
            Shape::from(Rect::new(0.0, 0.0, f32::INFINITY, 1.0)),
            Shape::from(Rect::new(0.0, 0.0, -1.0, 1.0)),
            rounded(Rect::new(0.0, f32::NEG_INFINITY, 1.0, 1.0)),
            rounded(Rect::new(0.0, 0.0, 1.0, -1.0)),
            Shape::from(broken_path),
        ]
    }

    // Even a point inside the finite part of an invalid shape misses.
    #[test]
    fn shape_contains_nothing_when_not_drawable() {
        for shape in undrawable_shapes() {
            assert!(!shape.contains(Point::new(0.5, 0.5)), "{shape:?}");
        }
    }

    // Rectangles, arcs and paths each use their own outline inside the same box.
    #[test]
    fn shape_contains_follows_each_variant() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let rounded = RoundedRect::new(rect, CornerRadius::uniform(5.0));
        let triangle = Path::builder(Point::ZERO)
            .line_to(Point::new(10.0, 0.0))
            .line_to(Point::new(0.0, 10.0))
            .build();

        for (shape, corner, lower) in [
            (Shape::from(rect), true, true),
            (Shape::from(rounded), false, true),
            (Shape::from(triangle), true, false),
        ] {
            assert!(shape.contains(Point::new(4.0, 4.0)), "{shape:?}");
            assert_eq!(shape.contains(Point::new(0.5, 0.5)), corner, "{shape:?}");
            assert_eq!(shape.contains(Point::new(6.0, 6.0)), lower, "{shape:?}");
            assert!(!shape.contains(Point::new(12.0, 5.0)), "{shape:?}");
        }
    }

    // Undrawable shapes are rejected and drawable rounded rectangles have their radii fitted.
    #[test]
    fn shape_drawable_follows_the_rules() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);

        for shape in undrawable_shapes() {
            assert_eq!(shape.drawable(), None, "{shape:?}");
        }
        assert_eq!(Shape::from(rect).drawable(), Some(Shape::from(rect)));
        assert_eq!(
            Shape::from(RoundedRect::new(rect, CornerRadius::uniform(10.0))).drawable(),
            Some(Shape::from(RoundedRect::new(
                rect,
                CornerRadius::uniform(5.0)
            )))
        );
    }
}
