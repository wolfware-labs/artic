use super::{Control, UiTree, nodes};
use crate::property::Affects;
use crate::reactive::{LiveCounts, Scope, Signal, live_counts};
use crate::tree::{NodeId, Owned, TreeKind};
use std::any::Any;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

/// The text of a panic payload.
fn message_of(payload: Box<dyn Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .expect("a panic message")
}

/// The message of the panic `f` raises.
fn panic_message(f: impl FnOnce()) -> String {
    message_of(catch_unwind(AssertUnwindSafe(f)).expect_err("expected a panic"))
}

/// Builds `count` nodes for `owner`, with a signal in a scope of its own, and returns them with the
/// build and the scope, not adopted.
fn built(tree: &mut UiTree, owner: NodeId, count: usize) -> (Vec<NodeId>, Owned, Scope) {
    let scope = Scope::new_root();
    let (result, owned) = tree.build_owned(Some(owner), |tree| {
        let _ = scope.run(|| Signal::new(0));
        (0..count)
            .map(|_| tree.alloc(Box::new(Control)))
            .collect::<Vec<_>>()
    });
    (result.unwrap(), owned, scope)
}

/// Builds `count` nodes for `owner` as [`built`] does and adopts them.
fn adopted(tree: &mut UiTree, owner: NodeId, count: usize) -> Vec<NodeId> {
    let (nodes, owned, scope) = built(tree, owner, count);
    tree.adopt_build(owner, owned, scope);
    nodes
}

/// An owner with an adopted build of a root over a part and one more child, linked in the visual
/// tree under the owner, and the reactive counts from before the build.
struct Adopted {
    tree: UiTree,
    owner: NodeId,
    root: NodeId,
    part: NodeId,
    extra: NodeId,
    baseline: LiveCounts,
}

fn adopted_tree() -> Adopted {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let [root, part, extra] = adopted(&mut tree, owner, 3)[..] else {
        unreachable!("three nodes were built");
    };
    tree.add_child(TreeKind::Visual, owner, root);
    tree.add_child(TreeKind::Visual, root, part);
    tree.add_child(TreeKind::Visual, root, extra);
    Adopted {
        tree,
        owner,
        root,
        part,
        extra,
        baseline,
    }
}

// A build cannot be adopted for an owner that is gone.
#[test]
fn adopt_build_panics_on_a_stale_owner() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (_, owned, scope) = built(&mut tree, owner, 1);
    tree.free(owner);

    let message = panic_message(|| tree.adopt_build(owner, owned, scope));

    assert!(message.contains("is not in the arena"), "{message}");
}

// Only the build of a closed scope can be adopted.
#[test]
fn adopt_build_panics_inside_a_scope() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (_, owned, scope) = built(&mut tree, owner, 1);

    let (result, _) = tree.build_owned(None, |tree| tree.adopt_build(owner, owned, scope));

    let message = message_of(result.unwrap_err());
    assert!(message.contains("a build scope is open"), "{message}");
    assert!(!tree.has_build(owner));
}

// An owner has one adopted build at a time.
#[test]
fn adopt_build_panics_with_an_existing_record() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    adopted(&mut tree, owner, 1);
    let (_, owned, scope) = built(&mut tree, owner, 1);

    let message = panic_message(|| tree.adopt_build(owner, owned, scope));

    assert!(
        message.contains("already has an adopted build"),
        "{message}"
    );
}

// An inner scope's nodes lie inside the outer scope's range, so once the outer build was adopted
// they are refused even for the inner scope's own owner.
#[test]
fn adopting_an_inner_build_after_its_outer_one_panics() {
    let mut tree = UiTree::new();
    let [first] = nodes(&mut tree);
    let (made, outer) = tree.build_owned(Some(first), |tree| {
        let [second] = nodes(tree);
        (second, tree.build_owned(Some(second), nodes::<1>).1)
    });
    let (second, inner) = made.unwrap();
    tree.adopt_build(first, outer, Scope::new_root());

    let message = panic_message(|| tree.adopt_build(second, inner, Scope::new_root()));

    assert!(
        message.contains("does not start after every build"),
        "{message}"
    );
    assert!(tree.has_build(first) && !tree.has_build(second));
}

