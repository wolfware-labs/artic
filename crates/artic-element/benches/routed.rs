//! Routed events on visual chains. Check the result and handler count before timing each raise.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{Handled, RoutedEvent, RoutingStrategy};
use common::Counted;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::hint::black_box;

type Event = RoutedEvent<Cell<usize>>;

static BUBBLE: Event = Event::new("Ping", RoutingStrategy::Bubble);
static TUNNEL: Event = Event::new("PreviewPing", RoutingStrategy::Tunnel);
static DIRECT: Event = Event::new("DirectPing", RoutingStrategy::Direct);

/// A visual chain, root first.
fn chain(count: usize) -> (UiTree, Vec<NodeId>, NodeId) {
    let mut tree = UiTree::new();
    let nodes: Vec<_> = (0..count)
        .map(|_| tree.alloc(Box::new(Counted::default())))
        .collect();
    for pair in nodes.windows(2) {
        tree.add_child(TreeKind::Visual, pair[0], pair[1]);
    }
    let source = *nodes.last().expect("a nonempty chain");
    (tree, nodes, source)
}

/// Adds a handler that counts each call and returns the given result.
fn listen(tree: &mut UiTree, node: NodeId, event: &'static Event, result: Handled) {
    event.subscribe(tree, node, move |_, calls| {
        calls.set(calls.get() + 1);
        result
    });
}

/// Checks the result and call count, then times the raise.
fn measure(
    c: &mut Criterion,
    name: &str,
    expected: (Handled, usize),
    mut raise: impl FnMut(&Cell<usize>) -> Handled,
) {
    let calls = Cell::new(0);
    assert_eq!((raise(&calls), calls.get()), expected);
    c.bench_function(name, |b| b.iter(|| raise(black_box(&calls))));
}

/// Checks that each strategy calls every handler once and leaves the event unhandled.
fn raise(c: &mut Criterion) {
    for (name, event, count) in [
        ("bubble/1", &BUBBLE, 1),
        ("bubble/8", &BUBBLE, 8),
        ("bubble/32", &BUBBLE, 32),
        ("tunnel/32", &TUNNEL, 32),
        ("direct", &DIRECT, 1),
    ] {
        let (mut tree, nodes, source) = chain(count);
        for &node in &nodes {
            listen(&mut tree, node, event, Handled::No);
        }
        measure(
            c,
            &format!("routed/raise/{name}"),
            (Handled::No, count),
            |calls| event.raise(&mut tree, source, calls),
        );
    }
}

/// Bubbles up 32 nodes and checks for zero calls and an unhandled event.
fn no_handlers(c: &mut Criterion) {
    let (mut tree, _, source) = chain(32);
    measure(
        c,
        "routed/raise/no_handlers/32",
        (Handled::No, 0),
        |calls| BUBBLE.raise(&mut tree, source, calls),
    );
}

/// Checks that the root handles the tunnel event and no other handler runs.
fn handled(c: &mut Criterion) {
    let (mut tree, nodes, source) = chain(32);
    listen(&mut tree, nodes[0], &TUNNEL, Handled::Yes);
    for &node in &nodes[1..] {
        listen(&mut tree, node, &TUNNEL, Handled::No);
    }
    measure(c, "routed/raise/handled/32", (Handled::Yes, 1), |calls| {
        TUNNEL.raise(&mut tree, source, calls)
    });
}

/// Raises a preview and its pair and checks for 64 calls and an unhandled event.
fn paired(c: &mut Criterion) {
    let (mut tree, nodes, source) = chain(32);
    for node in nodes {
        listen(&mut tree, node, &TUNNEL, Handled::No);
        listen(&mut tree, node, &BUBBLE, Handled::No);
    }
    measure(
        c,
        "routed/raise_with_preview/32",
        (Handled::No, 64),
        |calls| BUBBLE.raise_with_preview(&TUNNEL, &mut tree, source, calls),
    );
}

/// Checks that a new handler runs once and leaves the event unhandled, then times subscribing.
fn subscribe(c: &mut Criterion) {
    let setup = || {
        let (tree, _, node) = chain(1);
        (tree, node)
    };
    let add = |(mut tree, node): (UiTree, NodeId)| {
        listen(&mut tree, node, &BUBBLE, Handled::No);
        (tree, node)
    };
    let (mut tree, node) = add(setup());
    let calls = Cell::new(0);
    assert_eq!(BUBBLE.raise(&mut tree, node, &calls), Handled::No);
    assert_eq!(calls.get(), 1);
    c.bench_function("routed/subscribe", |b| {
        b.iter_batched(setup, add, BatchSize::LargeInput);
    });
}

criterion_group!(benches, raise, no_handlers, handled, paired, subscribe);
criterion_main!(benches);
