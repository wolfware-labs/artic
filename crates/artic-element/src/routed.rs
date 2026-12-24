//! Events raised on one node and delivered to handlers along its visual route.

use crate::Handled;
use artic_core::event::EventKey;
use artic_core::tree::{HandlerRef, NodeId, TreeKind, UiTree};
use std::fmt::{self, Debug, Formatter};
use std::marker::PhantomData;
use std::sync::atomic::AtomicBool;

/// The order in which an event visits nodes.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum RoutingStrategy {
    /// From the visual root down to the source.
    Tunnel,
    /// From the source up to the visual root.
    Bubble,
    /// On the source alone.
    Direct,
}

/// A kind of event whose handlers receive an argument of type `A`.
///
/// Declare one `static` per event. Its address identifies the event, so two events with the
/// same name can have different handlers.
///
/// # Examples
///
/// ```
/// use artic_core::tree::UiTree;
/// use artic_element::{Application, Children, Handled, RoutedEvent, RoutingStrategy, Surface};
///
/// static SAVED: RoutedEvent<String> = RoutedEvent::new("Saved", RoutingStrategy::Bubble);
///
/// let mut tree = UiTree::new();
/// let app = tree.alloc(Box::new(Application::default()));
/// let window = tree.alloc(Box::new(Surface::default()));
/// Children::add(&mut tree, app, window);
///
/// SAVED.subscribe(&mut tree, app, move |cx, name| {
///     assert_eq!(cx.node(), app);
///     assert_eq!(cx.source(), window);
///     assert_eq!(name, "notes.txt");
///     Handled::Yes
/// });
/// let result = SAVED.raise(&mut tree, window, &String::from("notes.txt"));
/// assert_eq!(result, Handled::Yes);
/// ```
///
/// A `const` is copied at each use and cannot serve as a descriptor.
///
/// ```compile_fail,E0716
/// use artic_element::{RoutedEvent, RoutingStrategy};
///
/// const SAVED: RoutedEvent<String> = RoutedEvent::new("Saved", RoutingStrategy::Bubble);
///
/// let event: &'static RoutedEvent<String> = &SAVED;
/// ```
pub struct RoutedEvent<A: 'static> {
    name: &'static str,
    strategy: RoutingStrategy,
    args: PhantomData<fn(&A)>,
    #[expect(dead_code, reason = "interior mutability prevents const promotion")]
    not_const: AtomicBool,
}

impl<A> Debug for RoutedEvent<A> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RoutedEvent")
            .field("name", &self.name)
            .field("strategy", &self.strategy)
            .finish()
    }
}

/// The tree and the current position on an event's route.
#[derive(Debug)]
pub struct RouteCx<'a> {
    tree: &'a mut UiTree,
    source: NodeId,
    node: NodeId,
    handled: Handled,
}

impl RouteCx<'_> {
    /// The tree the event was raised in.
    #[must_use]
    pub fn tree(&self) -> &UiTree {
        self.tree
    }

    /// The tree, for changing nodes or raising another event.
    pub fn tree_mut(&mut self) -> &mut UiTree {
        self.tree
    }

    /// The node the event was raised on.
    #[must_use]
    pub fn source(&self) -> NodeId {
        self.source
    }

    /// The node whose handler is running.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// Whether an earlier handler returned [`Handled::Yes`].
    #[must_use]
    pub fn handled(&self) -> Handled {
        self.handled
    }
}

enum Sees {
    Unhandled,
    All,
}

type Callback<A> = dyn Fn(&mut RouteCx<'_>, &A) -> Handled;

/// What an element does at a stop of the main phase before the stop's handlers, such as running
/// its own `on_event`. Its `node` is the stop.
pub(crate) type Class<'a> = dyn FnMut(&mut RouteCx<'_>) -> Handled + 'a;

struct Handler<A> {
    sees: Sees,
    call: Box<Callback<A>>,
}

/// The handlers of one event along a route in the order they run, each with its node.
type Snapshot<A> = Vec<(NodeId, HandlerRef<Handler<A>>)>;

impl<A> RoutedEvent<A> {
    /// Creates a descriptor with the given name and route.
    #[must_use]
    pub const fn new(name: &'static str, strategy: RoutingStrategy) -> Self {
        Self {
            name,
            strategy,
            args: PhantomData,
            not_const: AtomicBool::new(false),
        }
    }

    /// The event's name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The order in which this event visits nodes.
    #[must_use]
    pub const fn strategy(&self) -> RoutingStrategy {
        self.strategy
    }