// A build made in a scope with no owner cannot be adopted for an unrelated node.
#[test]
fn adopting_a_build_of_no_owner_panics() {
    let mut tree = UiTree::new();
    let [unrelated] = nodes(&mut tree);
    let (made, owned) = tree.build_owned(None, nodes::<1>);
    let [made] = made.unwrap();

    let message = panic_message(|| tree.adopt_build(unrelated, owned, Scope::new_root()));

    assert!(message.contains("was not made in a scope"), "{message}");
    assert!(!tree.has_build(unrelated));
    assert!(tree.contains(made));
    assert_eq!(tree.owner(made), None);
}

// An inner scope a part opened is not the build of an unrelated node, even when nothing was
// adopted before.
#[test]
fn adopting_a_build_another_node_owned_panics() {
    let mut tree = UiTree::new();
    let [control, unrelated] = nodes(&mut tree);
    let (inner, _) = tree.build_owned(Some(control), |tree| {
        let [part] = nodes(tree);
        tree.build_owned(Some(part), nodes::<1>).1
    });
    let inner = inner.unwrap();

    let message = panic_message(|| tree.adopt_build(unrelated, inner, Scope::new_root()));

    assert!(message.contains("was not made in a scope"), "{message}");
    assert!(!tree.has_build(unrelated));
}

// A refused build is discarded only by the owner its scope was opened with.
#[test]
fn discarding_a_build_of_another_owner_panics() {
    let mut tree = UiTree::new();
    let [control, unrelated] = nodes(&mut tree);
    let (made, owned, scope) = built(&mut tree, control, 2);

    let message = panic_message(|| tree.discard_build(unrelated, owned, scope));

    assert!(message.contains("was not made in a scope"), "{message}");
    assert!(made.iter().all(|&node| tree.contains(node)));
}

// A build made in one tree cannot be adopted in another, even for a node with the same id.
#[test]
fn adopting_a_build_made_in_another_tree_panics() {
    let (mut a, mut b) = (UiTree::new(), UiTree::new());
    let [owner_a] = nodes(&mut a);
    let (made, owned, scope) = built(&mut a, owner_a, 2);
    let [owner_b, other] = nodes(&mut b);
    assert_eq!(owner_a, owner_b);

    let message = panic_message(|| b.adopt_build(owner_b, owned, scope));

    assert!(message.contains("made in another tree"), "{message}");
    assert!(!b.has_build(owner_b));
    assert!(b.contains(owner_b) && b.contains(other));
    assert_eq!(b.len(), 2);
    assert!(made.iter().all(|&node| a.contains(node)));
}

// Nor can it be discarded there, where it would free the other tree's nodes.
#[test]
fn discarding_a_build_made_in_another_tree_panics() {
    let (mut a, mut b) = (UiTree::new(), UiTree::new());
    let [owner_a] = nodes(&mut a);
    let (made, owned, scope) = built(&mut a, owner_a, 2);
    let [owner_b, other] = nodes(&mut b);
    assert_eq!(owner_a, owner_b);

    let message = panic_message(|| b.discard_build(owner_b, owned, scope));

    assert!(message.contains("made in another tree"), "{message}");
    assert!(b.contains(owner_b) && b.contains(other));
    assert_eq!(b.len(), 2);
    assert!(made.iter().all(|&node| a.contains(node)));
}

// A tree that has built is still another tree: a build made in an older tree is refused there.
#[test]
fn adopting_a_build_made_in_another_tree_panics_after_the_receiver_built() {
    let (mut a, mut b) = (UiTree::new(), UiTree::new());
    let [owner_a] = nodes(&mut a);
    let (made, owned, scope) = built(&mut a, owner_a, 2);
    let [owner_b, other] = nodes(&mut b);
    let (result, _) = b.build_owned(None, |_| ());
    result.unwrap();
    assert_eq!(owner_a, owner_b);

    let message = panic_message(|| b.adopt_build(owner_b, owned, scope));

    assert!(message.contains("made in another tree"), "{message}");
    assert!(!b.has_build(owner_b));
    assert!(b.contains(owner_b) && b.contains(other));
    assert_eq!(b.len(), 2);
    assert!(made.iter().all(|&node| a.contains(node)));
}

