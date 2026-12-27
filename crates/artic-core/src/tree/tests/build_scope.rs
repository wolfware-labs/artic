use super::{UiTree, nodes};
use crate::tree::{BuildSlot, NodeId, TreeKind};

// The call returns its outcome alongside the ids it allocated, in order.
#[test]
fn a_scope_lists_what_it_creates() {
    let mut tree = UiTree::new();
    let [before] = nodes(&mut tree);

    let (result, owned) = tree.build_owned(None, nodes::<3>);

    assert_eq!(owned.as_slice(), result.unwrap());
    assert_eq!(owned.len(), 3);
    assert!(!owned.is_empty());
    assert!(!owned.as_slice().contains(&before));
}

// The inner scope lists its own ids, and the outer one lists them too.
#[test]
fn nested_scopes_each_own_the_inner_nodes() {
    let mut tree = UiTree::new();

    let (result, outer) = tree.build_owned(None, |tree| {
        let [first] = nodes(tree);
        let (inner_result, inner) = tree.build_owned(None, nodes::<2>);
        let [second, third] = inner_result.unwrap();
        assert_eq!(inner.as_slice(), [second, third]);
        let [last] = nodes(tree);
        [first, second, third, last]
    });

    assert_eq!(outer.as_slice(), result.unwrap());
}

// A reused slot does not make the id in the list live again.
#[test]
fn a_freed_node_in_a_scope_is_listed_and_stale() {
    let mut tree = UiTree::new();

    let (result, owned) = tree.build_owned(None, |tree| {
        let [node] = nodes(tree);
        tree.free(node);
        node
    });
    let freed = result.unwrap();
    let [replacement] = nodes(&mut tree);

    assert_eq!(owned.as_slice(), [freed]);
    assert!(!tree.contains(freed));
    assert!(tree.contains(replacement));
}

// Unwinding closes the scope, and the caller gets the payload and what was created.
#[test]
fn a_panic_in_a_scope_closes_it_and_returns_the_payload() {
    let mut tree = UiTree::new();

    let (result, owned) = tree.build_owned(None, |tree| {
        nodes::<1>(tree);
        panic!("factory failed");
    });

    let payload = result.unwrap_err();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"factory failed"));
    assert_eq!(owned.len(), 1);
    let [outside] = nodes(&mut tree);
    assert_eq!(tree.owner(outside), None);
    let (result, owned) = tree.build_owned(None, nodes::<1>);
    assert_eq!(owned.as_slice(), result.unwrap());
}

// The innermost scope's owner is recorded, and it outlives the scope.
#[test]
fn owner_names_the_innermost_scope() {
    let mut tree = UiTree::new();
    let [outer_owner, inner_owner] = nodes(&mut tree);

    let (result, _) = tree.build_owned(Some(outer_owner), |tree| {
        let [first] = nodes(tree);
        let (inner, _) = tree.build_owned(Some(inner_owner), nodes::<1>);
        let [second] = inner.unwrap();
        let [third] = nodes(tree);
        [first, second, third]
    });
    let [first, second, third] = result.unwrap();

    assert_eq!(tree.owner(first), Some(outer_owner));
    assert_eq!(tree.owner(second), Some(inner_owner));
    assert_eq!(tree.owner(third), Some(outer_owner));
}

// A node made outside any scope, a scope with no owner and a freed node name no owner.
#[test]
fn owner_is_none_outside_a_scope_and_for_a_stale_id() {
    let mut tree = UiTree::new();
    let [owner, outside] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), |tree| {
        let [owned] = nodes(tree);
        owned
    });
    let owned = result.unwrap();
    let (anonymous, _) = tree.build_owned(None, nodes::<1>);
    let [anonymous] = anonymous.unwrap();
    assert_eq!(tree.owner(owned), Some(owner));

    tree.free(owned);
    let [reused] = nodes(&mut tree);

    assert_eq!(tree.owner(outside), None);
    assert_eq!(tree.owner(anonymous), None);
    assert_eq!(tree.owner(owned), None);
    assert_eq!(tree.owner(reused), None);
    assert_eq!(tree.owner(owner), None);
}

/// The two older nodes a write may name: `root` over `foreign`, which has one child.
#[derive(Clone, Copy)]
struct Older {
    root: NodeId,
    foreign: NodeId,
}

