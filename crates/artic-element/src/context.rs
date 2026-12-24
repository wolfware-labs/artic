//! What an element receives while it's drawn, hit-tested, sent input or described to assistive
//! technology.

use artic_core::tree::{NodeId, UiTree};
use artic_layout::geometry::{Point, Rect, Size};
use std::any::Any;
use std::marker::PhantomData;

/// Whether an element or a routed event handler handled the event.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum Handled {
    /// Keeps the handled state unchanged for later handlers here and on the rest of the route.
    No,
    /// Stop delivery except to subscribers that also receive handled events.
    Yes,
}

/// Whether a point hits an element.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum HitTestResult {
    /// The point is outside the element, or the element doesn't take input there.
    Miss,
    /// The point is on the element.
    Hit,
}

/// What an element draws with.
#[derive(Debug, Clone, Copy)]
pub struct RenderCx<'a> {
    tree: &'a UiTree,
    node: NodeId,
    size: Size,
    result: Option<&'a dyn Any>,
}

impl<'a> RenderCx<'a> {
    /// A context for drawing `node`, which layout gave `size` and, if its measure or arrange kept
    /// one, `result`.
    #[must_use]
    pub fn new(tree: &'a UiTree, node: NodeId, size: Size, result: Option<&'a dyn Any>) -> Self {
        Self {
            tree,
            node,
            size,
            result,
        }
    }

    /// The node being drawn.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The tree being drawn.
    #[must_use]
    pub fn tree(&self) -> &'a UiTree {
        self.tree
    }

    /// The size layout gave the node, in its own coordinates: it draws from the origin to here.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// What the node's layout kept for it to draw, if it's a `T`: its arranged result if it set
    /// one, and its measured result otherwise. A control reads back the type it set, such as the
    /// paragraph a text control shaped.
    #[must_use]
    pub fn layout_result<T: Any>(&self) -> Option<&'a T> {
        self.result?.downcast_ref()
    }
}

/// What an element is hit-tested with.
#[derive(Debug, Clone, Copy)]
pub struct HitTestCx<'a> {
    tree: &'a UiTree,
    node: NodeId,
    size: Size,
}

impl<'a> HitTestCx<'a> {
    /// A context for hit-testing `node`, arranged at `size`.
    #[must_use]
    pub fn new(tree: &'a UiTree, node: NodeId, size: Size) -> Self {
        Self { tree, node, size }
    }

    /// The node being hit-tested.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The tree being hit-tested.
    #[must_use]
    pub fn tree(&self) -> &'a UiTree {
        self.tree
    }

    /// The node's arranged size.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// Hits when `point`, in the element's own coordinates, is inside its arranged bounds: the left
    /// and top edges are inside, the right and bottom edges outside.
    #[must_use]
    pub fn bounds_test(&self, point: Point) -> HitTestResult {
        if Rect::from_size(self.size).contains(point) {
            HitTestResult::Hit
        } else {
            HitTestResult::Miss
        }
    }
}

/// What an element handles input with.
#[derive(Debug)]
pub struct EventCx<'a> {
    node: NodeId,
    source: NodeId,
    marker: PhantomData<&'a mut ()>,
}

impl EventCx<'_> {
    /// A context for sending input to `node`, an event raised on `source`.
    #[must_use]
    pub fn new(node: NodeId, source: NodeId) -> Self {
        Self {
            node,
            source,
            marker: PhantomData,
        }
    }

    /// The node receiving input.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The node the event was raised on, which is the node itself when the event is its own.
    #[must_use]
    pub fn source(&self) -> NodeId {
        self.source
    }
}

/// What an element describes itself to assistive technology with.
#[derive(Debug, Clone, Copy)]
pub struct AccessCx<'a> {
    tree: &'a UiTree,
    node: NodeId,
    size: Size,
}

impl<'a> AccessCx<'a> {
    /// A context for describing `node`, arranged at `size`.
    #[must_use]
    pub fn new(tree: &'a UiTree, node: NodeId, size: Size) -> Self {
        Self { tree, node, size }
    }

