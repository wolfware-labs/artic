//! Turns the raw input a surface receives into routed events on the elements it is for.

use crate::events::{
    KEY_DOWN, KEY_UP, KeyEventArgs, POINTER_ENTERED, POINTER_EXITED, POINTER_MOVED,
    POINTER_PRESSED, POINTER_RELEASED, POINTER_WHEEL, PREVIEW_KEY_DOWN, PREVIEW_KEY_UP,
    PREVIEW_POINTER_MOVED, PREVIEW_POINTER_PRESSED, PREVIEW_POINTER_RELEASED,
    PREVIEW_POINTER_WHEEL, PREVIEW_TEXT_INPUT, PointerEventArgs, PointerLocation,
    PointerWheelEventArgs, TEXT_INPUT, TextInputEventArgs,
};
use crate::{
    ElementNodes, ElementTypes, EventCx, Handled, HitCache, HitTarget, InputEvent, RouteCx,
    RoutedEvent,
};
use artic_core::input::{
    Key, KeyState, PhysicalPoint, Pointer, PointerId, PointerKind, PointerPhase, PointerWheel,
    TextInput,
};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_layout::geometry::Point;

/// The events one kind of input raises, and the variant of [`InputEvent`] that carries their args
/// to an element.
struct Pair<A: 'static> {
    preview: &'static RoutedEvent<A>,
    event: &'static RoutedEvent<A>,
    input: for<'a> fn(&'a A) -> InputEvent<'a>,
}

impl Pair<PointerEventArgs> {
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

impl Pair<KeyEventArgs> {
    /// The pair a key in `state` raises.
    fn of(state: KeyState) -> Self {
        match state {
            KeyState::Down => Self {
                preview: &PREVIEW_KEY_DOWN,
                event: &KEY_DOWN,
                input: |args| InputEvent::KeyDown(args),
            },
            KeyState::Up => Self {
                preview: &PREVIEW_KEY_UP,
                event: &KEY_UP,
                input: |args| InputEvent::KeyUp(args),
            },
        }
    }
}

/// One pointer's hover: its last raw event, the last position of it that was finite and the
/// visual chain from the surface root to the element under it, empty when it is over none.
#[derive(Debug)]
struct Hover {
    pointer: Pointer,
    point: Point,
    chain: Vec<NodeId>,
}

/// Where a pointer is over a surface.
struct Placed {
    /// Its position in logical pixels and in the own coordinates of each node of the chain.
    location: PointerLocation,
    /// The element under it, if any.
    hit: Option<HitTarget>,
    /// The visual chain from the surface root to that element, empty with none.
    chain: Vec<NodeId>,
}

/// One surface's input state: the hit cache that answers a pointer's repeated position, what each
/// pointer is over, and the code that turns each raw event into routed events.
///
/// Keep one per surface and the layout manager that laid it out, as [`HitCache`] asks. It is
/// borrowed for each call, so handlers can't reach it and no input is routed while another is
/// being routed. A pointer is remembered from its first event until the host ends it with a
/// leave or a cancel, or for a touch contact its release, and an event that ends it always ends
/// its hover, with the last position of the pointer that was finite, whatever position or scale
/// the event comes with. [`end_hovers`](Self::end_hovers) ends every hover when the surface is
/// lost. A host that never ends its pointers grows the list by one small entry for each id it
/// uses.
#[derive(Debug, Default)]
pub struct InputRouter {
    cache: HitCache,
    hovers: Vec<Hover>,
}

impl InputRouter {
    /// Routes a pointer event over the surface whose root is `root`, laid out at `scale` device
    /// pixels per logical pixel, and returns whether the event's own pair was handled, by a handler
    /// or an element. An enter, a leave and a cancel raise no pair and return `Handled::No`, and a
    /// handled `PointerEntered` or `PointerExited` does not make the event handled: a direct event
    /// has no route left to stop.
    ///
    /// A press, release or move raises its `Preview` event and then the event on the element
    /// under the pointer, with the position of the pointer in each node of the route in the
    /// args. A position that isn't finite once converted raises nothing and changes nothing,
    /// except for the events that end a hover (see below).
    ///
    /// The pointer's hover follows it. Whenever the chain of elements it is over changes,
    /// `PointerExited` is raised on each element it left, deepest first, then `PointerEntered` on
    /// each it joined, outermost first, before the event's own pair. An element that moved under
    /// another parent is exited and entered again. A touch contact raises its release and then
    /// stops hovering, and any pointer stops on a leave or a cancel, which raise nothing else.
    /// These always end the hover, even at a position or scale that isn't finite: the exits then
    /// carry the pointer's last finite position, and a touch release raises no pair.
    pub fn pointer(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        pointer: &Pointer,
        scale: f32,
    ) -> Handled {
        let ends = matches!(pointer.phase, PointerPhase::Leave | PointerPhase::Cancel);
        let lifts =
            pointer.kind == PointerKind::Touch && matches!(pointer.phase, PointerPhase::Up(_));
        let placed = if ends {
            None
        } else {
            self.place(tree, nodes, root, pointer.position, scale)
        };
        let Some(Placed {
            location,
            hit,
            chain,
        }) = placed
        else {
            if ends || lifts {
                self.end(tree, nodes, pointer);
            }
            return Handled::No;
        };
        let point = location.position;
        if !lifts {
            self.hover(tree, nodes, pointer, &location, chain);
        }
        let mut handled = Handled::No;
        if let (Some(pair), Some(hit)) = (Pair::<PointerEventArgs>::of(pointer.phase), hit) {
            let args = PointerEventArgs::new(*pointer, location);
            handled = raise(
                nodes.types,
                tree,
                hit.node,
                pair.event,
                Some(pair.preview),
                &args,
                pair.input,
            );
        }
        if lifts && let Some(index) = self.index_of(pointer.id) {
            self.exit_all(tree, nodes, index, pointer, point);
        }
        handled
    }

