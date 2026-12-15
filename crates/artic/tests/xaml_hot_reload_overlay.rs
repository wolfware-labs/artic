// The debug overlay's subtree, accessibility announcement, drawing order and updates.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

use artic::controls::{Border, TextBlock};
use artic::core::tree::{NodeId, TreeKind};
use artic::element::{Application, ElementNodes, ElementTypes, Surface};
use artic::layout::geometry::Size;
use artic::layout::{LayoutManager, PixelGrid};
use artic::prelude::*;
use artic::render::{Brush, Color, Command, Compositor, SceneItem};
use artic::xaml::testing::{Overlay, Revision, overlay_text, show_overlay};
use artic_platform::AccessTree;

const LINES: &str = "app.xaml:2:3: error: unknown element\ncard.xaml:1:1: error: missing root";

fn layout_surface(tree: &mut UiTree, surface: NodeId, types: &ElementTypes) -> LayoutManager {
    let mut layout = LayoutManager::default();
    layout.run(
        tree,
        types,
        surface,
        Size::new(400.0, 160.0),
        PixelGrid {
            scale: 1.0,
            snap: false,
        },
        &mut artic_test::text::engine(),
    );
    layout
}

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

    let types = ElementTypes::from_link_time();
    let layout = layout_surface(&mut tree, surface, &types);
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
    overlay.sync(&mut tree, application, Some(Revision::new(1, 1)), || {
        LINES.to_owned()
    });
    let nodes: Vec<_> = tree.descendants(TreeKind::Visual, surface.id()).collect();

    overlay.sync(&mut tree, application, Some(Revision::new(1, 2)), || {
        "a later error".to_owned()
    });
    assert_eq!(
        overlay_text(&tree, surface.id()).as_deref(),
        Some("a later error")
    );
    overlay.sync(&mut tree, application, Some(Revision::new(1, 2)), || {
        "ignored".to_owned()
    });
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

// An idle drain skips calculating the diagnostic text after the same revision was applied.
#[test]
fn idle_sync_skips_the_text() {
    let mut tree = UiTree::new();
    let app = Application::new().build(&mut tree).id();
    let revision = Some(Revision::new(1, 1));
    let mut overlay = Overlay::default();
    let mut calls = 0;
    let mut text = || {
        calls += 1;
        String::new()
    };
    overlay.sync(&mut tree, app, revision, &mut text);
    overlay.sync(&mut tree, app, revision, text);
    assert_eq!(calls, 1);
}

// Updating text in place refreshes the alert's accessible name on the next frame.
#[test]
fn updating_text_refreshes_the_alert_name() {
    let mut tree = UiTree::new();
    let surface = Surface::new().build(&mut tree).id();
    let app = Application::new().surfaces([surface]).build(&mut tree).id();
    let mut overlay = Overlay::default();
    overlay.sync(&mut tree, app, Some(Revision::new(1, 1)), || {
        "first".to_owned()
    });
    let types = ElementTypes::from_link_time();
    let layout = layout_surface(&mut tree, surface, &types);
    let nodes = ElementNodes {
        types: &types,
        layout: &layout,
    };
    let mut access = AccessTree::new();
    access
        .update(&tree, surface, &nodes, &Default::default(), 1.0)
        .expect("full tree");
    let frame: Vec<_> = tree.descendants(TreeKind::Visual, surface).collect();
    for node in std::iter::once(surface).chain(frame) {
        tree.clear_dirty(node, tree.dirty(node));
    }

    overlay.sync(&mut tree, app, Some(Revision::new(1, 2)), || {
        "other".to_owned()
    });

    let delta = access
        .update(&tree, surface, &nodes, &Default::default(), 1.0)
        .expect("updated text");
    let (_, alert) = delta
        .nodes
        .iter()
        .find(|(_, node)| node.role() == accesskit::Role::Alert)
        .expect("updated alert");
    assert_eq!(alert.label(), Some("other"));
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
