use super::{UiTree, nodes};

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