    /// The node being described.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The tree being described.
    #[must_use]
    pub fn tree(&self) -> &'a UiTree {
        self.tree
    }

    /// The node's arranged size.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// A generic container of the node's size at its own origin, the node every description starts
    /// from: the tree walk places it with the node's transform.
    #[must_use]
    pub fn container(&self) -> accesskit::Node {
        let mut node = accesskit::Node::new(accesskit::Role::GenericContainer);
        node.set_bounds(accesskit::Rect::new(
            0.0,
            0.0,
            f64::from(self.size.width),
            f64::from(self.size.height),
        ));
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    /// A node with nothing in it, for contexts that need one.
    #[derive(Debug)]
    struct Leaf;

    impl artic_core::Object for Leaf {
        fn visit_properties(&self, _visitor: &mut artic_core::property::PropertyVisitor<'_>) {}
    }

    /// A tree with one node, for contexts that need one.
    fn one_node() -> (UiTree, NodeId) {
        let mut tree = UiTree::new();
        let node = tree.alloc(Box::new(Leaf));
        (tree, node)
    }

    // Points inside the arranged size hit; the right and bottom edges, and anything beyond, miss.
    #[test]
    fn bounds_test_hits_inside_the_arranged_size() {
        let (tree, node) = one_node();
        let cx = HitTestCx::new(&tree, node, Size::new(100.0, 40.0));

        assert_eq!(cx.bounds_test(Point::new(0.0, 0.0)), HitTestResult::Hit);
        assert_eq!(cx.bounds_test(Point::new(99.5, 39.5)), HitTestResult::Hit);
        assert_eq!(cx.bounds_test(Point::new(100.0, 10.0)), HitTestResult::Miss);
        assert_eq!(cx.bounds_test(Point::new(10.0, 40.0)), HitTestResult::Miss);
        assert_eq!(cx.bounds_test(Point::new(-0.5, 10.0)), HitTestResult::Miss);
    }

    // A zero-sized element is never hit, not even at its origin.
    #[test]
    fn zero_size_is_never_hit() {
        let (tree, node) = one_node();
        let cx = HitTestCx::new(&tree, node, Size::ZERO);

        assert_eq!(cx.bounds_test(Point::new(0.0, 0.0)), HitTestResult::Miss);
    }

    // Each context hands back the tree it was built with, and a hit test or access context its
    // size.
    #[test]
    fn contexts_hand_back_what_they_were_built_with() {
        let (tree, node) = one_node();
        let size = Size::new(30.0, 20.0);
        let hit = HitTestCx::new(&tree, node, size);

        assert!(std::ptr::eq(
            RenderCx::new(&tree, node, size, None).tree(),
            &tree
        ));
        assert!(std::ptr::eq(hit.tree(), &tree));
        assert_eq!(hit.size(), size);
        let access = AccessCx::new(&tree, node, size);
        assert!(std::ptr::eq(access.tree(), &tree));
        assert_eq!(access.size(), size);
    }

    // An event context hands back the node it sends input to and, apart from it, the node the
    // event was raised on.
    #[test]
    fn event_cx_hands_back_its_node_and_source() {
        let (mut tree, node) = one_node();
        let source = tree.alloc(Box::new(Leaf));
        let cx = EventCx::new(node, source);

        assert_eq!(cx.node(), node);
        assert_eq!(cx.source(), source);
    }

    // The container an access context starts from has the node's size at its own origin.
    #[test]
    fn container_has_the_size_at_the_origin() {
        let (tree, node) = one_node();
        let container = AccessCx::new(&tree, node, Size::new(30.0, 40.0)).container();

        assert_eq!(container.role(), accesskit::Role::GenericContainer);
        assert_eq!(
            container.bounds(),
            Some(accesskit::Rect::new(0.0, 0.0, 30.0, 40.0))
        );
    }
}