/// What the guard's panic says when a write names `node`.
fn refusal(node: NodeId) -> String {
    format!("structural write names {node:?}, which the open build scope did not create")
}

/// Runs `write` in a scope beside one node the scope creates, which `write` gets with the older
/// nodes, and checks that it panicked and left the older nodes, linked in both trees before the
/// scope opened, and the tree's generation as they were. Returns the older nodes and the panic's
/// message.
fn refused(write: impl FnOnce(&mut UiTree, NodeId, Older)) -> (Older, String) {
    let mut tree = UiTree::new();
    let [root, foreign, below] = nodes(&mut tree);
    tree.link_both(root, None, foreign).unwrap();
    tree.link_both(foreign, None, below).unwrap();
    let older = Older { root, foreign };
    let mut before = 0;

    let (result, _) = tree.build_owned(None, |tree| {
        let [created] = nodes(tree);
        before = tree.structure_generation();
        write(tree, created, older);
    });

    let payload = result.unwrap_err();
    let message = payload.downcast_ref::<String>().cloned().unwrap();
    assert_eq!(tree.structure_generation(), before);
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, root), None);
        assert_eq!(tree.parent(kind, foreign), Some(root));
        assert_eq!(tree.parent(kind, below), Some(foreign));
        assert_eq!(tree.children(kind, root).collect::<Vec<_>>(), [foreign]);
        assert_eq!(tree.children(kind, foreign).collect::<Vec<_>>(), [below]);
        assert_eq!(tree.children(kind, below).count(), 0);
    }
    assert!(
        [root, foreign, below]
            .iter()
            .all(|&node| tree.contains(node))
    );
    (older, message)
}

// A parent the scope did not create is refused before anything links.
#[test]
fn add_child_outside_the_scope_panics() {
    let (older, message) = refused(|tree, created, older| {
        tree.add_child(TreeKind::Logical, older.foreign, created);
    });

    assert_eq!(message, refusal(older.foreign));
}

// The same refusal for an insert at an index.
#[test]
fn insert_child_outside_the_scope_panics() {
    let (older, message) = refused(|tree, created, older| {
        tree.insert_child(TreeKind::Visual, older.foreign, 0, created);
    });

    assert_eq!(message, refusal(older.foreign));
}

// The fallible link panics too, instead of returning an error the caller may drop.
#[test]
fn link_outside_the_scope_panics() {
    let (older, message) = refused(|tree, created, older| {
        let _ = tree.link(TreeKind::Logical, older.foreign, None, created);
    });

    assert_eq!(message, refusal(older.foreign));
}

// A child the scope did not create is refused in both trees before either changes.
#[test]
fn link_both_outside_the_scope_panics() {
    let (older, message) = refused(|tree, created, older| {
        let _ = tree.link_both(created, None, older.foreign);
    });

    assert_eq!(message, refusal(older.foreign));
}

// Cutting an older link is refused.
#[test]
fn unlink_both_outside_the_scope_panics() {
    let (older, message) = refused(|tree, _, older| {
        let _ = tree.unlink_both(older.root, older.foreign);
    });

    assert_eq!(message, refusal(older.foreign));
}

// Detaching an older node leaves it where it was.
#[test]
fn detach_outside_the_scope_panics() {
    let (older, message) = refused(|tree, _, older| {
        tree.detach(TreeKind::Visual, older.foreign);
    });

    assert_eq!(message, refusal(older.foreign));
}

// Freeing an older node frees nothing, its subtree included.
#[test]
fn free_outside_the_scope_panics() {
    let (older, message) = refused(|tree, _, older| tree.free(older.foreign));

    assert_eq!(message, refusal(older.foreign));
}

// Taking an older node takes nothing.
#[test]
fn take_outside_the_scope_panics() {
    let (older, message) = refused(|tree, _, older| drop(tree.take(older.foreign)));

    assert_eq!(message, refusal(older.foreign));
}

// Moving an older node under a created parent would adopt it, so it stays under its own parent.
#[test]
fn moving_an_older_node_under_a_created_one_panics() {
    let (older, message) = refused(|tree, created, older| {
        tree.add_child(TreeKind::Logical, created, older.foreign);
    });

    assert_eq!(message, refusal(older.foreign));
}

