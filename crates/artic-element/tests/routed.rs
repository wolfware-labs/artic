mod common;

use artic_core::reactive::{Scope, assert_no_reactive_leaks, live_counts};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{Handled, RoutedEvent, RoutingStrategy};
use common::Counted;
use pretty_assertions::assert_eq;
use std::cell::RefCell;
use std::rc::Rc;

static DIRECT: RoutedEvent<NodeId> = RoutedEvent::new("Ping", RoutingStrategy::Direct);

/// Three nodes linked only in the visual tree.
fn branch() -> (UiTree, [NodeId; 3]) {
    let mut tree = UiTree::new();
    let [root, panel, button] = std::array::from_fn(|_| tree.alloc(Box::new(Counted::default())));
    tree.add_child(TreeKind::Visual, root, panel);
    tree.add_child(TreeKind::Visual, panel, button);
    (tree, [root, panel, button])
}

/// Records each handler's node and checks the source against the argument supplied by the caller.
fn record(
    tree: &mut UiTree,
    event: &'static RoutedEvent<NodeId>,
    nodes: &[NodeId],
) -> Rc<RefCell<Vec<NodeId>>> {
    let visits = Rc::new(RefCell::new(Vec::new()));
    for &node in nodes {
        let visits = Rc::clone(&visits);
        event.subscribe(tree, node, move |cx, source| {
            assert_eq!(cx.source(), *source);
            assert_eq!(cx.node(), node);
            assert!(cx.tree().contains(node));
            visits.borrow_mut().push(node);
            Handled::No
        });
    }
    visits
}

// The direct strategy ignores ancestors even when they subscribe first.
#[test]
fn direct_only_target() {
    let (mut tree, nodes @ [_, _, button]) = branch();
    let visits = record(&mut tree, &DIRECT, &nodes);

    assert_eq!(DIRECT.strategy(), RoutingStrategy::Direct);
    assert_eq!(DIRECT.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*visits.borrow(), [button]);
}

// Two descriptors can share a name and argument type without sharing handlers.
#[test]
fn events_with_one_name_are_distinct() {
    static OTHER: RoutedEvent<NodeId> = RoutedEvent::new("Ping", RoutingStrategy::Direct);
    let (mut tree, [_, _, button]) = branch();
    let visits = record(&mut tree, &DIRECT, &[button]);
    OTHER.subscribe_including_handled(&mut tree, button, |cx, _| {
        assert_eq!(cx.handled(), Handled::No);
        Handled::Yes
    });

    assert_eq!(DIRECT.name(), "Ping");
    assert_eq!(OTHER.name(), DIRECT.name());
    assert_eq!(OTHER.raise(&mut tree, button, &button), Handled::Yes);
    assert!(visits.borrow().is_empty());
    assert_eq!(DIRECT.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*visits.borrow(), [button]);
}

// A queued event can lose its source before it is raised.
#[test]
fn raise_on_a_freed_source_runs_nothing() {
    let (mut tree, nodes @ [_, _, button]) = branch();
    let visits = record(&mut tree, &DIRECT, &nodes);
    tree.free(button);

    assert_eq!(DIRECT.raise(&mut tree, button, &button), Handled::No);
    assert!(visits.borrow().is_empty());
}

// A stale source cannot reach a new subscription in the same slot.
#[test]
fn raise_on_a_reused_slot_runs_only_the_new_nodes_handlers() {
    let (mut tree, [_, _, old]) = branch();
    let old_visits = record(&mut tree, &DIRECT, &[old]);
    tree.free(old);
    let new = tree.alloc(Box::new(Counted::default()));
    assert_eq!(old.to_bits() as u32, new.to_bits() as u32);
    let visits = record(&mut tree, &DIRECT, &[new]);

    assert_eq!(DIRECT.raise(&mut tree, old, &old), Handled::No);
    assert!(visits.borrow().is_empty());
    assert_eq!(DIRECT.raise(&mut tree, new, &new), Handled::No);
    assert_eq!(*visits.borrow(), [new]);
    assert!(old_visits.borrow().is_empty());
}

