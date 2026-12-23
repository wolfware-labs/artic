//! Point queries on the visual tree.

use crate::{Element, ElementNodes, HitTestCx, HitTestResult};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_layout::geometry::{Point, Size, Transform};
use artic_render::{Layers, paint_order};

/// The deepest element under a point and the point in that element's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitTarget {
    /// The visual node that accepted the hit.
    pub node: NodeId,
    /// The local position in logical pixels.
    pub point: Point,
}

/// A point query and the state that can change its answer.
#[derive(Debug, PartialEq)]
struct Key {
    root: NodeId,
    point: Point,
    structure: u64,
    dirty: u64,
    arrange: u64,
}

/// A completed query, including a cached miss.
#[derive(Debug)]
struct Cached {
    key: Key,
    answer: Option<HitTarget>,
}

/// The last hit test's answer, kept until the tree or its layout changes.
///
/// Keep one cache per tree and layout manager. Different trees can have equal generations.
/// Hit tests must depend only on layout and properties that mark the tree dirty when changed.
#[derive(Debug, Default)]
pub struct HitCache {
    last: Option<Cached>,
}

impl HitCache {
    /// Like [`ElementNodes::hit_test`], with `point` in logical pixels in the coordinates of
    /// `root`'s parent. Reuses the answer for a repeat query until a structural change, a dirty
    /// mark or an arranged rectangle being set or dropped.
    #[must_use]
    pub fn hit_test(
        &mut self,
        nodes: &ElementNodes<'_>,
        tree: &UiTree,
        root: NodeId,
        point: Point,
    ) -> Option<HitTarget> {
        let key = Key {
            root,
            point,
            structure: tree.structure_generation(),
            dirty: tree.dirty_generation(),
            arrange: nodes.layout.arrange_generation(),
        };
        if let Some(last) = &self.last
            && last.key == key
        {
            return last.answer;
        }

        let answer = nodes.hit_test(tree, root, point);
        self.last = Some(Cached { key, answer });
        answer
    }
}

/// A subtree to visit or its owner's test, deferred until all children miss.
enum Frame<'tree> {
    Visit {
        node: NodeId,
        layers: Layers,
        point: Point,
    },
    Test {
        element: &'tree dyn Element,
        size: Size,
        target: HitTarget,
    },
}

impl ElementNodes<'_> {
    /// The deepest element of `root`'s visual subtree under `point`, or `None`.
    ///
    /// Supply logical pixels in the coordinates of `root`'s parent. Divide physical coordinates
    /// by the surface scale first. Children are tried in reverse paint order, even outside their
    /// parent's bounds unless a clip excludes them.
    #[must_use]
    pub fn hit_test(&self, tree: &UiTree, root: NodeId, point: Point) -> Option<HitTarget> {
        let mut stack = vec![Frame::Visit {
            node: root,
            layers: self.placement(tree, root),
            point,
        }];
        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Visit {
                    node,
                    layers,
                    point,
                } => {
                    let Some((rect, element)) = self.arranged(tree, node) else {
                        continue;
                    };
                    if !layers.visible || element.is_some_and(|e| !e.is_hit_test_visible()) {
                        continue;
                    }
                    let Some(point) = local_point(layers.transform, point) else {
                        continue;
                    };
                    if let Some(element) = element {
                        let size = rect.size();
                        stack.push(Frame::Test {
                            element,
                            size,
                            target: HitTarget { node, point },
                        });
                        if element.clip(size).is_some_and(|clip| !clip.contains(point)) {
                            continue;
                        }
                    }
                    for (node, layers) in
                        paint_order(tree, node, |child| self.placement(tree, child))
                    {
                        stack.push(Frame::Visit {
                            node,
                            layers,
                            point,
                        });
                    }
                }
                Frame::Test {
                    element,
                    size,
                    target,
                } => {
                    let cx = HitTestCx::new(tree, target.node, size);
                    if element.hit_test(&cx, target.point) == HitTestResult::Hit {
                        return Some(target);
                    }
                }
            }
        }
        None
    }
}

impl ElementNodes<'_> {
    /// The position of `point`, in the coordinates of the parent of `chain`'s first node, in the
    /// own coordinates of each node of `chain`, which runs from a root down to a descendant, each
    /// node a visual child of the one before.
    ///
    /// It applies the inverse placement the hit walk applies, so the last node's point is the
    /// [`HitTarget`] point. The list ends before the first node that was freed, isn't arranged,
    /// is no longer a visual child of the one before, or whose transform can't be inverted.
    pub(crate) fn route_points(
        &self,
        tree: &UiTree,
        chain: &[NodeId],
        point: Point,
    ) -> Vec<(NodeId, Point)> {
        let mut points: Vec<(NodeId, Point)> = Vec::with_capacity(chain.len());
        let mut point = point;
        for &node in chain {
            let parent = points.last().map(|&(parent, _)| parent);
            if parent.is_some() && tree.parent(TreeKind::Visual, node) != parent {
                break;
            }
            if !tree.contains(node) || self.arranged(tree, node).is_none() {
                break;
            }
            let Some(local) = local_point(self.placement(tree, node).transform, point) else {
                break;
            };
            points.push((node, local));
            point = local;
        }
        points
    }
}

/// Maps a point in the parent's coordinates into this node, skipping singular transforms.
fn local_point(transform: Option<Transform>, point: Point) -> Option<Point> {
    let point = match transform {
        Some(transform) => transform.invert()?.apply(point),
        None => point,
    };
    if point.is_finite() { Some(point) } else { None }
}
