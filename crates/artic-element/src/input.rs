//! Turns the raw input a surface receives into routed events on the elements it is for.

use crate::events::{
    POINTER_MOVED, POINTER_PRESSED, POINTER_RELEASED, POINTER_WHEEL, PREVIEW_POINTER_MOVED,
    PREVIEW_POINTER_PRESSED, PREVIEW_POINTER_RELEASED, PREVIEW_POINTER_WHEEL, PointerEventArgs,
    PointerWheelEventArgs,
};
use crate::{
    ElementNodes, ElementTypes, EventCx, Handled, HitCache, HitTarget, InputEvent, RouteCx,
    RoutedEvent,
};
use artic_core::input::{PhysicalPoint, Pointer, PointerPhase, PointerWheel};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_layout::geometry::Point;

/// The events one phase of pointer input raises, and the variant of [`InputEvent`] that carries
/// their args to an element.
struct Pair {
    preview: &'static RoutedEvent<PointerEventArgs>,
    event: &'static RoutedEvent<PointerEventArgs>,
    input: for<'a> fn(&'a PointerEventArgs) -> InputEvent<'a>,
}

impl Pair {
    /// The pair `phase` raises, or `None` for a phase that raises none.
    fn of(phase: PointerPhase) -> Option<Self> {
        match phase {
            PointerPhase::Down(_) => Some(Self {
                preview: &PREVIEW_POINTER_PRESSED,
                event: &POINTER_PRESSED,
                input: |args| InputEvent::PointerPressed(args),
            }),
            PointerPhase::Up(_) => Some(Self {
                preview: &PREVIEW_POINTER_RELEASED,
                event: &POINTER_RELEASED,
                input: |args| InputEvent::PointerReleased(args),
            }),
            PointerPhase::Move => Some(Self {
                preview: &PREVIEW_POINTER_MOVED,
                event: &POINTER_MOVED,
                input: |args| InputEvent::PointerMoved(args),
            }),
            _ => None,
        }
    }
}

/// One surface's input state: the hit cache that answers a pointer's repeated position, and the
/// code that turns each raw event into routed events.
///
/// Keep one per surface and the layout manager that laid it out, as [`HitCache`] asks. It is
/// borrowed for each call, so handlers can't reach it and no input is routed while another is
/// being routed.
#[derive(Debug, Default)]
pub struct InputRouter {
    cache: HitCache,
}

impl InputRouter {
    /// Routes a pointer event over the surface whose root is `root`, laid out at `scale` device
    /// pixels per logical pixel, and returns whether a handler or an element handled it.
    ///
    /// A press, release or move raises its `Preview` event and then the event on the element
    /// under the pointer, with the position of the pointer in each node of the route in the
    /// args. A position that isn't finite once converted, or on no element, raises nothing.
    pub fn pointer(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        pointer: &Pointer,
        scale: f32,
    ) -> Handled {
        let Some(pair) = Pair::of(pointer.phase) else {
            return Handled::No;
        };
        let Some((target, point)) = self.target(tree, nodes, root, pointer.position, scale) else {
            return Handled::No;
        };
        let chain = chain(tree, root, target.node);
        let positions = nodes.route_points(tree, &chain, point);
        let args = PointerEventArgs::new(*pointer, point).with_positions(positions);
        raise(
            nodes.types,
            tree,
            target.node,
            pair.event,
            Some(pair.preview),
            &args,
            pair.input,
        )
    }

    /// Routes a wheel turn like [`pointer`](Self::pointer), to the element under the pointer.
    pub fn wheel(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        wheel: &PointerWheel,
        scale: f32,
    ) -> Handled {
        let Some((target, point)) = self.target(tree, nodes, root, wheel.position, scale) else {
            return Handled::No;
        };
        let args = PointerWheelEventArgs::new(*wheel, point);
        raise(
            nodes.types,
            tree,
            target.node,
            &POINTER_WHEEL,
            Some(&PREVIEW_POINTER_WHEEL),
            &args,
            InputEvent::PointerWheel,
        )
    }

    /// The element under `position` and the position in logical pixels, or `None` when the
    /// position isn't finite at `scale` or is on no element.
    fn target(
        &mut self,
        tree: &UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        position: PhysicalPoint,
        scale: f32,
    ) -> Option<(HitTarget, Point)> {
        let point = Point::from_physical(position, scale);
        if !point.is_finite() {
            return None;
        }
        let target = self.cache.hit_test(nodes, tree, root, point)?;
        Some((target, point))
    }
}

/// The visual nodes from `root` down to `node`.
fn chain(tree: &UiTree, root: NodeId, node: NodeId) -> Vec<NodeId> {
    let mut chain = vec![node];
    let mut at = node;
    while at != root {
        let Some(parent) = tree.parent(TreeKind::Visual, at) else {
            break;
        };
        chain.push(parent);
        at = parent;
    }
    chain.reverse();
    chain
}

/// Raises `event` on `source` after `preview`, and calls the element at each stop of `event`'s
/// route with the input `input` makes of `args`.
fn raise<'a, A: 'static>(
    types: &ElementTypes,
    tree: &mut UiTree,
    source: NodeId,
    event: &'static RoutedEvent<A>,
    preview: Option<&'static RoutedEvent<A>>,
    args: &'a A,
    input: fn(&'a A) -> InputEvent<'a>,
) -> Handled {
    event.raise_classed(preview, tree, source, args, &mut |cx| {
        class(types, cx, input(args))
    })
}

/// Calls `on_event` of the element at the stop `cx` is at, or does nothing when the node was
/// freed or isn't an element.
fn class(types: &ElementTypes, cx: &mut RouteCx<'_>, event: InputEvent<'_>) -> Handled {
    let (node, source) = (cx.node(), cx.source());
    let Some(element) = cx
        .tree_mut()
        .get_mut(node)
        .and_then(|object| types.element_mut(object))
    else {
        return Handled::No;
    };
    element.on_event(&mut EventCx::new(node, source), &event)
}
