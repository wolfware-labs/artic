// The debug overlay's subtree, accessibility announcement, drawing order and updates.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

use artic::controls::{Border, TextBlock};
use artic::core::tree::{NodeId, TreeKind};
use artic::element::{Application, Child, ElementNodes, ElementTypes, Surface};
use artic::layout::geometry::{Point, Size};
use artic::layout::{LayoutManager, PixelGrid};
use artic::prelude::*;
use artic::render::{Brush, Color, Command, Compositor, SceneItem};
use artic::xaml::testing::{Overlay, Revision, overlay_text, show_overlay};
use artic_platform::AccessTree;

const LINES: &str = "app.xaml:2:3: error: unknown element\ncard.xaml:1:1: error: missing root";

/// Lays out the surface at the test window's size and returns its layout manager.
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

// A point inside the alert reaches the content unless the alert accepts pointer input.
#[test]
fn hit_test_passes_through_the_alert_to_the_content() {
    let mut tree = UiTree::new();
    let content = Border::new()
        .background(Color::rgb(0, 100, 0))
        .build(&mut tree);
    let surface = Surface::new().child(content).build(&mut tree).id();
    let root = show_overlay(&mut tree, surface, LINES);
    let types = ElementTypes::from_link_time();
    let layout = layout_surface(&mut tree, surface, &types);
    let nodes = ElementNodes {
        types: &types,
        layout: &layout,
    };
    let point = Point::new(12.0, 12.0);
    let hit = || nodes.hit_test(&tree, surface, point).unwrap().node;

    assert_eq!(hit(), content.id());

    let key = content.get(&tree).interaction.is_hit_test_visible.key();
    tree.property(root, key).unwrap().set(true);
    assert!(tree.subtree(root).contains(&hit()));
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

/// A window with a surface and a diagnostic overlay for testing changes to the tree.
struct Window {
    tree: UiTree,
    overlay: Overlay,
    app: NodeId,
    surface: NodeId,
}

impl Window {
    /// Builds a window with a visible alert.
    fn showing_alert() -> Self {
        let mut tree = UiTree::new();
        let surface = Surface::new().build(&mut tree).id();
        let app = Application::new().surfaces([surface]).build(&mut tree).id();
        let mut window = Self {
            tree,
            overlay: Overlay::default(),
            app,
            surface,
        };
        window.sync(1, "first");
        window
    }

    /// Updates the overlay with the given version and text.
    fn sync(&mut self, version: u64, text: &str) {
        self.overlay.sync(
            &mut self.tree,
            self.app,
            Some(Revision::new(1, version)),
            || text.to_owned(),
        );
    }

    /// Returns the root of the alert on the surface.
    fn root(&self) -> NodeId {
        self.tree
            .children(TreeKind::Visual, self.surface)
            .next()
            .expect("an alert")
    }
}

// Detaching a logical surface frees the alert even while the surface is still allocated.
#[test]
fn detached_surface_loses_its_alert() {
    let mut window = Window::showing_alert();
    let root = window.root();
    window.tree.detach(TreeKind::Logical, window.surface);
    window.sync(2, "second");
    assert!(!window.tree.contains(root));
    assert!(window.tree.contains(window.surface));
}

// Moving an alert beneath another node replaces it on the surface and frees the moved root.
#[test]
fn moved_alert_is_replaced_on_its_surface() {
    let mut window = Window::showing_alert();
    let root = window.root();
    let other = Border::new().build(&mut window.tree).id();
    window.tree.add_child(TreeKind::Visual, other, root);
    window.sync(2, "second");
    assert!(!window.tree.contains(root));
    assert_ne!(window.root(), root);
    assert_eq!(
        overlay_text(&window.tree, window.surface).as_deref(),
        Some("second")
    );
}

// A cleared failure frees the previous alert on a surface that still belongs to the app.
#[test]
fn clearing_the_text_frees_the_alert() {
    let mut window = Window::showing_alert();
    let root = window.root();
    window.sync(2, "");
    assert!(!window.tree.contains(root));
    assert!(overlay_text(&window.tree, window.surface).is_none());
}

// Removing the alert outside the hook lets the next drain make a new one.
#[test]
fn freed_alert_is_replaced_once() {
    let mut window = Window::showing_alert();
    let root = window.root();
    window.tree.free(root);
    window.sync(2, "second");
    assert_ne!(window.root(), root);
    assert_eq!(
        overlay_text(&window.tree, window.surface).as_deref(),
        Some("second")
    );
}

// An alert whose content was removed gets a complete replacement.
#[test]
fn alert_without_its_text_is_rebuilt() {
    let mut window = Window::showing_alert();
    let root = window.root();
    let border = Child::get(&window.tree, root).expect("the alert's content");
    window.tree.free(border);
    window.sync(2, "second");
    assert!(!window.tree.contains(root));
    assert_eq!(
        overlay_text(&window.tree, window.surface).as_deref(),
        Some("second")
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
