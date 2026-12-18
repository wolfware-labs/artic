use crate::Panel;
use crate::axis::Axis;
use artic_core::property::Property;
use artic_element::{Children, ElementImpl, RenderCx};
use artic_layout::finite;
use artic_layout::geometry::Size;
use artic_layout::{ArrangeCx, MeasureCx, Orientation};
use artic_macros::element;
use artic_render::SceneBuilder;

/// Places children in rows or columns. A child that doesn't fit starts a new line.
/// Each line is as thick as its largest slot. An oversized child gets a line of its own.
/// Arrange lets a line overrun by at most one device pixel to account for snapped edges.
/// A fixed item size sets both the offer and the slot on that axis, even at zero.
/// A negative or nonfinite value acts like an unset size and lets each child size its slot.
#[element]
#[derive(Debug)]
pub struct WrapPanel {
    /// The background.
    #[ui(flatten)]
    pub panel: Panel,
    /// The children, in order.
    #[ui(content)]
    pub children: Children,
    /// The direction children flow within a line. Horizontal by default.
    #[ui(affects = layout, default = Orientation::Horizontal)]
    pub orientation: Property<Orientation>,
    /// The width of each slot. Unset by default.
    #[ui(affects = layout)]
    pub item_width: Property<Option<f32>>,
    /// The height of each slot. Unset by default.
    #[ui(affects = layout)]
    pub item_height: Property<Option<f32>>,
}

impl WrapPanel {
    /// Applies the fixed item dimensions to an offer or a child's desired size.
    fn item(&self) -> impl Fn(Size) -> Size {
        let width = self.item_width.get().and_then(finite::length);
        let height = self.item_height.get().and_then(finite::length);
        move |size| Size::new(width.unwrap_or(size.width), height.unwrap_or(size.height))
    }
}

/// A row or column spanning slots in `start..end`.
struct Line {
    start: usize,
    end: usize,
    along: f32,
    across: f32,
}

/// Groups consecutive slots into lines, allowing `slack` beyond the available extent.
fn lines(
    slots: impl Iterator<Item = (f32, f32)>,
    extent: f32,
    slack: f32,
) -> impl Iterator<Item = Line> {
    let limit = finite::add(extent, slack);
    let mut slots = slots.enumerate().peekable();
    std::iter::from_fn(move || {
        let (start, (along, across)) = slots.next()?;
        let mut line = Line {
            start,
            end: start + 1,
            along,
            across,
        };
        while let Some(&(_, (along, across))) = slots.peek() {
            let length = finite::add(line.along, along);
            if length > limit {
                break;
            }
            slots.next();
            line.end += 1;
            line.along = length;
            line.across = line.across.max(across);
        }
        Some(line)
    })
}

impl ElementImpl for WrapPanel {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let axis = Axis(self.orientation.get());
        let (extent, _) = axis.split(available);
        let item = self.item();
        let offer = item(available);
        let slots = cx
            .children()
            .map(|child| axis.split(item(cx.measure(child, offer))));
        let mut widest = 0.0_f32;
        let mut thickness = 0.0;
        for line in lines(slots, extent, 0.0) {
            widest = widest.max(line.along);
            thickness = finite::add(thickness, line.across);
        }
        axis.join(widest, thickness)
    }

    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        let axis = Axis(self.orientation.get());
        let (extent, _) = axis.split(size);
        let item = self.item();
        let children: Vec<_> = cx
            .children()
            .map(|child| (child, axis.split(item(cx.desired(child)))))
            .collect();
        let slots = children.iter().map(|&(_, slot)| slot);
        let slack = finite::usable(1.0 / cx.scale());
        let mut across = 0.0;
        for line in lines(slots, extent, slack) {
            let mut along = 0.0;
            for &(child, (length, _)) in &children[line.start..line.end] {
                cx.arrange(child, axis.rect(along, across, length, line.across));
                along = finite::add(along, length);
            }
            across = finite::add(across, line.across);
        }
    }

    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
