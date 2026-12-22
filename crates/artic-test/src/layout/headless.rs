use super::compare::{rects_match, sizes_match};
use super::{Fixed, TOLERANCE};
use artic_core::Object;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{ElementNodes, ElementTypes, HitTarget, TemplateLimits};
use artic_layout::geometry::{Point, Rect, Size};
use artic_layout::{LayoutManager, LayoutStats, PixelGrid};
use artic_render::{Command, Compositor, Layers, Nodes, SceneBuilder, SceneItem};
use std::collections::HashMap;

/// A tree laid out with no window and no GPU. Nodes get a label when they're added, and failures
/// name them by it. It lays out every registered element.
#[derive(Debug)]
pub struct Headless {
    pub(super) tree: UiTree,
    pub(super) manager: LayoutManager,
    pub(super) types: ElementTypes,
    pub(super) text: artic_text::Engine,
    pub(super) snap: bool,
    labels: HashMap<NodeId, String>,
}

impl Headless {
    /// An empty tree whose registered elements are laid out, with snapping on.
    #[must_use]
    pub fn new() -> Headless {
        Headless {
            tree: UiTree::new(),
            manager: LayoutManager::default(),
            types: ElementTypes::from_link_time(),
            text: crate::text::engine(),
            snap: true,
            labels: HashMap::new(),
        }
    }

    /// Records `node`'s own drawing as the frame pipeline does: at the size layout gave it, with
    /// the result its layout kept. Its children aren't drawn, nor is a node layout never reached.
    pub fn record(&mut self, node: NodeId) -> Vec<Command> {
        let mut one = OneNode {
            elements: ElementNodes {
                types: &self.types,
                layout: &self.manager,
            },
            node,
        };
        Compositor::default()
            .compose(&mut self.tree, node, &mut one)
            .items()
            .iter()
            .find_map(|item| match item {
                SceneItem::Fragment(fragment) => Some(fragment.commands().to_vec()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Hit-tests `root`'s visual subtree at `point` in its parent's logical pixels.
    #[must_use]
    pub fn hit_test(&self, root: NodeId, point: Point) -> Option<HitTarget> {
        ElementNodes {
            types: &self.types,
            layout: &self.manager,
        }
        .hit_test(&self.tree, root, point)
    }

    /// Adds `object` as a node with no parent, labeled `label`.
    pub fn add(&mut self, label: &str, object: impl Object) -> NodeId {
        let node = self.tree.alloc(Box::new(object));
        self.labels.insert(node, label.to_owned());
        node
    }

    /// Adds `object` labeled `label`, with `children` as its visual children in order.
    pub fn parent(&mut self, label: &str, object: impl Object, children: &[NodeId]) -> NodeId {
        let node = self.add(label, object);
        for child in children {
            self.tree.add_child(TreeKind::Visual, node, *child);
        }
        node
    }

    /// Adds a [`Fixed`] leaf with no parent for each of `sizes`, labeled `child <index>`, in order.
    pub fn leaves(&mut self, sizes: &[(f32, f32)]) -> Vec<NodeId> {
        sizes
            .iter()
            .enumerate()
            .map(|(index, &(width, height))| {
                self.add(&format!("child {index}"), Fixed::new(width, height))
            })
            .collect()
    }

    /// The tree, for what `Headless` doesn't wrap.
    pub fn tree(&mut self) -> &mut UiTree {
        &mut self.tree
    }

    /// The layout manager, for what `Headless` doesn't wrap.
    pub fn manager(&mut self) -> &mut LayoutManager {
        &mut self.manager
    }

    /// Turns snapping to the device-pixel grid on or off for the next runs. It's on by default, as
    /// in a window.
    pub fn set_snap(&mut self, snap: bool) {
        self.snap = snap;
    }

    /// Applies templates, then lays out `root`'s subtree in `available` at `scale` device pixels
    /// per logical pixel, shaping text with the test engine.
    pub fn run(&mut self, root: NodeId, available: Size, scale: f32) -> LayoutStats {
        let grid = PixelGrid {
            scale,
            snap: self.snap,
        };
        artic_element::apply_templates(
            &mut self.tree,
            &self.types,
            root,
            TemplateLimits::default(),
        );
        self.manager.run(
            &mut self.tree,
            &self.types,
            root,
            available,
            grid,
            &mut self.text,
        )
    }

    /// Lays out `root`'s subtree as [`run`](Headless::run) does, with a new layout manager, so
    /// nothing comes from an earlier run.
    pub fn run_fresh(&mut self, root: NodeId, available: Size, scale: f32) -> LayoutStats {
        self.manager = LayoutManager::default();
        self.run(root, available, scale)
    }

    /// Marks each of `nodes` to be measured again in the next run, as
    /// [`LayoutManager::invalidate_measure`] does for one node.
    pub fn invalidate_measure(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        for node in nodes {
            LayoutManager::invalidate_measure(&mut self.tree, node);
        }
    }

    /// The label `node` was added with, or its id for a node made through [`tree`](Headless::tree).
    #[must_use]
    pub fn label(&self, node: NodeId) -> String {
        self.labels
            .get(&node)
            .cloned()
            .unwrap_or_else(|| format!("{node:?}"))
    }

    /// Checks that `node` asked for `expected`, within [`TOLERANCE`].
    ///
    /// # Panics
    ///
    /// When it asked for another size or wasn't measured, naming the node.
    #[track_caller]
    pub fn assert_desired(&self, node: NodeId, expected: Size) {
        self.assert_desired_within(node, expected, TOLERANCE);
    }

    /// Checks that `node` asked for `expected`, within `tolerance` on each axis.
    ///
    /// # Panics
    ///
    /// When it asked for another size or wasn't measured, naming the node.
    #[track_caller]
    pub fn assert_desired_within(&self, node: NodeId, expected: Size, tolerance: f32) {
        let Some(actual) = self.manager.desired(node) else {
            panic!("{:?}: not measured", self.label(node));
        };
        assert!(
            sizes_match(actual, expected, tolerance),
            "{:?}: desired expected {expected}, got {actual}",
            self.label(node)
        );
    }

    /// Checks that `node` was arranged in `expected`, in its parent's coordinates, within
    /// [`TOLERANCE`].
    ///
    /// # Panics
    ///
    /// When it was arranged elsewhere or not at all, naming the node.
    #[track_caller]
    pub fn assert_rect(&self, node: NodeId, expected: Rect) {
        self.assert_rect_within(node, expected, TOLERANCE);
    }

    /// Checks that `node` was arranged in `expected`, within `tolerance` on each edge and side.
    ///
    /// # Panics
    ///
    /// When it was arranged elsewhere or not at all, naming the node.
    #[track_caller]
    pub fn assert_rect_within(&self, node: NodeId, expected: Rect, tolerance: f32) {
        let Some(actual) = self.manager.rect(node) else {
            panic!("{:?}: not arranged", self.label(node));
        };
        assert!(
            rects_match(actual, expected, tolerance),
            "{:?}: rect expected {expected}, got {actual}",
            self.label(node)
        );
    }
}

impl Default for Headless {
    fn default() -> Headless {
        Headless::new()
    }
}

/// Composes only `node`, as the frame pipeline would.
struct OneNode<'a> {
    elements: ElementNodes<'a>,
    node: NodeId,
}

impl Nodes for OneNode<'_> {
    fn layers(&self, tree: &UiTree, node: NodeId) -> Layers {
        self.elements.layers(tree, node)
    }

    fn record(&mut self, tree: &UiTree, node: NodeId, builder: &mut SceneBuilder) {
        if node == self.node {
            self.elements.record(tree, node, builder);
        }
    }
}