// A node of a nested scope with no owner was not built for the build's owner: refused.
#[test]
fn adopting_a_build_with_a_node_of_no_owner_panics() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (_, outer) = tree.build_owned(Some(owner), |tree| {
        nodes::<1>(tree);
        tree.build_owned(None, nodes::<1>).1
    });
    let made = outer.as_slice().to_vec();

    let message = panic_message(|| tree.adopt_build(owner, outer, Scope::new_root()));

    assert!(message.contains("was not built for"), "{message}");
    assert!(!tree.has_build(owner));
    assert!(made.iter().all(|&node| tree.contains(node)));
}

// Nor is a node of a nested scope an unrelated live node owns.
#[test]
fn adopting_a_build_with_a_node_of_an_unrelated_owner_panics() {
    let mut tree = UiTree::new();
    let [owner, unrelated] = nodes(&mut tree);
    let (_, outer) = tree.build_owned(Some(owner), |tree| {
        nodes::<1>(tree);
        tree.build_owned(Some(unrelated), nodes::<1>).1
    });
    let made = outer.as_slice().to_vec();

    let message = panic_message(|| tree.adopt_build(owner, outer, Scope::new_root()));

    assert!(message.contains("was not built for"), "{message}");
    assert!(!tree.has_build(owner));
    assert!(made.iter().all(|&node| tree.contains(node)));
}

// A nested scope a created node owns is built for the build's owner, and a freed node is skipped.
#[test]
fn a_build_whose_nested_scope_a_created_node_owns_is_adopted_and_removed() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (nested, outer) = tree.build_owned(Some(owner), |tree| {
        let [part] = nodes(tree);
        let (nested, _) = tree.build_owned(Some(part), nodes::<1>);
        let [gone] = nodes(tree);
        tree.free(gone);
        nested.unwrap()[0]
    });
    let nested = nested.unwrap();

    tree.adopt_build(owner, outer, Scope::new_root());
    assert!(tree.has_build(owner));
    tree.free(nested);

    assert!(!tree.has_build(owner));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
}

// A node whose owner is an older node the build did not create is refused, though its chain of
// owners reaches the build's owner.
#[test]
fn adopting_a_build_with_a_node_an_older_unadopted_node_owns_panics() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (older, _) = tree.build_owned(Some(owner), nodes::<1>);
    let [older] = older.unwrap();
    let (_, second) = tree.build_owned(Some(owner), |tree| {
        nodes::<1>(tree);
        tree.build_owned(Some(older), |tree| {
            let [middle] = nodes(tree);
            tree.build_owned(Some(middle), nodes::<1>).1
        })
        .1
    });
    let made = second.as_slice().to_vec();

    let message = panic_message(|| tree.adopt_build(owner, second, Scope::new_root()));

    assert!(message.contains("was not built for"), "{message}");
    assert!(!tree.has_build(owner));
    assert!(tree.contains(older));
    assert!(made.iter().all(|&node| tree.contains(node)));
}

// A long sequential chain of nested scopes, each owned by the node before it, is one legal build.
#[test]
fn adopting_a_long_sequential_chain_checks_each_node_once() {
    const LENGTH: usize = 10_000;
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (last, outer) = tree.build_owned(Some(owner), |tree| {
        let [mut last] = nodes(tree);
        for _ in 0..LENGTH {
            let (next, _) = tree.build_owned(Some(last), nodes::<1>);
            [last] = next.unwrap();
        }
        last
    });
    let last = last.unwrap();

    tree.adopt_build(owner, outer, Scope::new_root());
    assert!(tree.has_build(owner));
    tree.free(last);

    assert!(!tree.has_build(owner));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
}

// A node of the build owns a nested scope whose node owns another: each owner is in the build.
#[test]
fn adopting_with_a_node_of_the_build_as_owner_needs_no_chain() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (_, outer) = tree.build_owned(Some(owner), |tree| {
        let [first] = nodes(tree);
        tree.build_owned(Some(first), |tree| {
            let [second] = nodes(tree);
            tree.build_owned(Some(second), nodes::<1>)
        })
    });

    tree.adopt_build(owner, outer, Scope::new_root());

    assert!(tree.has_build(owner));
}