// An inner scope may write only what it created, not what the outer scope did.
#[test]
fn an_inner_scope_refuses_a_node_of_the_outer_scope() {
    let mut tree = UiTree::new();

    let (result, _) = tree.build_owned(None, |tree| {
        let [outer] = nodes(tree);
        let (inner, _) = tree.build_owned(None, |tree| {
            let [created] = nodes(tree);
            tree.add_child(TreeKind::Logical, created, outer);
        });
        (outer, inner.unwrap_err())
    });

    let (outer, payload) = result.unwrap();
    assert_eq!(payload.downcast_ref::<String>(), Some(&refusal(outer)));
    assert_eq!(tree.parent(TreeKind::Logical, outer), None);
}

// Every public write goes through on nodes the scope created.
#[test]
fn writes_to_created_nodes_pass() {
    let mut tree = UiTree::new();

    let (result, _) = tree.build_owned(None, |tree| {
        let [parent, first, second, third, shared, fourth] = nodes(tree);
        tree.add_child(TreeKind::Logical, parent, first);
        tree.insert_child(TreeKind::Logical, parent, 0, second);
        tree.link(TreeKind::Visual, parent, None, third).unwrap();
        tree.link_both(shared, None, fourth).unwrap();
        tree.unlink_both(shared, fourth).unwrap();
        assert_eq!(tree.detach(TreeKind::Logical, first), Some(parent));
        tree.free(second);
        drop(tree.take(third));
        [parent, first, second, third, fourth]
    });

    let [parent, first, second, third, fourth] = result.unwrap();
    assert!(tree.contains(first) && tree.contains(fourth));
    assert!(!tree.contains(second) && !tree.contains(third));
    assert_eq!(tree.parent(TreeKind::Logical, first), None);
    assert_eq!(tree.parent(TreeKind::Visual, fourth), None);
    assert_eq!(tree.children(TreeKind::Logical, parent).count(), 0);
    assert_eq!(tree.children(TreeKind::Visual, parent).count(), 0);
}

// Freeing an owner frees the nodes it owns and their subtrees wherever they are linked, and leaves
// the node they hung under.
#[test]
fn freeing_an_owner_frees_the_nodes_it_owns_wherever_they_are() {
    let mut tree = UiTree::new();
    let [owner, unrelated, child] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), nodes::<1>);
    let [owned] = result.unwrap();
    tree.add_child(TreeKind::Visual, owned, child);
    tree.add_child(TreeKind::Visual, unrelated, owned);

    tree.free(owner);

    assert!(!tree.contains(owned) && !tree.contains(child) && !tree.contains(owner));
    assert!(tree.contains(unrelated));
    assert_eq!(tree.children(TreeKind::Visual, unrelated).count(), 0);
}

// A node an owned node owns goes too, at any depth, and a node owned by an owned node that sits
// outside the owner's subtree is found through that one.
#[test]
fn freeing_an_owner_frees_what_its_owned_nodes_own() {
    let mut tree = UiTree::new();
    let [owner, unrelated, below] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), nodes::<1>);
    let [middle] = result.unwrap();
    let (result, _) = tree.build_owned(Some(middle), nodes::<1>);
    let [last] = result.unwrap();
    tree.add_child(TreeKind::Visual, last, below);
    tree.add_child(TreeKind::Visual, unrelated, last);

    tree.free(owner);

    for node in [owner, middle, last, below] {
        assert!(!tree.contains(node));
    }
    assert!(tree.contains(unrelated));
    assert_eq!(tree.children(TreeKind::Visual, unrelated).count(), 0);
}

// A part cut out of what an owner built, and linked under an unrelated node, goes with the owner.
#[test]
fn a_part_cut_from_what_the_owner_built_goes_with_it() {
    let mut tree = UiTree::new();
    let [owner, unrelated] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), |tree| {
        let [root, part] = nodes(tree);
        tree.add_child(TreeKind::Visual, root, part);
        [root, part]
    });
    let [root, part] = result.unwrap();
    tree.add_child(TreeKind::Visual, owner, root);
    tree.detach(TreeKind::Visual, part);
    tree.add_child(TreeKind::Visual, unrelated, part);

    tree.free(owner);

    assert!(!tree.contains(root) && !tree.contains(part));
    assert!(tree.contains(unrelated));
    assert_eq!(tree.children(TreeKind::Visual, unrelated).count(), 0);
}

