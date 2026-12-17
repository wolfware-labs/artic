use artic_controls::{Dock, DockPanel};
use artic_core::tree::{NodeId, UiTree};
use artic_core::{RustExpr, ToRust};
use artic_element::{AccessCx, ElementTypes, Visibility};
use artic_layout::geometry::{Rect, Size};
use artic_registry::{AttachedTarget, UiType};
use artic_render::{Color, Command};
use artic_test::layout::{Fixed, Headless};
use pretty_assertions::assert_eq;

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

fn panel_without_fill() -> DockPanel {
    let panel = DockPanel::default();
    panel.last_child_fill.set(false);
    panel
}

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