// A build made later cannot be followed by one made earlier.
#[test]
fn adopting_builds_out_of_order_panics() {
    let mut tree = UiTree::new();
    let [first, second] = nodes(&mut tree);
    let (_, earlier, earlier_scope) = built(&mut tree, first, 1);
    let (_, later, later_scope) = built(&mut tree, second, 1);
    tree.adopt_build(second, later, later_scope);

    let message = panic_message(|| tree.adopt_build(first, earlier, earlier_scope));

    assert!(
        message.contains("does not start after every build"),
        "{message}"
    );
    assert!(!tree.has_build(first));
}

// Freeing a node of an adopted build removes the build before the call returns and queues its
// owner. The rest of the build is freed, and an app node under a remaining node is kept.
#[test]
fn a_free_of_a_node_of_an_adopted_build_removes_the_build() {
    let Adopted {
        mut tree,
        owner,
        root,
        part,
        extra,
        baseline,
    } = adopted_tree();
    let [app, below] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, extra, app);
    tree.add_child(TreeKind::Visual, app, below);
    assert!(tree.has_build(owner));
    assert!(!tree.dirty(owner).contains(Affects::TEMPLATE));

    tree.free(part);

    assert!(!tree.has_build(owner));
    assert!(tree.contains(owner));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(![root, part, extra].iter().any(|&node| tree.contains(node)));
    assert!(tree.contains(app) && tree.contains(below));
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, app), None);
    }
    assert_eq!(tree.parent(TreeKind::Visual, below), Some(app));
    assert_eq!(tree.children(TreeKind::Visual, owner).count(), 0);
    assert_eq!(live_counts(), baseline);
}

// `take` removes the build as `free` does.
#[test]
fn a_take_of_a_node_of_an_adopted_build_removes_the_build() {
    let Adopted {
        mut tree,
        owner,
        root,
        part,
        baseline,
        ..
    } = adopted_tree();

    drop(tree.take(root));

    assert!(!tree.has_build(owner));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(!tree.contains(part));
    assert_eq!(live_counts(), baseline);
}

// A node of a scope a part opened is made inside the build's scope, so it belongs to the build.
#[test]
fn a_free_of_a_node_of_a_nested_scope_removes_the_build() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let scope = Scope::new_root();
    let (result, owned) = tree.build_owned(Some(owner), |tree| {
        let _ = scope.run(|| Signal::new(0));
        let [part] = nodes(tree);
        let (nested, _) = tree.build_owned(Some(part), nodes::<1>);
        (part, nested.unwrap()[0])
    });
    let (part, nested) = result.unwrap();
    tree.adopt_build(owner, owned, scope);

    tree.free(nested);

    assert!(!tree.has_build(owner));
    assert!(!tree.contains(part));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
    assert_eq!(live_counts(), baseline);
}

// A node built for the owner after the adoption, and a node of no owner, are freed alone.
#[test]
fn a_free_outside_the_range_removes_nothing() {
    let Adopted {
        mut tree,
        owner,
        root,
        part,
        ..
    } = adopted_tree();
    let (later, _) = tree.build_owned(Some(part), nodes::<1>);
    let [later] = later.unwrap();
    let [stranger] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, part, later);

    tree.free(later);
    tree.free(stranger);

    assert!(tree.has_build(owner));
    assert!(!tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(tree.contains(root) && tree.contains(part));
    assert!(tree.damaged.is_empty());
}

// A free in a build scope can name only nodes the scope made, and neither finds nor drains a
// damaged build.
#[test]
fn a_free_inside_a_scope_removes_nothing() {
    let Adopted {
        mut tree,
        owner,
        root,
        ..
    } = adopted_tree();
    tree.damaged.push(owner);

    let (result, _) = tree.build_owned(Some(owner), |tree| {
        let [made] = nodes(tree);
        tree.free(made);
    });

    result.unwrap();
    assert!(tree.has_build(owner));
    assert!(tree.contains(root));
    assert_eq!(tree.damaged, [owner]);
}

// An owner that is itself freed in the call needs no removal: its record goes with it and its scope
// is disposed once every node is freed.
#[test]
fn a_free_that_includes_the_owner_queues_nothing() {
    let Adopted {
        mut tree,
        owner,
        root,
        baseline,
        ..
    } = adopted_tree();
    let [host] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, host, owner);

    tree.free(host);

    assert!(!tree.has_build(owner));
    assert!(!tree.contains(root));
    assert!(tree.damaged.is_empty());
    assert_eq!(tree.adopted_builds, 0);
    assert_eq!(live_counts(), baseline);
}

