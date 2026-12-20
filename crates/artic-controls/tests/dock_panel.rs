use artic_controls::{Dock, DockPanel};
use artic_core::property::PropertyVisitor;
use artic_core::tree::{NodeId, UiTree};
use artic_core::{Object, RustExpr, ToRust};
use artic_element::{AccessCx, ElementTypes, Visibility};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, Layoutable, MeasureCx};
use artic_registry::{AttachedTarget, UiType};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless, Invariants, strategy};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use std::cell::Cell;

const WINDOW: Size = Size::new(400.0, 200.0);

// A child with no explicit edge docks to the left.
#[test]
fn unset_dock_is_left() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(10.0, 20.0));
    layout.parent("panel", DockPanel::default(), &[child]);

    assert_eq!(DockPanel::dock(layout.tree(), child), Dock::Left);
}

// Only the four edge names are valid, in any ASCII case.
#[test]
fn dock_parses_ignoring_case() {
    assert_eq!("top".parse(), Ok(Dock::Top));
    assert_eq!("RIGHT".parse(), Ok(Dock::Right));
    let error = "Fill".parse::<Dock>().expect_err("no fill edge");
    assert!(error.to_string().contains("Left, Top, Right, Bottom"));
}

// Generated code reaches the variant through the crate root.
#[test]
fn dock_writes_its_variant_path() {
    let mut out = RustExpr::new();
    Dock::Bottom.to_rust(&mut out);

    assert_eq!(out.as_str(), "::artic_controls::Dock::Bottom");
}

// The last child fills unless the panel says otherwise.
#[test]
fn last_child_fill_is_on_by_default() {
    assert!(DockPanel::default().last_child_fill.get());
}

// Only a child of the panel can use its attached edge in a view.
#[test]
fn dock_is_attached_to_children() {
    let dock = DockPanel::TYPE_INFO
        .attached_property("Dock")
        .expect("Dock");

    assert_eq!(dock.target, AttachedTarget::ChildrenOfOwner);
}

// The panel groups its children without a label.
#[test]
fn dock_panel_accesskit_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(DockPanel::default()));
    let types = ElementTypes::from_link_time();
    let element = types
        .element(tree.get(node).expect("a panel"))
        .expect("an element");
    let access = element.accessibility(&AccessCx::new(&tree, node, WINDOW));

    assert_eq!(access.role(), accesskit::Role::GenericContainer);
    assert_eq!(access.label(), None);
}

// The panel draws its background once.
#[test]
fn dock_panel_draws_its_background() {
    let mut layout = Headless::new();
    let panel = DockPanel::default();
    let color = Color::rgb(12, 34, 56);
    panel.panel.background.set(Some(color.into()));
    let root = layout.add("panel", panel);

    layout.run(root, WINDOW, 1.0);

    assert!(matches!(layout.record(root).as_slice(),
        [Command::Fill { brush, .. }] if *brush == color.into()
    ));
}

/// Builds a panel whose last child docks to its edge like the others.
fn panel_without_fill() -> DockPanel {
    let panel = DockPanel::default();
    panel.last_child_fill.set(false);
    panel
}

/// Adds a fixed-size child and sets its dock edge.
fn docked(layout: &mut Headless, label: &str, edge: Dock, width: f32, height: f32) -> NodeId {
    let child = layout.add(label, Fixed::new(width, height));
    DockPanel::set_dock(layout.tree(), child, edge);
    child
}

