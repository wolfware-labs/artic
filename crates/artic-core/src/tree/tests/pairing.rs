use super::{Control, nodes};
use crate::testing::{EQUAL_WORK_LIMIT, EQUAL_WORK_PAIRS, equal_work_ratio};
use crate::tree::{LinkError, NodeId, TreeKind, UiTree};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence::WithSource;

/// Makes `parents` parents with no properties and links `children` new children to each through
/// `link_both`, after one edit to a single tree elsewhere, then checks that every parent holds them
/// in both trees.
fn link_children(parents: usize, children: usize) {
    let mut tree = UiTree::new();
    let [other, inline] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, other, inline);
    let parents: Vec<NodeId> = (0..parents)
        .map(|_| tree.alloc(Box::new(Control)))
        .collect();
    for parent in &parents {
        for _ in 0..children {
            let child = tree.alloc(Box::new(Control));
            tree.link_both(*parent, None, child).unwrap();
        }
    }
    for (parent, kind) in parents
        .iter()
        .flat_map(|p| TreeKind::ALL.map(|kind| (p, kind)))
    {
        assert_eq!(tree.children(kind, *parent).count(), children);
    }
}

// Linking the children of a parent through `link_both` costs work linear in their number: all of
// them under one parent take less than the equal-work limit times as long as the same number under
// 16 parents.
#[test]
fn linking_children_costs_the_same_under_one_parent_as_under_many() {
    const CHILDREN: usize = 65_536;
    const PARENTS: usize = 16;
    let ratio = equal_work_ratio(
        EQUAL_WORK_PAIRS,
        || link_children(1, CHILDREN),
        || link_children(PARENTS, CHILDREN / PARENTS),
    );
    assert!(
        ratio < EQUAL_WORK_LIMIT,
        "one parent over {PARENTS} took {ratio:.2} times as long"
    );
}

// A child that a one-tree edit moved out of a parent whose lists matched leaves that parent's
// lists apart, even when a later one-tree edit gives them the same length.
#[test]
fn a_child_moved_out_of_a_paired_parent_by_a_one_tree_edit_is_noticed() {
    let mut tree = UiTree::new();
    let [parent, other, moved, added] = nodes(&mut tree);
    tree.link_both(parent, None, moved).unwrap();
    assert_eq!(tree.shared_children(parent), Ok(vec![moved]));

    tree.link(TreeKind::Logical, other, None, moved).unwrap();
    tree.link(TreeKind::Logical, parent, None, added).unwrap();

    assert_eq!(
        tree.link_both(parent, None, other),
        Err(LinkError::ChildrenDiffer { parent })
    );
    assert_eq!(
        tree.shared_children(parent),
        Err(LinkError::ChildrenDiffer { parent })
    );
}

// A link into a parent in one tree counts as a one-tree edit, so two such links, one in each
// tree, leave a parent whose lists have the same length and differ, and the next both-tree link
// refuses it.
#[test]
fn a_one_tree_link_of_a_parentless_node_makes_the_next_both_tree_link_refuse() {
    let mut tree = UiTree::new();
    let [parent, a, logical, visual, d] = nodes(&mut tree);
    tree.link_both(parent, None, a).unwrap();

    tree.link(TreeKind::Logical, parent, None, logical).unwrap();
    tree.link(TreeKind::Visual, parent, None, visual).unwrap();

    assert_eq!(
        tree.link_both(parent, None, d),
        Err(LinkError::ChildrenDiffer { parent })
    );
}

/// How many nodes the sequences work on, few enough that edits meet on the same parents.
const NODES: usize = 6;

/// An edit of the links, with the nodes it names as positions in the sequence's node list.
#[derive(Clone, Debug)]
enum Edit {
    Link {
        visual: bool,
        parent: usize,
        index: Option<usize>,
        child: usize,
    },
    LinkBoth {
        parent: usize,
        index: Option<usize>,
        child: usize,
    },
    UnlinkBoth {
        parent: usize,
        child: usize,
    },
    LinkParentless {
        visual: bool,
        parent: usize,
        child: usize,
    },
    Detach {
        visual: bool,
        node: usize,
    },
    Free {
        node: usize,
    },
}