// Freeing the owner, taking it and dropping the tree each dispose the scope of its build.
#[test]
fn freeing_the_owner_disposes_the_scope() {
    let Adopted {
        mut tree,
        owner,
        baseline,
        ..
    } = adopted_tree();
    tree.free(owner);
    assert!(tree.is_empty());
    assert_eq!(tree.adopted_builds, 0);
    assert_eq!(live_counts(), baseline);

    let Adopted {
        mut tree,
        owner,
        baseline,
        ..
    } = adopted_tree();
    drop(tree.take(owner));
    assert!(tree.is_empty());
    assert_eq!(tree.adopted_builds, 0);
    assert_eq!(live_counts(), baseline);

    let Adopted { tree, baseline, .. } = adopted_tree();
    drop(tree);
    assert_eq!(live_counts(), baseline);
}

// A node made for a nested owner inside the outer build, and so in the outer build's range, damages
// the outer build even though the nested owner got a build of its own later.
#[test]
fn the_walk_passes_an_owner_whose_build_lacks_the_stamp() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let [outer] = nodes(&mut tree);
    let outer_scope = Scope::new_root();
    let (result, owned) = tree.build_owned(Some(outer), |tree| {
        let [inner] = nodes(tree);
        let (filled, _) = tree.build_owned(Some(inner), nodes::<1>);
        (inner, filled.unwrap()[0])
    });
    let (inner, filled) = result.unwrap();
    tree.adopt_build(outer, owned, outer_scope);
    adopted(&mut tree, inner, 1);

    tree.free(filled);

    assert!(!tree.has_build(outer));
    assert!(tree.dirty(outer).contains(Affects::TEMPLATE));
    assert!(!tree.contains(inner));
    assert!(!tree.has_build(inner));
    assert_eq!(live_counts().scopes, baseline.scopes);
}

// A node of a second adopted build under content built later for a part of the first goes when the
// first build is removed, and the one drain removes and queues both.
#[test]
fn one_drain_removes_every_build_the_removals_damage() {
    let Adopted {
        mut tree,
        owner,
        part,
        extra,
        baseline,
        ..
    } = adopted_tree();
    let [other] = nodes(&mut tree);
    let (content, _) = tree.build_owned(Some(part), nodes::<1>);
    let [content] = content.unwrap();
    let [leaf] = adopted(&mut tree, other, 1)[..] else {
        unreachable!("one node was built");
    };
    tree.add_child(TreeKind::Visual, part, content);
    tree.add_child(TreeKind::Visual, content, leaf);

    tree.free(extra);

    assert!(!tree.has_build(owner) && !tree.has_build(other));
    assert!(tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(tree.dirty(other).contains(Affects::TEMPLATE));
    assert!(!tree.contains(content) && !tree.contains(leaf));
    assert!(tree.damaged.is_empty());
    assert_eq!(live_counts(), baseline);
}

// Builds that each damage the next go in one flat drain: a chain this long would overflow the stack
// if each removal started a drain of its own.
#[test]
fn a_long_chain_of_damaged_builds_drains_without_recursion() {
    const LENGTH: usize = 20_000;
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let mut owners = Vec::with_capacity(LENGTH);
    let mut firsts = Vec::with_capacity(LENGTH);
    let mut seconds = Vec::with_capacity(LENGTH);
    let mut contents = Vec::with_capacity(LENGTH);
    for _ in 0..LENGTH {
        let [owner] = nodes(&mut tree);
        let [first, second] = adopted(&mut tree, owner, 2)[..] else {
            unreachable!("two nodes were built");
        };
        let (content, _) = tree.build_owned(Some(first), nodes::<1>);
        let [content] = content.unwrap();
        tree.add_child(TreeKind::Visual, first, content);
        owners.push(owner);
        firsts.push(first);
        seconds.push(second);
        contents.push(content);
    }
    for index in 1..LENGTH {
        tree.add_child(TreeKind::Visual, contents[index - 1], seconds[index]);
    }

    tree.free(firsts[0]);

    assert_eq!(tree.adopted_builds, 0);
    assert!(tree.damaged.is_empty());
    assert!(tree.dirty(owners[0]).contains(Affects::TEMPLATE));
    assert!(tree.dirty(owners[LENGTH - 1]).contains(Affects::TEMPLATE));
    assert_eq!(live_counts(), baseline);
}

// A removal asked for directly frees the build and queues nothing.
#[test]
fn remove_build_queues_nothing() {
    let Adopted {
        mut tree,
        owner,
        root,
        part,
        extra,
        baseline,
    } = adopted_tree();
    let [app] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, extra, app);

    assert!(tree.remove_build(owner));

    assert!(!tree.has_build(owner));
    assert!(![root, part, extra].iter().any(|&node| tree.contains(node)));
    assert!(tree.contains(app));
    assert_eq!(tree.parent(TreeKind::Visual, app), None);
    assert!(!tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(tree.damaged.is_empty());
    assert_eq!(live_counts(), baseline);
    assert!(!tree.remove_build(owner));
}

// A build that was never adopted goes the same way.
#[test]
fn discard_build_queues_nothing() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let [owner, app] = nodes(&mut tree);
    let (made, owned, scope) = built(&mut tree, owner, 2);
    tree.add_child(TreeKind::Visual, made[0], made[1]);
    tree.add_child(TreeKind::Visual, made[1], app);

    tree.discard_build(owner, owned, scope);

    assert!(!made.iter().any(|&node| tree.contains(node)));
    assert!(tree.contains(app));
    assert_eq!(tree.parent(TreeKind::Visual, app), None);
    assert!(!tree.dirty(owner).contains(Affects::TEMPLATE));
    assert!(tree.damaged.is_empty());
    assert_eq!(live_counts(), baseline);
}