// Freeing the node releases the callback and its capture.
#[test]
fn handlers_dropped_on_node_free() {
    let before = live_counts();
    let (mut tree, [_, _, button]) = branch();
    let visits = record(&mut tree, &DIRECT, &[button]);
    assert_eq!(Rc::strong_count(&visits), 2);

    tree.free(button);

    assert_eq!(Rc::strong_count(&visits), 1);
    assert_no_reactive_leaks(before);
}

// A disposed subscription no longer runs even though its node is alive.
#[test]
fn handlers_dropped_on_scope_dispose() {
    let before = live_counts();
    let (mut tree, [_, _, button]) = branch();
    let scope = Scope::new_root();
    let visits = scope.run(|| record(&mut tree, &DIRECT, &[button]));
    assert_eq!(Rc::strong_count(&visits), 2);

    scope.dispose();

    assert!(tree.contains(button));
    assert_eq!(Rc::strong_count(&visits), 1);
    assert_eq!(DIRECT.raise(&mut tree, button, &button), Handled::No);
    assert!(visits.borrow().is_empty());
    assert_no_reactive_leaks(before);
}

static TUNNEL: RoutedEvent<NodeId> = RoutedEvent::new("PreviewPing", RoutingStrategy::Tunnel);
static BUBBLE: RoutedEvent<NodeId> = RoutedEvent::new("Ping", RoutingStrategy::Bubble);

// Debug names both fields of the descriptor.
#[test]
fn a_descriptor_formats_its_name_and_strategy() {
    assert_eq!(
        format!("{TUNNEL:?}"),
        format!(
            "RoutedEvent {{ name: {:?}, strategy: {:?} }}",
            TUNNEL.name(),
            TUNNEL.strategy()
        )
    );
}

// A fresh descriptor follows the same route without sharing the static's subscriptions.
#[test]
fn a_descriptor_built_at_run_time_routes_like_its_static() {
    let built: &'static RoutedEvent<NodeId> =
        Box::leak(Box::new(RoutedEvent::new(TUNNEL.name(), TUNNEL.strategy())));
    let (mut tree, nodes @ [root, panel, button]) = branch();
    let visits = record(&mut tree, built, &nodes);
    let original = record(&mut tree, &TUNNEL, &nodes);

    assert!(!built.name().is_empty());
    assert_eq!(built.name(), TUNNEL.name());
    assert_eq!(built.strategy(), TUNNEL.strategy());
    assert_eq!(built.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*visits.borrow(), [root, panel, button]);
    assert!(original.borrow().is_empty());
}

// A tunnel follows visual links from the root to the source.
#[test]
fn tunnel_order_root_to_target() {
    let (mut tree, nodes @ [_, _, button]) = branch();
    let visits = record(&mut tree, &TUNNEL, &nodes);

    assert_eq!(TUNNEL.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*visits.borrow(), nodes);
}

// A bubble starts on the source and reaches its visual root last.
#[test]
fn bubble_order_target_to_root() {
    let (mut tree, nodes @ [root, panel, button]) = branch();
    let visits = record(&mut tree, &BUBBLE, &nodes);

    assert_eq!(BUBBLE.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*visits.borrow(), [button, panel, root]);
}

// Freeing the panel skips its handlers but the detached button still gets its turn.
#[test]
fn route_is_snapshot_during_mutation() {
    let (mut tree, nodes @ [root, panel, button]) = branch();
    let visits = record(&mut tree, &TUNNEL, &nodes);
    TUNNEL.subscribe(&mut tree, root, move |cx, _| {
        assert_eq!(cx.tree_mut().detach(TreeKind::Visual, button), Some(panel));
        cx.tree_mut().free(panel);
        Handled::No
    });

    TUNNEL.raise(&mut tree, button, &button);

    assert!(!tree.contains(panel));
    assert_eq!(*visits.borrow(), [root, button]);
}