    /// Routes a key to the surface whose root is `root`: its `Preview` event tunnels from the top
    /// of the tree to the root and the event bubbles back, the pair for `key`'s state. Until a
    /// focused element exists the root is the target. Needs no layout, so keys route before the
    /// first frame.
    pub fn key(&self, tree: &mut UiTree, types: &ElementTypes, root: NodeId, key: &Key) -> Handled {
        let pair = Pair::<KeyEventArgs>::of(key.state);
        let args = KeyEventArgs::new(key.clone());
        raise(
            types,
            tree,
            root,
            pair.event,
            Some(pair.preview),
            &args,
            pair.input,
        )
    }

    /// Routes entered text like [`key`](Self::key), through the text pair.
    pub fn text(
        &self,
        tree: &mut UiTree,
        types: &ElementTypes,
        root: NodeId,
        text: &TextInput,
    ) -> Handled {
        let args = TextInputEventArgs::new(text.clone());
        raise(
            types,
            tree,
            root,
            &TEXT_INPUT,
            Some(&PREVIEW_TEXT_INPUT),
            &args,
            InputEvent::TextInput,
        )
    }

    /// Ends every pointer's hover, as a surface that stops taking input does, and forgets the
    /// pointers: `PointerExited` is raised on each chain, deepest first, for the last position of
    /// its pointer that was finite, the pointers in the order they were first seen. After a
    /// loss no host says where its pointers are, so the next event of each starts its hover
    /// afresh. Returns whether any hover had a chain to exit, that is whether handlers may have
    /// run.
    #[must_use]
    pub fn end_hovers(&mut self, tree: &mut UiTree, nodes: &ElementNodes<'_>) -> bool {
        let mut exited = false;
        for hover in std::mem::take(&mut self.hovers) {
            let (pointer, point) = (hover.pointer, hover.point);
            exited |= exit_hover(tree, nodes, hover, &pointer, point);
        }
        exited
    }

    /// Whether any pointer is over an element, so that ending its hover raises an exit.
    #[must_use]
    pub fn is_hovering(&self) -> bool {
        self.hovers.iter().any(|hover| !hover.chain.is_empty())
    }

    /// Checks again what each pointer is over, as a frame drawn at `scale` may have moved content
    /// under a pointer that didn't move, or changed the scale, and raises the exits and enters
    /// that changes, as a move would. The args carry each pointer's last event, with its last
    /// position: no device event caused these.
    pub fn refresh(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        scale: f32,
    ) {
        let pointers: Vec<Pointer> = self.hovers.iter().map(|hover| hover.pointer).collect();
        for pointer in pointers {
            let Some(placed) = self.place(tree, nodes, root, pointer.position, scale) else {
                continue;
            };
            let Placed {
                location, chain, ..
            } = placed;
            self.hover(tree, nodes, &pointer, &location, chain);
        }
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
        let Some(Placed {
            location,
            hit: Some(hit),
            ..
        }) = self.place(tree, nodes, root, wheel.position, scale)
        else {
            return Handled::No;
        };
        let args = PointerWheelEventArgs::new(*wheel, location);
        raise(
            nodes.types,
            tree,
            hit.node,
            &POINTER_WHEEL,
            Some(&PREVIEW_POINTER_WHEEL),
            &args,
            InputEvent::PointerWheel,
        )
    }

    /// Where `position` is over the surface, or `None` when it isn't finite at `scale`.
    fn place(
        &mut self,
        tree: &UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        position: PhysicalPoint,
        scale: f32,
    ) -> Option<Placed> {
        let (point, hit) = self.locate(tree, nodes, root, position, scale)?;
        let chain = hit.map_or_else(Vec::new, |hit| chain(tree, root, hit.node));
        let location =
            PointerLocation::new(point).with_nodes(nodes.route_points(tree, &chain, point));
        Some(Placed {
            location,
            hit,
            chain,
        })
    }