// An owner with no build and a stale id have nothing to remove.
#[test]
fn remove_build_returns_false_for_no_record_and_a_stale_owner() {
    let mut tree = UiTree::new();
    let [bare, gone] = nodes(&mut tree);
    adopted(&mut tree, gone, 1);
    tree.free(gone);

    assert!(!tree.remove_build(bare));
    assert!(!tree.remove_build(gone));
    assert!(!tree.has_build(gone));
}

// A build cannot be removed while a scope is open.
#[test]
fn remove_build_inside_a_scope_panics() {
    let Adopted {
        mut tree, owner, ..
    } = adopted_tree();

    let (result, _) = tree.build_owned(None, |tree| tree.remove_build(owner));

    let message = message_of(result.unwrap_err());
    assert!(message.contains("a build scope is open"), "{message}");
    assert!(tree.has_build(owner));
}

// Nor can a refused build be discarded.
#[test]
fn discard_build_inside_a_scope_panics() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let (made, owned, scope) = built(&mut tree, owner, 1);

    let (result, _) = tree.build_owned(None, |tree| tree.discard_build(owner, owned, scope));

    let message = message_of(result.unwrap_err());
    assert!(message.contains("a build scope is open"), "{message}");
    assert!(tree.contains(made[0]));
}

/// A value that panics when it is dropped while armed.
struct Bomb(Rc<Cell<bool>>);

impl Drop for Bomb {
    fn drop(&mut self) {
        if self.0.get() {
            panic!("the scope cleanup failed");
        }
    }
}

// A panic in a drain does not stop the next free from removing a damaged build.
#[test]
fn a_free_after_a_panic_in_a_drain_still_removes_a_damaged_build() {
    let mut tree = UiTree::new();
    let [first, second] = nodes(&mut tree);
    let armed = Rc::new(Cell::new(true));
    let scope = Scope::new_root();
    let (result, owned) = tree.build_owned(Some(first), |tree| {
        let _ = scope.run(|| Signal::new(Bomb(Rc::clone(&armed))));
        nodes::<1>(tree)
    });
    let [doomed] = result.unwrap();
    tree.adopt_build(first, owned, scope);
    let [survivor] = adopted(&mut tree, second, 1)[..] else {
        unreachable!("one node was built");
    };

    let message = panic_message(|| tree.free(doomed));

    assert_eq!(message, "the scope cleanup failed");
    assert!(!tree.draining);
    armed.set(false);
    tree.free(survivor);
    assert!(!tree.has_build(second));
    assert!(tree.dirty(second).contains(Affects::TEMPLATE));
}
