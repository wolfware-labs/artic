//! The alert shown over each window while a hot-reloaded file has problems.

use crate::__private::accesskit;
use crate::controls::{Border, TextBlock};
use crate::core::property::Affects;
use crate::core::tree::{NodeId, NodeMap, TreeKind, UiTree};
use crate::element::{AccessCx, Child, ElementImpl, Surface};
use crate::layout::geometry::Thickness;
use crate::layout::text::TextWrapping;
use crate::layout::{HorizontalAlignment, VerticalAlignment};
use crate::prelude::*;
use crate::render::Color;

#[crate::element]
#[ui(crate = "crate", unregistered)]
#[derive(Debug)]
struct DiagnosticsOverlay {
    #[ui(content)]
    child: Child,
}

impl ElementImpl for DiagnosticsOverlay {
    fn accessibility(&self, cx: &AccessCx<'_>, node: &mut accesskit::Node) {
        node.set_role(accesskit::Role::Alert);
        if let Some(block) = text_block(cx.tree(), cx.node()) {
            node.set_label(block.text.get());
        }
    }
}

/// Identifies the version of the diagnostic text from one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    source: u64,
    version: u64,
}

impl Revision {
    /// Identifies a version within its source.
    #[must_use]
    pub const fn new(source: u64, version: u64) -> Self {
        Self { source, version }
    }
}

/// The window overlays owned by one runner's hook.
#[derive(Debug, Default)]
pub struct Overlay {
    roots: NodeMap<NodeId>,
    revision: Option<Revision>,
    generation: Option<u64>,
}

impl Overlay {
    /// Brings the application's surfaces up to date with the text for this revision.
    /// Calls `text` on the first sync and when the revision or the tree's structure generation
    /// changes.
    pub fn sync(
        &mut self,
        tree: &mut UiTree,
        application: NodeId,
        revision: Option<Revision>,
        text: impl FnOnce() -> String,
    ) {
        if self.revision == revision && self.generation == Some(tree.structure_generation()) {
            return;
        }
        let lines = text();
        self.roots.retain(|surface, root| {
            let ours = tree.get_as::<DiagnosticsOverlay>(*root).is_some();
            let keep = ours
                && !lines.is_empty()
                && tree.parent(TreeKind::Logical, surface) == Some(application)
                && tree.parent(TreeKind::Visual, *root) == Some(surface)
                && text_block(tree, *root).is_some();
            if ours && !keep {
                tree.free(*root);
            }
            keep
        });
        if !lines.is_empty() {
            let surfaces: Vec<_> = tree
                .children(TreeKind::Logical, application)
                .filter(|id| tree.get_as::<Surface>(*id).is_some())
                .collect();
            for surface in surfaces {
                if let Some(&root) = self.roots.get(surface) {
                    let block = text_block(tree, root).expect("a retained alert has text");
                    if block.text.with(|old| old != &lines) {
                        block.text.set(lines.clone());
                        tree.mark_dirty(root, Affects::RENDER);
                    }
                } else {
                    self.roots
                        .insert(surface, show_overlay(tree, surface, &lines));
                }
            }
        }
        self.revision = revision;
        self.generation = Some(tree.structure_generation());
    }
}

/// Adds an alert above this surface's content and returns its root.
pub fn show_overlay(tree: &mut UiTree, surface: NodeId, lines: &str) -> NodeId {
    let text = TextBlock::new()
        .text(lines)
        .font_size(14.0)
        .foreground(Color::rgb(255, 255, 255))
        .text_wrapping(TextWrapping::Wrap)
        .build(tree);
    let border = Border::new()
        .padding(Thickness::uniform(8.0))
        .background(Color::rgb(96, 0, 0))
        .child(text)
        .build(tree);
    let root = DiagnosticsOverlay::new()
        .name("artic-reload-overlay")
        .focusable(false)
        .is_hit_test_visible(false)
        .z_index(i32::MAX)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .vertical_alignment(VerticalAlignment::Top)
        .child(border)
        .build(tree)
        .id();
    tree.add_child(TreeKind::Visual, surface, root);
    root
}

fn text_block(tree: &UiTree, root: NodeId) -> Option<&TextBlock> {
    let border = Child::get(tree, root)?;
    let text = Child::get(tree, border)?;
    tree.get_as::<TextBlock>(text)
}

/// The text shown by the surface's alert, if one is attached.
#[cfg(feature = "testing")]
pub fn overlay_text(tree: &UiTree, surface: NodeId) -> Option<String> {
    let root = tree
        .children(TreeKind::Visual, surface)
        .find(|child| tree.get_as::<DiagnosticsOverlay>(*child).is_some())?;
    Some(text_block(tree, root)?.text.get())
}
