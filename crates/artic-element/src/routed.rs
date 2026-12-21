//! Events raised on one node and delivered to handlers along its visual route.

use crate::Handled;
use artic_core::event::EventKey;
use artic_core::tree::{NodeId, TreeKind, UiTree};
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

struct Handler<A> {
    sees: Sees,
    call: Box<Callback<A>>,
}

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
        let mut route = vec![source];
        if self.strategy != RoutingStrategy::Direct {
            route.extend(tree.ancestors(TreeKind::Visual, source));
        }
        if self.strategy == RoutingStrategy::Tunnel {
            route.reverse();
        }

        let key = EventKey::of(self);
        let mut handlers = Vec::new();
        for node in route {
            let subscriptions = tree.handlers::<Handler<A>>(node, key);
            handlers.extend(subscriptions.map(|saved| (node, saved)));
        }

        let mut handled = Handled::No;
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
}