// Each strip spans its edge of the space left by the earlier strips.
#[test]
fn each_edge_takes_a_strip() {
    let mut layout = Headless::new();
    let left = docked(&mut layout, "left", Dock::Left, 40.0, 5.0);
    let top = docked(&mut layout, "top", Dock::Top, 6.0, 30.0);
    let right = docked(&mut layout, "right", Dock::Right, 20.0, 7.0);
    let bottom = docked(&mut layout, "bottom", Dock::Bottom, 8.0, 10.0);
    let root = layout.parent("panel", panel_without_fill(), &[left, top, right, bottom]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(left, Rect::new(0.0, 0.0, 40.0, 200.0));
    layout.assert_rect(top, Rect::new(40.0, 0.0, 360.0, 30.0));
    layout.assert_rect(right, Rect::new(380.0, 30.0, 20.0, 170.0));
    layout.assert_rect(bottom, Rect::new(40.0, 190.0, 340.0, 10.0));
}

// The earlier of the sidebar and the status bar gets the corner they meet at.
#[test]
fn docking_order_decides_who_spans() {
    for sidebar_first in [false, true] {
        let mut layout = Headless::new();
        let toolbar = docked(&mut layout, "toolbar", Dock::Top, 50.0, 30.0);
        let status = docked(&mut layout, "status", Dock::Bottom, 20.0, 10.0);
        let sidebar = docked(&mut layout, "sidebar", Dock::Left, 40.0, 60.0);
        let content = layout.add("content", Fixed::new(20.0, 50.0));
        let children = if sidebar_first {
            [toolbar, sidebar, status, content]
        } else {
            [toolbar, status, sidebar, content]
        };
        let root = layout.parent("panel", DockPanel::default(), &children);

        layout.run(root, WINDOW, 1.0);

        layout.assert_rect(toolbar, Rect::new(0.0, 0.0, 400.0, 30.0));
        layout.assert_rect(content, Rect::new(40.0, 30.0, 360.0, 160.0));
        if sidebar_first {
            layout.assert_rect(sidebar, Rect::new(0.0, 30.0, 40.0, 170.0));
            layout.assert_rect(status, Rect::new(40.0, 190.0, 360.0, 10.0));
        } else {
            layout.assert_rect(sidebar, Rect::new(0.0, 30.0, 40.0, 160.0));
            layout.assert_rect(status, Rect::new(0.0, 190.0, 400.0, 10.0));
        }
    }
}

// Fill ignores even an explicit edge.
#[test]
fn last_child_fills_the_rest() {
    let mut layout = Headless::new();
    let right = docked(&mut layout, "right", Dock::Right, 35.0, 10.0);
    let last = docked(&mut layout, "last", Dock::Bottom, 30.0, 5.0);
    let root = layout.parent("panel", DockPanel::default(), &[right, last]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(last, Rect::new(0.0, 0.0, 365.0, 200.0));
}

// Turning off fill leaves unused space even with a single child.
#[test]
fn last_child_fill_off_docks_the_last_child() {
    let mut layout = Headless::new();
    let last = docked(&mut layout, "last", Dock::Bottom, 30.0, 5.0);
    let root = layout.parent("panel", panel_without_fill(), &[last]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(last, Rect::new(0.0, 195.0, 400.0, 5.0));
}

// Strips stop at the far edge, even if the first child alone asks for more than the window.
#[test]
fn used_up_space_gives_zero_strips() {
    let mut layout = Headless::new();
    let wide = docked(&mut layout, "wide", Dock::Left, 500.0, 20.0);
    let next = docked(&mut layout, "next", Dock::Right, 30.0, 40.0);
    let tall = docked(&mut layout, "tall", Dock::Top, 10.0, 300.0);
    let fill = layout.add("fill", Fixed::new(10.0, 10.0));
    let root = layout.parent("panel", DockPanel::default(), &[wide, next, tall, fill]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(wide, Rect::from_size(WINDOW));
    layout.assert_rect(next, Rect::new(400.0, 0.0, 0.0, 200.0));
    layout.assert_rect(tall, Rect::new(400.0, 0.0, 0.0, 200.0));
    layout.assert_rect(fill, Rect::new(400.0, 200.0, 0.0, 0.0));
}

// A collapsed child at the end leaves the preceding child to fill.
#[test]
fn collapsed_last_child() {
    let mut layout = Headless::new();
    let top = docked(&mut layout, "top", Dock::Top, 90.0, 25.0);
    let fill = docked(&mut layout, "fill", Dock::Left, 40.0, 30.0);
    let hidden = DockPanel::default();
    hidden.appearance.visibility.set(Visibility::Collapsed);
    let last = layout.add("hidden", hidden);
    let root = layout.parent("panel", DockPanel::default(), &[top, fill, last]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(fill, Rect::new(0.0, 25.0, 400.0, 175.0));
    assert!(layout.manager().rect(last).is_none());
}

// A strip's cross size counts all the perpendicular strips that came before it.
#[test]
fn desired_interleaves_horizontal_and_vertical_docks() {
    for (left_size, top_size, expected) in [
        ((40.0, 100.0), (200.0, 30.0), Size::new(240.0, 100.0)),
        ((40.0, 10.0), (20.0, 30.0), Size::new(60.0, 30.0)),
    ] {
        let mut layout = Headless::new();
        let left = docked(&mut layout, "left", Dock::Left, left_size.0, left_size.1);
        let top = docked(&mut layout, "top", Dock::Top, top_size.0, top_size.1);
        let root = layout.parent("panel", DockPanel::default(), &[left, top]);

        layout.run(root, WINDOW, 1.0);

        layout.assert_desired(root, expected);
    }
}

/// Records its measure constraint and asks for its own size.
#[derive(Debug)]
struct Probe {
    size: Size,
    offered: Cell<Option<Size>>,
}

impl Object for Probe {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

artic_test::layout_element!(Probe);

impl Layoutable for Probe {
    fn measure(&self, _cx: &mut MeasureCx<'_>, available: Size) -> Size {
        self.offered.set(Some(available));
        self.size
    }

    fn arrange(&self, _cx: &mut ArrangeCx<'_>, _rect: Rect) {}
}

/// Checks the size offered to each of the three children and the panel's desired size.
fn check_offers(available: Size, second: Size, third: Size) {
    let mut layout = Headless::new();
    let children = [
        ("left", Dock::Left, Size::new(40.0, 100.0)),
        ("bottom", Dock::Bottom, Size::new(200.0, 30.0)),
        ("right", Dock::Right, Size::new(80.0, 75.0)),
    ]
    .map(|(label, edge, size)| {
        let child = layout.add(
            label,
            Probe {
                size,
                offered: Cell::new(None),
            },
        );
        DockPanel::set_dock(layout.tree(), child, edge);
        child
    });
    let root = layout.parent("panel", DockPanel::default(), &children);

    layout.run(root, available, 1.0);

    for (child, expected) in children.into_iter().zip([available, second, third]) {
        let probe = layout.tree().get_as::<Probe>(child).expect("probe");
        assert_eq!(probe.offered.get(), Some(expected));
    }
    layout.assert_desired(root, Size::new(240.0, 105.0));
}

// A child sees the space the previous strips left, down to zero on each axis.
#[test]
fn children_are_offered_the_space_left() {
    check_offers(WINDOW, Size::new(360.0, 200.0), Size::new(360.0, 170.0));
    check_offers(Size::new(20.0, 10.0), Size::new(0.0, 10.0), Size::ZERO);
}

// Taking a finite strip leaves each unbounded axis unbounded.
#[test]
fn infinite_constraints_stay_infinite_on_their_axis() {
    let inf = f32::INFINITY;
    check_offers(
        Size::new(inf, 200.0),
        Size::new(inf, 200.0),
        Size::new(inf, 170.0),
    );
    check_offers(
        Size::new(400.0, inf),
        Size::new(360.0, inf),
        Size::new(360.0, inf),
    );
    check_offers(Size::INFINITY, Size::INFINITY, Size::INFINITY);
}

// Finite requests saturate even when adding the next strip would overflow.
#[test]
fn huge_strips_keep_the_desired_size_finite() {
    let mut layout = Headless::new();
    let children = [Dock::Left, Dock::Top, Dock::Right, Dock::Bottom]
        .map(|edge| docked(&mut layout, "huge", edge, f32::MAX, f32::MAX));
    let root = layout.parent("panel", DockPanel::default(), &children);

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(f32::MAX, f32::MAX));
}

// An empty panel asks for nothing.
#[test]
fn empty_dock_panel_is_zero() {
    let mut layout = Headless::new();
    let root = layout.add("panel", DockPanel::default());

    layout.run(root, Size::INFINITY, 1.0);

    layout.assert_desired(root, Size::ZERO);
}

// The last child's own request counts even when it fills during arrange.
#[test]
fn last_child_fill_does_not_change_desired() {
    for (a, b, expected) in [
        (Dock::Right, Dock::Left, Size::new(100.0, 30.0)),
        (Dock::Bottom, Dock::Top, Size::new(80.0, 40.0)),
    ] {
        for panel in [DockPanel::default(), panel_without_fill()] {
            let mut layout = Headless::new();
            let first = docked(&mut layout, "first", a, 80.0, 30.0);
            let last = docked(&mut layout, "last", b, 20.0, 10.0);
            let root = layout.parent("panel", panel, &[first, last]);

            layout.run(root, WINDOW, 1.0);

            layout.assert_desired(root, expected);
        }
    }
}

proptest! {
    // Every child stays inside its panel for any order of strips and either fill mode.
    #[test]
    fn dock_invariants_hold(
        strips in proptest::collection::vec((
            prop::sample::select(vec![Dock::Left, Dock::Top, Dock::Right, Dock::Bottom]),
            0.0..250.0f32,
            0.0..250.0f32,
        ), 0..12),
        fill in any::<bool>(),
        available in strategy::available(),
        scale in strategy::scale(),
    ) {
        let mut layout = Headless::new();
        let children: Vec<_> = strips.into_iter().enumerate()
            .map(|(i, (edge, w, h))| docked(&mut layout, &format!("child {i}"), edge, w, h))
            .collect();
        let panel = DockPanel::default();
        panel.last_child_fill.set(fill);
        let root = layout.parent("panel", panel, &children);

        Invariants::default().contained().assert(&mut layout, root, available, scale);
    }
}

// A new edge moves the child even though its desired size stays the same.
#[test]
fn changed_dock_moves_child() {
    let mut layout = Headless::new();
    let child = docked(&mut layout, "child", Dock::Left, 30.0, 10.0);
    let fill = layout.add("fill", Fixed::new(40.0, 50.0));
    let root = layout.parent("panel", DockPanel::default(), &[child, fill]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::new(0.0, 0.0, 30.0, 200.0));
    layout.assert_rect(fill, Rect::new(30.0, 0.0, 370.0, 200.0));

    DockPanel::set_dock(layout.tree(), child, Dock::Top);
    let stats = layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(0.0, 0.0, 400.0, 10.0));
    layout.assert_rect(fill, Rect::new(0.0, 10.0, 400.0, 190.0));
    layout.assert_desired(root, Size::new(40.0, 60.0));
    assert_eq!(stats.measured, 2);
}

// Turning off fill remeasures the panel and leaves its child's measure cached.
#[test]
fn changed_last_child_fill_rearranges() {
    let mut layout = Headless::new();
    let child = docked(&mut layout, "child", Dock::Right, 30.0, 10.0);
    let root = layout.parent("panel", DockPanel::default(), &[child]);
    layout.run(root, WINDOW, 1.0);
    layout.assert_rect(child, Rect::from_size(WINDOW));

    let panel = layout.tree().get_as::<DockPanel>(root).expect("panel");
    panel.last_child_fill.set(false);
    let stats = layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(370.0, 0.0, 30.0, 200.0));
    assert_eq!(stats.measured, 1);
}
