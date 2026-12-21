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