// Even a handler added to a node the walk has yet to reach waits for the next raise.
#[test]
fn a_handler_added_during_a_raise_runs_from_the_next_one() {
    let (mut tree, [root, _, button]) = branch();
    let visits = record(&mut tree, &BUBBLE, &[button, root]);
    let log = Rc::clone(&visits);
    BUBBLE.subscribe(&mut tree, button, move |cx, _| {
        let log = Rc::clone(&log);
        BUBBLE.subscribe(cx.tree_mut(), root, move |cx, _| {
            log.borrow_mut().push(cx.node());
            Handled::No
        });
        Handled::No
    });

    BUBBLE.raise(&mut tree, button, &button);
    assert_eq!(*visits.borrow(), [button, root]);

    visits.borrow_mut().clear();
    BUBBLE.raise(&mut tree, button, &button);
    assert_eq!(*visits.borrow(), [button, root, root]);
}

// Disposing one subscription leaves the other handlers on the same node in place.
#[test]
fn a_handler_disposed_during_a_raise_does_not_run() {
    let (mut tree, [root, panel, button]) = branch();
    let scope = Scope::new_root();
    BUBBLE.subscribe(&mut tree, button, move |_, _| {
        scope.dispose();
        Handled::No
    });
    let disposed = scope.run(|| record(&mut tree, &BUBBLE, &[panel]));
    let visits = record(&mut tree, &BUBBLE, &[panel, root]);

    BUBBLE.raise(&mut tree, button, &button);

    assert!(disposed.borrow().is_empty());
    assert_eq!(*visits.borrow(), [panel, root]);
}

// A nested raise has its own source, route and handled state.
#[test]
fn a_handler_can_raise_another_event() {
    let (mut tree, [root, panel, button]) = branch();
    let inner = record(&mut tree, &TUNNEL, &[root, panel, button]);
    TUNNEL.subscribe(&mut tree, panel, |_, _| Handled::Yes);
    BUBBLE.subscribe(&mut tree, button, move |cx, _| {
        assert_eq!(TUNNEL.raise(cx.tree_mut(), panel, &panel), Handled::Yes);
        assert_eq!(cx.source(), button);
        assert_eq!(cx.handled(), Handled::No);
        Handled::No
    });
    let outer = record(&mut tree, &BUBBLE, &[button, panel, root]);

    assert_eq!(BUBBLE.raise(&mut tree, button, &button), Handled::No);
    assert_eq!(*inner.borrow(), [root, panel]);
    assert_eq!(*outer.borrow(), [button, panel, root]);
}

// Handling a nested raise of the same event leaves the outer route and handled state intact.
#[test]
fn a_handler_can_raise_the_same_event_again() {
    static BUBBLE: RoutedEvent<u8> = RoutedEvent::new("Ping", RoutingStrategy::Bubble);
    let (mut tree, [root, panel, button]) = branch();
    let visits = Rc::new(RefCell::new(Vec::new()));
    let panel_visits = Rc::clone(&visits);
    BUBBLE.subscribe(&mut tree, panel, move |cx, &depth| {
        panel_visits.borrow_mut().push((cx.node(), depth));
        if depth == 0 {
            assert_eq!(BUBBLE.raise(cx.tree_mut(), button, &1), Handled::Yes);
            assert_eq!(cx.handled(), Handled::No);
        }
        Handled::No
    });
    let root_visits = Rc::clone(&visits);
    BUBBLE.subscribe(&mut tree, root, move |cx, &depth| {
        root_visits.borrow_mut().push((cx.node(), depth));
        if depth == 1 {
            Handled::Yes
        } else {
            Handled::No
        }
    });

    assert_eq!(BUBBLE.raise(&mut tree, button, &0), Handled::No);
    assert_eq!(
        *visits.borrow(),
        [(panel, 0), (panel, 1), (root, 1), (root, 0)]
    );
}

// A handled event skips later normal handlers on the same node and on its ancestors.
#[test]
fn handled_stops_route() {
    let (mut tree, nodes @ [_, panel, button]) = branch();
    BUBBLE.subscribe(&mut tree, panel, |_, _| Handled::Yes);
    let visits = record(&mut tree, &BUBBLE, &nodes);

    assert_eq!(BUBBLE.raise(&mut tree, button, &button), Handled::Yes);
    assert_eq!(*visits.borrow(), [button]);
}

