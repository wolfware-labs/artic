//! Point queries on the visual tree.

use crate::{Element, ElementNodes, HitTestCx, HitTestResult};
use artic_core::tree::{NodeId, UiTree};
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

/// Maps a point in the parent's coordinates into this node, skipping singular transforms.
fn local_point(transform: Option<Transform>, point: Point) -> Option<Point> {
    let point = match transform {
        Some(transform) => transform.invert()?.apply(point),
        None => point,
    };
    if point.x.is_finite() && point.y.is_finite() {
        Some(point)
    } else {
        None
    }
}
