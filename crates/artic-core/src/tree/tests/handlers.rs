use super::nodes;
use crate::event::EventKey;
use crate::reactive::{Scope, assert_no_reactive_leaks, live_counts};
use crate::tree::{HandlerRef, NodeId, UiTree};
use pretty_assertions::assert_eq;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;

static FIRST: AtomicBool = AtomicBool::new(false);
static SECOND: AtomicBool = AtomicBool::new(false);

/// The live values stored for one event, in the order the tree returns them.
fn values(tree: &UiTree, node: NodeId, key: EventKey) -> Vec<i32> {
    tree.handlers::<i32>(node, key)
        .map(|handler| *handler.get().expect("a live integer"))
        .collect()
}

// Subscribing preserves insertion order and leaves the tree's structure unchanged.
#[test]
fn handlers_come_back_in_subscription_order() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let generation = tree.structure_generation();
    let key = EventKey::of(&FIRST);

    for value in [3, 1, 2] {
        tree.add_handler(node, key, value);
    }

    assert_eq!(values(&tree, node, key), [3, 1, 2]);
    assert_eq!(tree.structure_generation(), generation);
}

// Neither another node nor another descriptor shares a subscription.
#[test]
fn handlers_are_kept_per_node_and_per_event() {
    let mut tree = UiTree::new();
    let [a, b] = nodes(&mut tree);
    let first = EventKey::of(&FIRST);
    let second = EventKey::of(&SECOND);

    tree.add_handler(a, first, 1);
    tree.add_handler(a, second, 2);
    tree.add_handler(b, first, 3);

    assert_eq!(values(&tree, a, first), [1]);
    assert_eq!(values(&tree, a, second), [2]);
    assert_eq!(values(&tree, b, first), [3]);
    assert!(values(&tree, b, second).is_empty());
}

type Callback = Box<dyn Fn() -> usize>;

/// Keeps a reference to a handler without keeping its capture alive.
fn capture(tree: &mut UiTree, node: NodeId, value: &Rc<()>) -> HandlerRef<Callback> {
    let held = Rc::clone(value);
    let handler: Callback = Box::new(move || Rc::strong_count(&held));
    let key = EventKey::of(&FIRST);
    tree.add_handler(node, key, handler);
    let saved = tree
        .handlers::<Callback>(node, key)
        .next()
        .expect("a handler");
    assert_eq!(saved.get().expect("a live callback")(), 2);
    saved
}

// Both references read the same callback until its node is freed.
#[test]
#[expect(clippy::clone_on_copy, reason = "covers HandlerRef's Clone impl")]
fn a_cloned_handler_ref_reads_the_same_handler() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let value = Rc::new(());
    let saved = capture(&mut tree, node, &value);
    let cloned = saved.clone();

    assert!(Rc::ptr_eq(
        &saved.get().expect("the saved handler"),
        &cloned.get().expect("the cloned reference's handler"),
    ));
    tree.free(node);
    assert!(saved.get().is_none());
    assert!(cloned.get().is_none());
}

// Debug identifies the cell even when two handlers hold the same value.
#[test]
fn a_handler_ref_formats_its_cell() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let key = EventKey::of(&FIRST);
    tree.add_handler(node, key, 1);
    tree.add_handler(node, key, 1);
    assert_eq!(values(&tree, node, key), [1, 1]);
    let mut handlers = tree.handlers::<i32>(node, key);
    let saved = handlers.next().expect("the first handler");
    let other = handlers.next().expect("the second handler");

    let text = format!("{saved:?}");
    assert_ne!(text, format!("{other:?}"));
    assert!(text.starts_with("HandlerRef("));
    assert_eq!(text, format!("{:?}", saved.clone()));
}

// A saved reference stops working when the node goes away.
#[test]
fn freeing_a_node_drops_its_handlers() {
    let before = live_counts();
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let value = Rc::new(());
    let saved = capture(&mut tree, node, &value);

    tree.free(node);

    assert!(saved.get().is_none());
    assert_eq!(Rc::strong_count(&value), 1);
    assert_eq!(tree.handlers.count(node), 0);
    assert_no_reactive_leaks(before);
}

// A scope releases its handlers while the node stays alive.
#[test]
fn disposing_the_scope_drops_its_handlers() {
    let before = live_counts();
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let value = Rc::new(());
    let scope = Scope::new_root();
    let saved = scope.run(|| capture(&mut tree, node, &value));

    scope.dispose();

    assert!(saved.get().is_none());
    assert_eq!(Rc::strong_count(&value), 1);
    assert_eq!(
        tree.handlers::<Callback>(node, EventKey::of(&FIRST))
            .count(),
        0
    );
    assert_no_reactive_leaks(before);
}

// Dropping a tree frees the handlers of nodes still in it.
#[test]
fn dropping_the_tree_drops_its_handlers() {
    let before = live_counts();
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let value = Rc::new(());
    let saved = capture(&mut tree, node, &value);

    drop(tree);

    assert!(saved.get().is_none());
    assert_eq!(Rc::strong_count(&value), 1);
    assert_no_reactive_leaks(before);
}

// A replacement cannot see the previous generation's handlers or expose its own to it.
#[test]
fn a_reused_slot_starts_with_no_handlers() {
    let mut tree = UiTree::new();
    let [old] = nodes(&mut tree);
    let key = EventKey::of(&FIRST);
    tree.add_handler(old, key, 1);
    tree.free(old);

    let [new] = nodes(&mut tree);
    assert_eq!(old.0.index(), new.0.index());
    assert!(values(&tree, new, key).is_empty());
    tree.add_handler(new, key, 2);
    assert!(values(&tree, old, key).is_empty());
    assert_eq!(values(&tree, new, key), [2]);
}

// Looking up a handler as another type cannot return the value.
#[test]
fn a_value_of_another_type_is_not_returned() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let key = EventKey::of(&FIRST);
    tree.add_handler(node, key, 1);

    let saved = tree
        .handlers::<String>(node, key)
        .next()
        .expect("a handler");

    assert!(saved.get().is_none());
}

// A stale node cannot own a new handler.
#[test]
#[should_panic(expected = "is not in the arena")]
fn subscribing_on_a_freed_node_panics() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    tree.free(node);

    tree.add_handler(node, EventKey::of(&FIRST), 1);
}

// Adding a handler prunes dead entries even for another event, keeping live ones in order.
#[test]
fn adding_a_handler_drops_disposed_ones() {
    let before = live_counts();
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    let key = EventKey::of(&SECOND);
    let value = Rc::new(());
    let scope = Scope::new_root();
    tree.add_handler(node, key, 1);
    scope.run(|| capture(&mut tree, node, &value));
    tree.add_handler(node, key, 2);
    scope.dispose();

    tree.add_handler(node, key, 3);

    assert_eq!(tree.handlers.count(node), 3);
    assert_eq!(values(&tree, node, key), [1, 2, 3]);
    assert_eq!(Rc::strong_count(&value), 1);
    drop(tree);
    assert_no_reactive_leaks(before);
}
