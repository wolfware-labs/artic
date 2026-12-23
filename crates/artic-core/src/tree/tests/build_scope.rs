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

// Each slot of a tree pays for its stamp and its owner, and no more than this.
#[test]
fn a_slot_costs_sixteen_bytes() {
    assert_eq!(size_of::<BuildSlot>(), 16);
}
