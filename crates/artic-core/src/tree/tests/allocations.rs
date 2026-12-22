use super::{UiTree, nodes};
use std::panic::{AssertUnwindSafe, catch_unwind};

// The call returns its result alongside the ids it allocated, in order.
#[test]
fn record_allocations_lists_the_nodes_f_creates() {
    let mut tree = UiTree::new();
    let [before] = nodes(&mut tree);

    let (created, recorded) = tree.record_allocations(nodes::<3>);

    assert_eq!(recorded, created);
    assert!(!recorded.contains(&before));
}

// The inner record starts at its own call and leaves its ids in the outer one.
#[test]
fn nested_records_each_hold_the_inner_ids() {
    let mut tree = UiTree::new();

    let (created, outer) = tree.record_allocations(|tree| {
        let [first] = nodes(tree);
        let ([second, third], inner) = tree.record_allocations(nodes::<2>);
        assert_eq!(inner, [second, third]);
        let [last] = nodes(tree);
        [first, second, third, last]
    });

    assert_eq!(outer, created);
}

// A reused slot does not make the id in the record live again.
#[test]
fn a_node_freed_inside_f_is_listed_and_stale() {
    let mut tree = UiTree::new();

    let (freed, recorded) = tree.record_allocations(|tree| {
        let [node] = nodes(tree);
        tree.free(node);
        node
    });
    let [replacement] = nodes(&mut tree);

    assert_eq!(recorded, [freed]);
    assert!(!tree.contains(freed));
    assert!(tree.contains(replacement));
}

// Unwinding closes the record before the next unrecorded allocation.
#[test]
fn a_panic_in_f_closes_its_record() {
    let mut tree = UiTree::new();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        tree.record_allocations(|tree| {
            nodes::<1>(tree);
            panic!("factory failed");
        });
    }))
    .unwrap_err();

    assert_eq!(panic.downcast_ref::<&str>(), Some(&"factory failed"));
    nodes::<1>(&mut tree);
    assert!(tree.allocation_log.is_empty());
    assert!(tree.record_starts.is_empty());
    let (created, recorded) = tree.record_allocations(nodes::<1>);
    assert_eq!(recorded, created);
}