// A part moved with `add_child` from what the owner built to an unrelated node, with no detach,
// goes with the owner too.
#[test]
fn a_part_moved_from_what_the_owner_built_goes_with_it() {
    let mut tree = UiTree::new();
    let [owner, unrelated] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), |tree| {
        let [root, part] = nodes(tree);
        tree.add_child(TreeKind::Visual, root, part);
        [root, part]
    });
    let [root, part] = result.unwrap();
    tree.add_child(TreeKind::Visual, owner, root);
    tree.add_child(TreeKind::Visual, unrelated, part);

    tree.free(owner);

    assert!(!tree.contains(root) && !tree.contains(part));
    assert_eq!(tree.children(TreeKind::Visual, unrelated).count(), 0);
}

// A root an owner built is linked under a node of another tree and never cut, as a popup's root is,
// and goes with its owner.
#[test]
fn a_node_built_outside_its_owner_goes_with_it() {
    let mut tree = UiTree::new();
    let [owner, other_root, below] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), nodes::<2>);
    let [popup, content] = result.unwrap();
    tree.add_child(TreeKind::Visual, popup, content);
    tree.add_child(TreeKind::Visual, other_root, popup);
    tree.add_child(TreeKind::Visual, content, below);

    tree.free(owner);

    for node in [owner, popup, content, below] {
        assert!(!tree.contains(node));
    }
    assert!(tree.contains(other_root));
    assert_eq!(tree.children(TreeKind::Visual, other_root).count(), 0);
}

// A freed owned node leaves a stale entry in its owner's list, and a node later allocated in its
// slot is never taken for it when the owner goes.
#[test]
fn a_stale_entry_never_frees_a_node_in_its_slot() {
    let mut tree = UiTree::new();
    let [owner, other] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(owner), nodes::<1>);
    let [first] = result.unwrap();
    tree.free(first);
    let (result, _) = tree.build_owned(Some(other), nodes::<1>);
    let [reused] = result.unwrap();
    let [plain] = nodes(&mut tree);

    tree.free(owner);

    assert!(tree.contains(reused) && tree.contains(plain) && tree.contains(other));
}

// Replacing what an owner built many times keeps its list at a node or two.
#[test]
fn replacing_what_an_owner_built_keeps_its_list_bounded() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    let mut previous = None;
    for _ in 0..50 {
        let (result, _) = tree.build_owned(Some(owner), nodes::<1>);
        let [root] = result.unwrap();
        if let Some(previous) = previous.replace(root) {
            tree.free(previous);
        }
    }

    assert!(
        tree.owned_roots
            .get(owner.0)
            .is_some_and(|list| list.len() <= 2)
    );
    tree.free(owner);
    assert!(tree.is_empty());
}

/// How a node `x` of the outer scope hangs under a node `y` of a nested scope.
#[derive(Clone, Copy, Debug)]
struct Setup {
    /// Whether the nested scope builds `y` before the outer scope allocates `x`.
    nested_first: bool,
    /// The tree the link is made in.
    tree: TreeKind,
    /// Whether the nested scope has an owner.
    nested_owned: bool,
}

// A node of the outer scope linked under a node a nested scope built, in one tree only, is out of
// reach of the outer owner's other nodes, so freeing the outer owner must still free it.
#[test]
fn freeing_an_owner_frees_a_node_linked_under_another_owners_build() {
    for nested_first in [true, false] {
        for tree_kind in TreeKind::ALL {
            for nested_owned in [true, false] {
                let setup = Setup {
                    nested_first,
                    tree: tree_kind,
                    nested_owned,
                };
                let mut tree = UiTree::new();
                let [outer, nested] = nodes(&mut tree);
                let (result, _) = tree.build_owned(Some(outer), |tree| {
                    let build = |tree: &mut UiTree| {
                        let owner = setup.nested_owned.then_some(nested);
                        let (result, _) = tree.build_owned(owner, nodes::<1>);
                        let [y] = result.unwrap();
                        y
                    };
                    let (x, y);
                    if setup.nested_first {
                        y = build(tree);
                        [x] = nodes(tree);
                    } else {
                        [x] = nodes(tree);
                        y = build(tree);
                    }
                    tree.add_child(setup.tree, y, x);
                    (x, y)
                });
                let (x, y) = result.unwrap();

                tree.free(outer);

                assert!(!tree.contains(x), "{setup:?}");
                assert!(tree.contains(y), "{setup:?}");
                assert_eq!(tree.children(setup.tree, y).count(), 0, "{setup:?}");
            }
        }
    }
}