    /// `position` in logical pixels and the element under it, or `None` when `scale` isn't
    /// positive and finite or the point isn't finite.
    fn locate(
        &mut self,
        tree: &UiTree,
        nodes: &ElementNodes<'_>,
        root: NodeId,
        position: PhysicalPoint,
        scale: f32,
    ) -> Option<(Point, Option<HitTarget>)> {
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let point = Point::from_physical(position, scale);
        if !point.is_finite() {
            return None;
        }
        Some((point, self.cache.hit_test(nodes, tree, root, point)))
    }

    /// Where `id`'s hover is kept, if it has one.
    fn index_of(&self, id: PointerId) -> Option<usize> {
        self.hovers.iter().position(|hover| hover.pointer.id == id)
    }

    /// Moves `pointer`'s hover to `chain`, the chain of the element under it at `location`, and
    /// raises the exits and then the enters that changes.
    fn hover(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        pointer: &Pointer,
        location: &PointerLocation,
        chain: Vec<NodeId>,
    ) {
        let point = location.position;
        let index = self.index_of(pointer.id).unwrap_or_else(|| {
            self.hovers.push(Hover {
                pointer: *pointer,
                point,
                chain: Vec::new(),
            });
            self.hovers.len() - 1
        });
        let hover = &mut self.hovers[index];
        hover.pointer = *pointer;
        hover.point = point;
        let old = std::mem::replace(&mut hover.chain, chain);
        let new = &hover.chain;
        let common = old
            .iter()
            .zip(new)
            .take_while(|(old, new)| old == new)
            .count();
        if common == old.len() && common == new.len() {
            return;
        }
        let mut listed = location.clone();
        listed.extend(nodes.route_points(tree, &old, point));
        let args = PointerEventArgs::new(*pointer, listed);
        for &node in old[common..].iter().rev() {
            raise_direct(
                nodes.types,
                tree,
                node,
                &POINTER_EXITED,
                &args,
                InputEvent::PointerExited,
            );
        }
        for &node in &new[common..] {
            raise_direct(
                nodes.types,
                tree,
                node,
                &POINTER_ENTERED,
                &args,
                InputEvent::PointerEntered,
            );
        }
    }

    /// Ends the hover of `pointer`, if it has one, whatever the event that ends it reports: the
    /// whole chain is exited for the last position that was finite.
    fn end(&mut self, tree: &mut UiTree, nodes: &ElementNodes<'_>, pointer: &Pointer) {
        let Some(index) = self.index_of(pointer.id) else {
            return;
        };
        let point = self.hovers[index].point;
        self.exit_all(tree, nodes, index, pointer, point);
    }

    /// Forgets the hover at `index` and raises `PointerExited` on its whole chain, deepest first,
    /// for `pointer` at `point`.
    fn exit_all(
        &mut self,
        tree: &mut UiTree,
        nodes: &ElementNodes<'_>,
        index: usize,
        pointer: &Pointer,
        point: Point,
    ) {
        let hover = self.hovers.remove(index);
        exit_hover(tree, nodes, hover, pointer, point);
    }
}

/// Raises `PointerExited` on the whole chain of `hover`, deepest first, for `pointer` at `point`.
/// When `pointer`'s position isn't finite the args carry the hover's last raw position instead,
/// so no handler sees one that isn't a number. Returns whether the chain had a node to exit.
fn exit_hover(
    tree: &mut UiTree,
    nodes: &ElementNodes<'_>,
    hover: Hover,
    pointer: &Pointer,
    point: Point,
) -> bool {
    let raw = Pointer {
        position: if pointer.position.is_finite() {
            pointer.position
        } else {
            hover.pointer.position
        },
        ..*pointer
    };
    let chain = hover.chain;
    let location = PointerLocation::new(point).with_nodes(nodes.route_points(tree, &chain, point));
    let args = PointerEventArgs::new(raw, location);
    for &node in chain.iter().rev() {
        raise_direct(
            nodes.types,
            tree,
            node,
            &POINTER_EXITED,
            &args,
            InputEvent::PointerExited,
        );
    }
    !chain.is_empty()
}

/// The visual nodes from `root` down to `node`.
fn chain(tree: &UiTree, root: NodeId, node: NodeId) -> Vec<NodeId> {
    let mut chain = Vec::new();
    for at in std::iter::once(node).chain(tree.ancestors(TreeKind::Visual, node)) {
        chain.push(at);
        if at == root {
            break;
        }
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

/// Raises the direct `event` on `source`, calling the element there with the input `input` makes
/// of `args`.
fn raise_direct<'a>(
    types: &ElementTypes,
    tree: &mut UiTree,
    source: NodeId,
    event: &'static RoutedEvent<PointerEventArgs>,
    args: &'a PointerEventArgs,
    input: fn(&'a PointerEventArgs) -> InputEvent<'a>,
) {
    raise(types, tree, source, event, None, args, input);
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
