use artic_controls::{Dock, DockPanel};
use artic_core::tree::UiTree;
use artic_core::{RustExpr, ToRust};
use artic_element::{AccessCx, ElementTypes};
use artic_layout::geometry::Size;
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