// A node of a nested scope linked only logically under a node of the outer scope is out of reach of
// its own owner's other nodes, so freeing that owner frees it and leaves the outer node.
#[test]
fn freeing_a_nested_owner_frees_a_node_linked_under_the_outer_build() {
    let mut tree = UiTree::new();
    let [outer, nested] = nodes(&mut tree);
    let (result, _) = tree.build_owned(Some(outer), |tree| {
        let [x] = nodes(tree);
        let (result, _) = tree.build_owned(Some(nested), nodes::<1>);
        let [y] = result.unwrap();
        tree.add_child(TreeKind::Logical, x, y);
        (x, y)
    });
    let (x, y) = result.unwrap();

    tree.free(nested);

    assert!(!tree.contains(y));
    assert!(tree.contains(x));
    assert_eq!(tree.children(TreeKind::Logical, x).count(), 0);
}

/// How many entries `owner`'s list holds.
fn list_len(tree: &UiTree, owner: NodeId) -> usize {
    tree.owned_roots.get(owner.0).map_or(0, |list| list.len())
}

// An owner that records many roots while a few stay live keeps a list within twice its live roots,
// and freeing it frees every live one. The base code prunes on every push, so this passes there
// too; the mutants and the scale benches show its strength.
#[test]
fn an_owner_list_stays_within_twice_its_live_roots() {
    const LIVE: usize = 4;
    let mut tree = UiTree::new();
    let [owner, unrelated] = nodes(&mut tree);
    let mut live: Vec<NodeId> = Vec::new();
    let mut widest = 0;
    for round in 0..200 {
        let (result, _) = tree.build_owned(Some(owner), nodes::<1>);
        let [root] = result.unwrap();
        live.push(root);
        if live.len() > LIVE {
            tree.free(live.remove(round % live.len()));
        }
        for &node in &live {
            tree.add_child(TreeKind::Visual, unrelated, node);
            tree.detach(TreeKind::Visual, node);
            widest = widest.max(list_len(&tree, owner));
        }
        widest = widest.max(list_len(&tree, owner));
    }

    assert!(widest <= 2 * (LIVE + 1) + 1, "the list grew to {widest}");
    let kept = live.clone();
    tree.free(owner);
    assert!(kept.iter().all(|node| !tree.contains(*node)));
    assert!(tree.contains(unrelated));
}

// The count of owners that hold a list returns to zero once every owner is freed, in either order,
// for an owner built inside another owner's instance.
#[test]
fn the_owner_count_returns_to_zero_when_every_owner_is_freed() {
    for outer_first in [true, false] {
        let mut tree = UiTree::new();
        let [outer] = nodes(&mut tree);
        let (result, _) = tree.build_owned(Some(outer), |tree| {
            let (result, _) = tree.build_owned(None, nodes::<1>);
            let [inner] = result.unwrap();
            let (built, _) = tree.build_owned(Some(inner), nodes::<1>);
            built.unwrap();
            inner
        });
        let inner = result.unwrap();
        let (built, _) = tree.build_owned(Some(outer), nodes::<1>);
        built.unwrap();
        assert_eq!(tree.owners_with_roots, 2);

        let order = if outer_first {
            [outer, inner]
        } else {
            [inner, outer]
        };
        for owner in order {
            if tree.contains(owner) {
                tree.free(owner);
            }
        }

        assert_eq!(tree.owners_with_roots, 0);
        assert!(tree.owned_roots.get(outer.0).is_none());
        assert!(tree.owned_roots.get(inner.0).is_none());
    }
}

// A scope for a freed owner panics before it opens, so a later scope has none and nothing stays
// open.
#[test]
fn a_scope_for_a_freed_owner_panics_before_it_opens() {
    let mut tree = UiTree::new();
    let [owner] = nodes(&mut tree);
    tree.free(owner);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drop(tree.build_owned(Some(owner), nodes::<1>));
    }));

    assert!(result.is_err());
    let (built, _) = tree.build_owned(None, nodes::<1>);
    let [node] = built.unwrap();
    assert_eq!(tree.owner(node), None);
    assert!(tree.owned_roots.get(owner.0).is_none());
}

// Each slot of a tree pays for its stamp and its owner, and no more than this.
#[test]
fn a_slot_costs_sixteen_bytes() {
    assert_eq!(size_of::<BuildSlot>(), 16);
}