    /// Calls `handler` on `node` for unhandled events. The subscription ends when the node
    /// is freed or the scope active here is disposed.
    ///
    /// # Panics
    ///
    /// If `node` is stale.
    #[track_caller]
    pub fn subscribe(
        &'static self,
        tree: &mut UiTree,
        node: NodeId,
        handler: impl Fn(&mut RouteCx<'_>, &A) -> Handled + 'static,
    ) {
        self.add(tree, node, Sees::Unhandled, Box::new(handler));
    }

    /// Like [`subscribe`](Self::subscribe), including events an earlier handler handled.
    ///
    /// # Panics
    ///
    /// If `node` is stale.
    #[track_caller]
    pub fn subscribe_including_handled(
        &'static self,
        tree: &mut UiTree,
        node: NodeId,
        handler: impl Fn(&mut RouteCx<'_>, &A) -> Handled + 'static,
    ) {
        self.add(tree, node, Sees::All, Box::new(handler));
    }

    #[track_caller]
    fn add(&'static self, tree: &mut UiTree, node: NodeId, sees: Sees, call: Box<Callback<A>>) {
        tree.add_handler(node, EventKey::of(self), Handler { sees, call });
    }

    /// Raises the event on `source` and returns whether any handler handled it.
    /// A stale source runs no handlers and returns [`Handled::No`].
    ///
    /// The visual route and its subscriptions are fixed before the first handler runs.
    /// New handlers run from the next raise. A handler whose node is freed or whose scope
    /// is disposed before its turn is skipped.
    pub fn raise(&'static self, tree: &mut UiTree, source: NodeId, args: &A) -> Handled {
        self.dispatch(None, tree, source, args)
    }

    /// Raises `preview` and then this event, each with its own routing strategy.
    ///
    /// Both phases use the route and subscriptions from before the first handler runs.
    /// If the preview was handled, only handlers registered with
    /// [`subscribe_including_handled`](Self::subscribe_including_handled) run in the second phase.
    /// Returns whether either phase handled the event.
    pub fn raise_with_preview(
        &'static self,
        preview: &'static Self,
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
    ) -> Handled {
        self.dispatch(Some(preview), tree, source, args)
    }

    /// Like [`raise_with_preview`](Self::raise_with_preview), with the preview optional and
    /// `class` called at each stop of this event's route, before that stop's handlers, while the
    /// event is unhandled. A stop with no handlers is still a stop. When `class` returns
    /// [`Handled::Yes`] the stop's normal handlers and the rest of the route are skipped, as for
    /// any handler.
    pub(crate) fn raise_classed(
        &'static self,
        preview: Option<&'static Self>,
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
        class: &mut Class<'_>,
    ) -> Handled {
        let (route, handlers, handled) = self.begin(preview, tree, source, args);
        Self::walk_classed(
            tree,
            source,
            args,
            handlers,
            self.order(&route),
            class,
            handled,
        )
    }

    fn dispatch(
        &'static self,
        preview: Option<&'static Self>,
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
    ) -> Handled {
        let (_, handlers, handled) = self.begin(preview, tree, source, args);
        Self::walk(tree, source, args, handlers, handled)
    }

    /// The visual route of the event, its handlers and whether the preview phase handled it:
    /// everything the main phase needs, with the preview phase already run.
    #[inline]
    fn begin(
        &'static self,
        preview: Option<&'static Self>,
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
    ) -> (Vec<NodeId>, Snapshot<A>, Handled) {
        let mut route = vec![source];
        if self.strategy != RoutingStrategy::Direct
            || preview.is_some_and(|event| event.strategy != RoutingStrategy::Direct)
        {
            route.extend(tree.ancestors(TreeKind::Visual, source));
        }

        let handlers = self.snapshot(tree, &route);
        let handled = match preview {
            Some(event) => {
                let first = event.snapshot(tree, &route);
                Self::walk(tree, source, args, first, Handled::No)
            }
            None => Handled::No,
        };
        (route, handlers, handled)
    }

    /// The nodes of `route`, the source first, in the order this event visits them: the source
    /// alone for a direct event, the route reversed for a tunnel and as it is for a bubble.
    fn order<'r>(&self, route: &'r [NodeId]) -> impl Iterator<Item = NodeId> + 'r {
        let visited = match self.strategy {
            RoutingStrategy::Direct => &route[..route.len().min(1)],
            RoutingStrategy::Tunnel | RoutingStrategy::Bubble => route,
        };
        let tunnel = self.strategy == RoutingStrategy::Tunnel;
        (0..visited.len()).map(move |index| {
            visited[if tunnel {
                visited.len() - 1 - index
            } else {
                index
            }]
        })
    }

    fn snapshot(&'static self, tree: &UiTree, route: &[NodeId]) -> Snapshot<A> {
        let key = EventKey::of(self);
        let mut handlers = Vec::new();
        let collect = |&node| {
            let subscriptions = tree.handlers::<Handler<A>>(node, key);
            handlers.extend(subscriptions.map(|saved| (node, saved)));
        };
        match self.strategy {
            RoutingStrategy::Tunnel => route.iter().rev().for_each(collect),
            RoutingStrategy::Bubble => route.iter().for_each(collect),
            RoutingStrategy::Direct => route.iter().take(1).for_each(collect),
        }
        handlers
    }

    fn walk(
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
        handlers: Snapshot<A>,
        mut handled: Handled,
    ) -> Handled {
        for (node, saved) in handlers {
            let Some(handler) = saved.get() else {
                continue;
            };
            if handled == Handled::Yes && matches!(handler.sees, Sees::Unhandled) {
                continue;
            }
            let mut cx = RouteCx {
                tree,
                source,
                node,
                handled,
            };
            if (handler.call)(&mut cx, args) == Handled::Yes {
                handled = Handled::Yes;
            }
        }
        handled
    }

    /// Like [`walk`](Self::walk), with `class` called first at each of `stops` while unhandled.
    /// `handlers` is in the order of `stops`, each node's together.
    fn walk_classed(
        tree: &mut UiTree,
        source: NodeId,
        args: &A,
        handlers: Snapshot<A>,
        stops: impl Iterator<Item = NodeId>,
        class: &mut Class<'_>,
        mut handled: Handled,
    ) -> Handled {
        let mut handlers = handlers.into_iter().peekable();
        for stop in stops {
            if handled == Handled::No {
                let mut cx = RouteCx {
                    tree,
                    source,
                    node: stop,
                    handled,
                };
                handled = class(&mut cx);
            }
            let here: Vec<_> =
                std::iter::from_fn(|| handlers.next_if(|(node, _)| *node == stop)).collect();
            handled = Self::walk(tree, source, args, here, handled);
        }
        handled
    }
}
