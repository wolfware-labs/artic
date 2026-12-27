use crate::Object;
use crate::property::{Affects, Inheritance, Property, PropertyKey, PropertyVisitor, inherit};
use crate::reactive::runtime::{Node, Runtime};
use crate::reactive::{Memo, Scope, Signal, assert_no_reactive_leaks, live_counts};
use crate::tree::{TreeKind, UiTree};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence::WithSource;
use std::time::Duration;

/// What a scope owns, as the kinds of nodes it lists.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Signal,
    Memo,
    Effect,
}

/// Makes a node of `kind` in `scope` and returns it.
fn make(scope: Scope, kind: Kind) -> Node {
    scope.run(|| match kind {
        Kind::Signal => {
            Signal::new(0);
        }
        Kind::Memo => {
            Memo::new(|| 1);
        }
        Kind::Effect => {
            Runtime::create_observer();
        }
    });
    *Runtime::owned_nodes(scope.id())
        .last()
        .expect("the scope lists what it just made")
}

/// What a value does when it is freed: a node goes through the disposal of its owner, a scope is
/// disposed.
#[derive(Clone, Copy, Debug)]
enum Item {
    Node(Node),
    Scope(Scope),
}

impl Item {
    fn free(self) {
        match self {
            Item::Node(node) => Runtime::dispose_node_of(node),
            Item::Scope(scope) => scope.dispose(),
        }
    }
}

/// Every order of `0..len`.
fn orders(len: usize) -> Vec<Vec<usize>> {
    if len == 0 {
        return vec![Vec::new()];
    }
    (0..len)
        .flat_map(|first| {
            orders(len - 1).into_iter().map(move |rest| {
                let mut order = vec![first];
                order.extend(rest.into_iter().map(|at| at + usize::from(at >= first)));
                order
            })
        })
        .collect()
}

// However a scope's nodes and child scope are freed one at a time, the scope's list stays whole
// and the scope disposes what is left.
#[test]
fn freeing_a_scopes_nodes_in_any_order_keeps_its_list_whole() {
    let kinds = [
        Kind::Signal,
        Kind::Memo,
        Kind::Effect,
        Kind::Signal,
        Kind::Memo,
    ];
    for len in 3..=kinds.len() {
        for order in orders(len + 1) {
            let before = live_counts();
            let scope = Scope::new_root();
            let mut items: Vec<Item> = kinds[..len]
                .iter()
                .map(|kind| Item::Node(make(scope, *kind)))
                .collect();
            let nested = scope.child();
            nested.run(|| {
                Signal::new(0);
            });
            items.push(Item::Scope(nested));
            Runtime::assert_owner_lists_intact();

            for at in &order {
                items[*at].free();
                Runtime::assert_owner_lists_intact();
            }
            scope.dispose();

            Runtime::assert_owner_lists_intact();
            assert_no_reactive_leaks(before);
        }
    }
}

/// Frees `target` when dropped.
#[derive(Debug)]
struct Frees(Node);

impl Drop for Frees {
    fn drop(&mut self) {
        Runtime::dispose_node_of(self.0);
    }
}

/// A step of a sequence over two scopes: make a node, make a signal that frees another node when it
/// is freed, free a node, or dispose a scope.
#[derive(Clone, Debug)]
enum Step {
    Make(Kind, usize),
    MakeGuard(usize, usize),
    Free(usize),
    Dispose(usize),
}

fn kind() -> impl Strategy<Value = Kind> {
    prop_oneof![Just(Kind::Signal), Just(Kind::Memo), Just(Kind::Effect)]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (kind(), 0..2usize).prop_map(|(kind, scope)| Step::Make(kind, scope)),
        (0..2usize, any::<usize>()).prop_map(|(scope, target)| Step::MakeGuard(scope, target)),
        any::<usize>().prop_map(Step::Free),
        (0..2usize).prop_map(Step::Dispose),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    // After each step of a random sequence over two scopes, each scope's list holds only live
    // nodes, linked both ways, and disposing what is left frees every node.
    #[test]
    fn random_creates_and_frees_keep_every_scopes_list_whole(
        steps in prop::collection::vec(step(), 0..=40),
    ) {
        let before = live_counts();
        let scopes = [Scope::new_root(), Scope::new_root()];
        let mut alive = [true, true];
        let mut nodes: Vec<Node> = Vec::new();
        for step in &steps {
            match *step {
                Step::Make(kind, scope) if alive[scope] => nodes.push(make(scopes[scope], kind)),
                Step::MakeGuard(scope, target) if alive[scope] && !nodes.is_empty() => {
                    let target = nodes[target % nodes.len()];
                    scopes[scope].run(|| {
                        Signal::new(Frees(target));
                    });
                    nodes.push(*Runtime::owned_nodes(scopes[scope].id()).last().unwrap());
                }
                Step::Free(at) if !nodes.is_empty() => {
                    Runtime::dispose_node_of(nodes[at % nodes.len()]);
                }
                Step::Dispose(scope) => {
                    scopes[scope].dispose();
                    alive[scope] = false;
                }
                _ => {}
            }
            Runtime::assert_owner_lists_intact();
        }
        scopes.iter().for_each(Scope::dispose);
        Runtime::assert_owner_lists_intact();
        assert_no_reactive_leaks(before);
    }
}