// Including-handled subscriptions see the current state and cannot clear it by returning No.
#[test]
fn subscribe_all_sees_handled() {
    let (mut tree, [root, panel, button]) = branch();
    let seen = Rc::new(RefCell::new(Vec::new()));
    BUBBLE.subscribe(&mut tree, panel, |_, _| Handled::Yes);
    for node in [button, panel, root] {
        let seen = Rc::clone(&seen);
        BUBBLE.subscribe_including_handled(&mut tree, node, move |cx, _| {
            seen.borrow_mut().push((cx.node(), cx.handled()));
            Handled::No
        });
    }
    let normal = record(&mut tree, &BUBBLE, &[root]);

    assert_eq!(BUBBLE.raise(&mut tree, button, &button), Handled::Yes);
    assert_eq!(
        *seen.borrow(),
        [
            (button, Handled::No),
            (panel, Handled::Yes),
            (root, Handled::Yes)
        ]
    );
    assert!(normal.borrow().is_empty());
}

// A handled preview suppresses normal bubble handlers even at the source.
#[test]
fn preview_handled_suppresses_bubble() {
    let (mut tree, [root, _, button]) = branch();
    TUNNEL.subscribe(&mut tree, root, |_, _| Handled::Yes);
    let visits = record(&mut tree, &BUBBLE, &[button, root]);

    let result = BUBBLE.raise_with_preview(&TUNNEL, &mut tree, button, &button);

    assert_eq!(result, Handled::Yes);
    assert!(visits.borrow().is_empty());
}

// The second phase starts with the preview's handled state.
#[test]
fn including_handled_bubble_handlers_see_a_handled_preview() {
    let (mut tree, [root, _, button]) = branch();
    TUNNEL.subscribe(&mut tree, root, |_, _| Handled::Yes);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    BUBBLE.subscribe_including_handled(&mut tree, button, move |cx, _| {
        log.borrow_mut().push((cx.node(), cx.handled()));
        Handled::No
    });

    let result = BUBBLE.raise_with_preview(&TUNNEL, &mut tree, button, &button);

    assert_eq!(result, Handled::Yes);
    assert_eq!(*seen.borrow(), [(button, Handled::Yes)]);
}

// Both phases follow the original route and subscriptions even if the preview changes them.
#[test]
fn an_unhandled_preview_lets_the_bubble_run() {
    let (mut tree, nodes @ [root, panel, button]) = branch();
    let visits = Rc::new(RefCell::new(Vec::new()));
    for event in [&TUNNEL, &BUBBLE] {
        for node in nodes {
            let visits = Rc::clone(&visits);
            event.subscribe(&mut tree, node, move |cx, _| {
                visits.borrow_mut().push((event.strategy(), cx.node()));
                Handled::No
            });
        }
    }
    TUNNEL.subscribe(&mut tree, root, move |cx, _| {
        assert_eq!(cx.tree_mut().detach(TreeKind::Visual, panel), Some(root));
        BUBBLE.subscribe(cx.tree_mut(), button, |_, _| Handled::Yes);
        Handled::No
    });

    let result = BUBBLE.raise_with_preview(&TUNNEL, &mut tree, button, &button);

    assert_eq!(result, Handled::No);
    assert_eq!(
        *visits.borrow(),
        [
            (RoutingStrategy::Tunnel, root),
            (RoutingStrategy::Tunnel, panel),
            (RoutingStrategy::Tunnel, button),
            (RoutingStrategy::Bubble, button),
            (RoutingStrategy::Bubble, panel),
            (RoutingStrategy::Bubble, root),
        ]
    );
    assert_eq!(BUBBLE.raise(&mut tree, button, &button), Handled::Yes);
}

// A direct phase visits only the source even when its pair needs the whole route.
#[test]
fn either_phase_can_be_direct() {
    let (mut tree, nodes @ [root, panel, button]) = branch();
    let direct = record(&mut tree, &DIRECT, &nodes);
    let bubble = record(&mut tree, &BUBBLE, &nodes);

    for (preview, event) in [(&DIRECT, &BUBBLE), (&BUBBLE, &DIRECT)] {
        event.raise_with_preview(preview, &mut tree, button, &button);
        assert_eq!(*direct.borrow(), [button]);
        assert_eq!(*bubble.borrow(), [button, panel, root]);
        direct.borrow_mut().clear();
        bubble.borrow_mut().clear();
    }
}