fn edit() -> impl Strategy<Value = Edit> {
    let node = || 0..NODES;
    let index = || prop::option::of(0..3usize);
    prop_oneof![
        (any::<bool>(), node(), index(), node()).prop_map(|(visual, parent, index, child)| {
            Edit::Link {
                visual,
                parent,
                index,
                child,
            }
        }),
        (node(), index(), node()).prop_map(|(parent, index, child)| Edit::LinkBoth {
            parent,
            index,
            child
        }),
        (node(), node()).prop_map(|(parent, child)| Edit::UnlinkBoth { parent, child }),
        (any::<bool>(), node(), node()).prop_map(|(visual, parent, child)| Edit::LinkParentless {
            visual,
            parent,
            child,
        }),
        (any::<bool>(), node()).prop_map(|(visual, node)| Edit::Detach { visual, node }),
        node().prop_map(|node| Edit::Free { node }),
    ]
}

fn kind(visual: bool) -> TreeKind {
    if visual {
        TreeKind::Visual
    } else {
        TreeKind::Logical
    }
}

/// Applies `edit` to the nodes of `tree` that are still alive and that it names, and checks that a
/// both-tree edit is refused for differing children exactly when the lists differ.
fn apply(tree: &mut UiTree, ids: &[NodeId], edit: &Edit) -> Result<(), TestCaseError> {
    let differ = |tree: &UiTree, parent| tree.shared_children(parent).is_err();
    match *edit {
        Edit::Link {
            visual,
            parent,
            index,
            child,
        } if tree.contains(ids[parent]) && tree.contains(ids[child]) => {
            let _ = tree.link(kind(visual), ids[parent], index, ids[child]);
        }
        Edit::LinkBoth {
            parent,
            index,
            child,
        } if tree.contains(ids[parent]) && tree.contains(ids[child]) => {
            let parent = ids[parent];
            let differed = differ(tree, parent);
            let refused = tree.link_both(parent, index, ids[child])
                == Err(LinkError::ChildrenDiffer { parent });
            prop_assert_eq!(refused, differed);
        }
        Edit::UnlinkBoth { parent, child }
            if tree.contains(ids[parent]) && tree.contains(ids[child]) =>
        {
            let parent = ids[parent];
            let differed = differ(tree, parent);
            let refused =
                tree.unlink_both(parent, ids[child]) == Err(LinkError::ChildrenDiffer { parent });
            prop_assert_eq!(refused, differed);
        }
        Edit::LinkParentless {
            visual,
            parent,
            child,
        } if tree.contains(ids[parent])
            && tree.contains(ids[child])
            && TreeKind::ALL
                .iter()
                .all(|&t| tree.parent(t, ids[child]).is_none()) =>
        {
            let _ = tree.link(kind(visual), ids[parent], None, ids[child]);
        }
        Edit::Detach { visual, node } if tree.contains(ids[node]) => {
            tree.detach(kind(visual), ids[node]);
        }
        Edit::Free { node } if tree.contains(ids[node]) => tree.free(ids[node]),
        _ => {}
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    // Each both-tree edit is refused exactly when the parent's two lists differ, whatever mix of
    // one-tree and both-tree edits left the cache as it is; nothing else touches the cache.
    #[test]
    fn a_both_tree_edit_is_refused_exactly_when_the_lists_differ(
        edits in prop::collection::vec(edit(), 0..=32),
    ) {
        let mut tree = UiTree::new();
        let ids: [NodeId; NODES] = nodes(&mut tree);
        for edit in &edits {
            apply(&mut tree, &ids, edit)?;
        }
    }
}

// Edits that give the same child up or take it in at the same parent in both trees leave the count
// of one-tree edits as it was, so a parent found paired stays so: a link, an unlink, a move to
// another parent and a free of a child both trees hold at one parent.
#[test]
fn edits_to_both_trees_at_once_do_not_count_as_one_tree_edits() {
    let mut tree = UiTree::new();
    let [parent, other, a, b, c] = nodes(&mut tree);
    tree.link_both(parent, None, a).unwrap();
    let counted = tree.one_sided;

    tree.link_both(parent, None, b).unwrap();
    tree.link_both(parent, None, c).unwrap();
    tree.unlink_both(parent, a).unwrap();
    tree.link_both(other, None, b).unwrap();
    tree.free(c);

    assert_eq!(tree.one_sided, counted);
}

// An edit to one tree counts, so does the free of a child that the two trees hold at different
// parents, which cuts it from each tree on its own.
#[test]
fn edits_to_one_tree_count() {
    let mut tree = UiTree::new();
    let [logical, visual, child, other] = nodes(&mut tree);
    let counted = tree.one_sided;
    tree.add_child(TreeKind::Logical, logical, child);
    tree.add_child(TreeKind::Visual, visual, child);
    assert_eq!(tree.one_sided, counted + 2);

    tree.free(child);

    assert_eq!(tree.one_sided, counted + 4);
    tree.detach(TreeKind::Logical, other);
    assert_eq!(tree.one_sided, counted + 4);
}