static FLAG: PropertyKey<bool> =
    PropertyKey::new("Flag", Affects::RENDER, Inheritance::Combine(inherit::and));

/// A node with an inheriting property made in a scope of its own, which it disposes when dropped.
#[derive(Debug)]
struct Chip {
    scope: Scope,
    flag: Property<bool>,
}

impl Object for Chip {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.flag);
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        self.scope.dispose();
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    // Chips built each in a scope under their parent's, in a random shape, and freed with their
    // subtrees in a random order: every scope's list stays whole and nothing is left alive.
    #[test]
    fn freeing_random_subtrees_of_chips_keeps_every_scopes_list_whole(
        parents in prop::collection::vec(prop::option::of(any::<usize>()), 1..=8),
        frees in prop::collection::vec(any::<usize>(), 0..=8),
    ) {
        let before = live_counts();
        let mut tree = UiTree::new();
        let mut scopes: Vec<Scope> = Vec::new();
        let mut ids = Vec::new();
        for (at, parent) in parents.iter().enumerate() {
            let parent = parent.filter(|_| at > 0).map(|parent| parent % at);
            let scope = parent.map_or_else(Scope::new_root, |parent| scopes[parent].child());
            let chip = scope.run(|| Chip { scope, flag: Property::new(&FLAG, true) });
            let id = tree.alloc(Box::new(chip));
            if let Some(parent) = parent {
                tree.add_child(TreeKind::Logical, ids[parent], id);
            }
            scopes.push(scope);
            ids.push(id);
            Runtime::assert_owner_lists_intact();
        }
        for free in frees {
            let id = ids[free % ids.len()];
            if tree.contains(id) {
                tree.free(id);
            }
            Runtime::assert_owner_lists_intact();
        }
        for id in ids {
            if tree.contains(id) {
                tree.free(id);
            }
        }
        scopes.iter().for_each(Scope::dispose);
        Runtime::assert_owner_lists_intact();
        assert_no_reactive_leaks(before);
    }
}

/// Runs `body` on a thread of its own, which has a runtime of its own, and returns what it sends
/// back, or panics when it sends nothing in time: a disposal that never returns stays on its
/// thread.
fn within_a_while<TResult: Send + 'static>(
    body: impl FnOnce() -> TResult + Send + 'static,
) -> TResult {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        done.send(body()).ok();
    });
    finished
        .recv_timeout(Duration::from_secs(20))
        .expect("the disposal returns")
}

// A scope whose only node is gone still disposes: the loop that clears a scope ends when what the
// list holds is gone, and nothing is left behind.
#[test]
fn disposing_a_scope_whose_head_node_is_gone_returns() {
    let clean = within_a_while(|| {
        let before = live_counts();
        let scope = Scope::new_root();
        let gone = make(scope, Kind::Effect);
        Runtime::free_without_disowning(gone);
        scope.dispose();
        live_counts() == before
    });

    assert!(clean, "the disposal left nodes behind");
}

// A gone node in the middle of a scope's list: the disposal returns, the node listed after it goes,
// and the node listed before it, which the gone one hid, is the only one left.
#[test]
fn disposing_a_scope_with_a_gone_node_in_its_list_returns() {
    let left = within_a_while(|| {
        let before = live_counts();
        let scope = Scope::new_root();
        let nodes = [Kind::Signal; 3].map(|kind| make(scope, kind));
        Runtime::free_without_disowning(nodes[1]);
        scope.dispose();
        live_counts().signals - before.signals
    });

    assert_eq!(left, 1, "only the node behind the gone one is left");
}

// A node whose previous is gone is not taken for the head of its scope's list: freeing it leaves
// the newer nodes listed, and the scope still disposes the newest.
#[test]
fn a_node_whose_previous_is_gone_is_not_taken_for_the_head() {
    let left = within_a_while(|| {
        let before = live_counts();
        let scope = Scope::new_root();
        let nodes = [Kind::Signal; 3].map(|kind| make(scope, kind));
        Runtime::free_without_disowning(nodes[1]);
        Runtime::dispose_node_of(nodes[0]);
        scope.dispose();
        live_counts().signals - before.signals
    });

    assert_eq!(left, 0, "the newest node was cut off the list");
}

// A walk that meets a gone node ends the list there, so that a node made afterward is listed behind
// nothing, and what the scope stores names live nodes only.
#[test]
fn a_walk_that_meets_a_gone_node_ends_the_list_there() {
    within_a_while(|| {
        let scope = Scope::new_root();
        let gone = make(scope, Kind::Signal);
        Runtime::free_without_disowning(gone);
        assert_eq!(Runtime::owned_nodes(scope.id()), []);

        let newest = make(scope, Kind::Signal);

        assert_eq!(Runtime::owned_nodes(scope.id()), [newest]);
        Runtime::assert_owner_lists_intact();
    });
}
