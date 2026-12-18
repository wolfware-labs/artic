use artic_layout::Orientation;
use artic_layout::geometry::{Rect, Size};

/// Maps lengths and positions along and across a panel to its local coordinates.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Axis(pub(crate) Orientation);

impl Axis {
    /// The lengths along and across the panel, in that order.
    pub(crate) fn split(self, size: Size) -> (f32, f32) {
        match self.0 {
            Orientation::Vertical => (size.height, size.width),
            Orientation::Horizontal => (size.width, size.height),
        }
    }

    /// The size in local coordinates for lengths along and across the panel.
    pub(crate) fn join(self, along: f32, across: f32) -> Size {
        match self.0 {
            Orientation::Vertical => Size::new(across, along),
            Orientation::Horizontal => Size::new(along, across),
        }
    }

    /// The rectangle in local coordinates for a slot's offsets and lengths.
    pub(crate) fn rect(self, along_start: f32, across_start: f32, along: f32, across: f32) -> Rect {
        match self.0 {
            Orientation::Vertical => Rect::new(across_start, along_start, across, along),
            Orientation::Horizontal => Rect::new(along_start, across_start, along, across),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Axis;
    use artic_layout::Orientation;
    use artic_layout::geometry::Rect;

    // A new row starts below the previous one.
    #[test]
    fn horizontal_rect_starts_across_at_y() {
        assert_eq!(
            Axis(Orientation::Horizontal).rect(12.0, 23.0, 34.0, 45.0),
            Rect::new(12.0, 23.0, 34.0, 45.0)
        );
    }

    // A new column starts to the right of the previous one.
    #[test]
    fn vertical_rect_starts_across_at_x() {
        assert_eq!(
            Axis(Orientation::Vertical).rect(12.0, 23.0, 34.0, 45.0),
            Rect::new(23.0, 12.0, 45.0, 34.0)
        );
    }
}
