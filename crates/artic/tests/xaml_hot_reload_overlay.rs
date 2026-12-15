// The debug overlay's subtree, accessibility announcement, drawing order and updates.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

use artic::controls::{Border, TextBlock};
use artic::core::tree::TreeKind;
use artic::element::{Application, ElementNodes, ElementTypes, Surface};
use artic::layout::geometry::Size;
use artic::layout::{LayoutManager, PixelGrid};
use artic::prelude::*;
use artic::render::{Brush, Color, Command, Compositor, SceneItem};
use artic::xaml::testing::{Overlay, overlay_text, show_overlay};
use artic_platform::AccessTree;

const LINES: &str = "app.xaml:2:3: error: unknown element\ncard.xaml:1:1: error: missing root";

// The alert announces its visible lines and draws above content with a positive z-index.
#[test]
fn alert_shows_its_text_above_the_content_without_taking_input() {
    let mut tree = UiTree::new();
    let color = Color::rgb(0, 100, 0);
    let content = Border::new().background(color).z_index(12).build(&mut tree);
    let surface = Surface::new().child(content).build(&mut tree).id();
    let root = show_overlay(&mut tree, surface, LINES);
    let keys = content.get(&tree);
    assert_eq!(
        tree.property(root, keys.identity.name.key())
            .unwrap()
            .get()
            .as_deref(),
        Some("artic-reload-overlay")
    );
    assert_eq!(
        tree.property(root, keys.appearance.z_index.key())
            .unwrap()
            .get(),
        i32::MAX
    );
    assert!(
        !tree
            .property(root, keys.interaction.focusable.key())
            .unwrap()
            .get()
    );
    assert!(
        !tree
            .property(root, keys.interaction.is_hit_test_visible.key())
            .unwrap()
            .get()
    );
    assert_eq!(overlay_text(&tree, surface).as_deref(), Some(LINES));
    let text = tree
        .descendants(TreeKind::Visual, root)
        .find_map(|id| tree.get_as::<TextBlock>(id))
        .expect("the alert contains text");
    assert_eq!(text.text.get(), LINES);

    let mut layout = LayoutManager::default();
    let types = ElementTypes::from_link_time();
    layout.run(
        &mut tree,
        &types,
        surface,
        Size::new(400.0, 160.0),
        PixelGrid {
            scale: 1.0,
            snap: false,
        },
        &mut artic_test::text::engine(),
    );
    let mut nodes = ElementNodes {
        types: &types,
        layout: &layout,
    };
    let update = AccessTree::new()
        .update(&tree, surface, &nodes, &Default::default(), 1.0)
        .expect("full tree");
    let accessible = accesskit_consumer::Tree::new(update, true);
    let alert = accessible
        .state()
        .root()
        .children()
        .find(|child| child.role() == accesskit::Role::Alert)
        .expect("an alert in the surface");
    assert_eq!(alert.label().as_deref(), Some(LINES));
    let scene = Compositor::default().compose(&mut tree, surface, &mut nodes);
    let fills: Vec<_> = scene
        .items()
        .iter()
        .filter_map(|item| match item {
            SceneItem::Fragment(fragment) => match fragment.commands().first() {
                Some(Command::Fill { brush, .. }) => Some(brush.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 2);
    assert_eq!(fills.first(), Some(&Brush::from(color)));
}

// A new revision updates the existing nodes; a repeated revision leaves their text alone.
#[test]
fn syncing_updates_text_in_place_once_per_revision() {
    let mut tree = UiTree::new();
    let surface = Surface::new().build(&mut tree);
    let application = Application::new().surfaces([surface]).build(&mut tree).id();
    let mut overlay = Overlay::default();
    overlay.sync(&mut tree, application, LINES, Some((1, 1)));
    let nodes: Vec<_> = tree.descendants(TreeKind::Visual, surface.id()).collect();

    overlay.sync(&mut tree, application, "a later error", Some((1, 2)));
    assert_eq!(
        overlay_text(&tree, surface.id()).as_deref(),
        Some("a later error")
    );
    overlay.sync(&mut tree, application, "ignored", Some((1, 2)));
    assert_eq!(
        overlay_text(&tree, surface.id()).as_deref(),
        Some("a later error")
    );
    assert_eq!(
        tree.descendants(TreeKind::Visual, surface.id())
            .collect::<Vec<_>>(),
        nodes
    );
}

// The alert is a runtime element that views cannot create by name or Rust path.
#[test]
fn overlay_is_absent_from_the_registry() {
    let registry = artic_registry::Registry::from_link_time().expect("a valid registry");
    let path = "artic::xaml::reload::service::overlay::DiagnosticsOverlay";
    assert!(registry.type_by_rust_path(path).is_none());
    assert!(
        !artic_registry::UI_TYPES
            .iter()
            .any(|ty| ty.name == "DiagnosticsOverlay")
    );
}
