use super::{Control, nodes};
use crate::property::Affects;
use crate::tree::{LinkError, NodeId, TreeKind, UiTree};
use pretty_assertions::assert_eq;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Clears every node's dirty flags.
fn clean(tree: &mut UiTree, ids: &[NodeId]) {
    for id in ids {
        tree.clear_dirty(*id, Affects::LAYOUT | Affects::RENDER);
    }
}

/// Collects the children of `id` in the `kind` tree.
fn children(tree: &UiTree, kind: TreeKind, id: NodeId) -> Vec<NodeId> {
    tree.children(kind, id).collect()
}

// A node's logical and visual parents are set separately: a template part sits between a control
// and its content in the visual tree only.
#[test]
fn logical_and_visual_parents_are_independent() {
    let mut tree = UiTree::new();
    let [button, border, text] = nodes(&mut tree);

    tree.add_child(TreeKind::Logical, button, text);
    tree.add_child(TreeKind::Visual, button, border);
    tree.add_child(TreeKind::Visual, border, text);

    assert_eq!(tree.parent(TreeKind::Logical, text), Some(button));
    assert_eq!(tree.parent(TreeKind::Visual, text), Some(border));
    assert_eq!(tree.parent(TreeKind::Logical, border), None);
    assert_eq!(children(&tree, TreeKind::Logical, button), [text]);
    assert_eq!(children(&tree, TreeKind::Visual, button), [border]);
}

// Adding a node to a new parent removes it from its old parent's children in the same tree.
#[test]
fn reparent_removes_from_old_parent() {
    let mut tree = UiTree::new();
    let [old_parent, new_parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, old_parent, child);

    tree.add_child(TreeKind::Logical, new_parent, child);

    assert_eq!(children(&tree, TreeKind::Logical, old_parent), []);
    assert_eq!(children(&tree, TreeKind::Logical, new_parent), [child]);
    assert_eq!(tree.parent(TreeKind::Logical, child), Some(new_parent));
}

// `insert_child` places a child at its index, and moving a node within the same parent counts the
// index after it left its old place.
#[test]
fn insert_child_places_the_child_at_its_index() {
    let mut tree = UiTree::new();
    let [parent, a, b, c] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, a);
    tree.add_child(TreeKind::Visual, parent, b);

    tree.insert_child(TreeKind::Visual, parent, 1, c);
    assert_eq!(children(&tree, TreeKind::Visual, parent), [a, c, b]);

    tree.insert_child(TreeKind::Visual, parent, 0, b);
    assert_eq!(children(&tree, TreeKind::Visual, parent), [b, a, c]);
}

// `detach` cuts a node from its parent and returns the parent; a node without a parent gives
// `None`.
#[test]
fn detach_returns_the_former_parent() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, parent, child);

    assert_eq!(tree.detach(TreeKind::Logical, child), Some(parent));
    assert_eq!(tree.detach(TreeKind::Logical, child), None);
    assert_eq!(children(&tree, TreeKind::Logical, parent), []);
}

// A stale id has no children.
#[test]
fn stale_node_has_no_children() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, parent, child);

    tree.free(parent);

    assert_eq!(children(&tree, TreeKind::Logical, parent), []);
}

// A stale id doesn't reach the links of the node that reuses its slot: it has no children, while
// the new node has its own.
#[test]
fn stale_id_does_not_reach_the_node_in_its_slot() {
    let mut tree = UiTree::new();
    let [root, parent, child, other] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, parent, child);
    tree.free(parent);
    let reused = tree.alloc(Box::new(Control));
    tree.add_child(TreeKind::Logical, root, reused);
    tree.add_child(TreeKind::Logical, reused, other);

    assert_eq!(children(&tree, TreeKind::Logical, parent), []);
    assert_eq!(children(&tree, TreeKind::Logical, reused), [other]);
}

// Adding a stale node as a child panics.
#[test]
#[should_panic(expected = "is not in the arena")]
fn adding_a_stale_child_panics() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);
    tree.free(child);

    tree.add_child(TreeKind::Logical, parent, child);
}

// Inserting past the end of the child list panics.
#[test]
#[should_panic(expected = "child index 1 is out of range for 0 children")]
fn insert_past_the_end_panics() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.insert_child(TreeKind::Logical, parent, 1, child);
}

// A failed edit changes nothing: the child stays under its old parent when the new parent is stale
// or the index is out of range.
#[test]
fn failed_edit_leaves_the_tree_unchanged() {
    let mut tree = UiTree::new();
    let [parent, child, stale] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, parent, child);
    tree.free(stale);

    let stale_parent = catch_unwind(AssertUnwindSafe(|| {
        tree.add_child(TreeKind::Logical, stale, child)
    }));
    let past_the_end = catch_unwind(AssertUnwindSafe(|| {
        tree.insert_child(TreeKind::Logical, parent, 2, child)
    }));

    assert!(stale_parent.is_err() && past_the_end.is_err());
    assert_eq!(tree.parent(TreeKind::Logical, child), Some(parent));
    assert_eq!(children(&tree, TreeKind::Logical, parent), [child]);
}

// `ancestors` walks from the parent up to the root, in one tree only.
#[test]
fn ancestors_walk_up_to_the_root() {
    let mut tree = UiTree::new();
    let [root, middle, leaf] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.add_child(TreeKind::Logical, middle, leaf);

    assert_eq!(
        tree.ancestors(TreeKind::Logical, leaf).collect::<Vec<_>>(),
        [middle, root]
    );
    assert_eq!(tree.ancestors(TreeKind::Visual, leaf).count(), 0);
}

// A node is within itself and its ancestors, and not within a sibling, a descendant, a tree it
// isn't linked in, or anything once freed.
#[test]
fn a_node_is_within_its_ancestors() {
    let mut tree = UiTree::new();
    let [root, a, b] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, root, a);
    tree.add_child(TreeKind::Visual, root, b);

    assert!(tree.is_within(TreeKind::Visual, a, root));
    assert!(tree.is_within(TreeKind::Visual, root, root));
    assert!(!tree.is_within(TreeKind::Visual, a, b));
    assert!(!tree.is_within(TreeKind::Visual, root, a));
    assert!(!tree.is_within(TreeKind::Logical, a, root));
    tree.free(a);
    assert!(!tree.is_within(TreeKind::Visual, a, root));
}

// Adding a node under itself or under one of its descendants is rejected, and the tree is left as
// it was.
#[test]
fn cycle_insert_is_rejected() {
    let mut tree = UiTree::new();
    let [root, middle, leaf] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.add_child(TreeKind::Logical, middle, leaf);

    let under_itself = catch_unwind(AssertUnwindSafe(|| {
        tree.add_child(TreeKind::Logical, middle, middle)
    }));
    let under_descendant = catch_unwind(AssertUnwindSafe(|| {
        tree.insert_child(TreeKind::Logical, leaf, 0, root)
    }));

    assert!(under_itself.is_err() && under_descendant.is_err());
    assert_eq!(tree.parent(TreeKind::Logical, middle), Some(root));
    assert_eq!(tree.parent(TreeKind::Logical, root), None);
    assert_eq!(children(&tree, TreeKind::Logical, leaf), []);
}

// Every link method refuses a cycle across trees before changing either hierarchy.
#[test]
fn a_cycle_through_both_trees_is_refused() {
    use TreeKind::{Logical, Visual};
    let paths: &[&[&[TreeKind]]] = &[
        &[&[Logical]],
        &[&[Visual], &[Logical]],
        &[&[Logical, Visual], &[Logical]],
        &[&[Logical], &[Visual], &[Logical]],
    ];
    for &path in paths {
        let mut tree = UiTree::new();
        let ids: Vec<_> = (0..=path.len()).map(|_| nodes::<1>(&mut tree)[0]).collect();
        let child = ids[0];
        let parent = *ids.last().unwrap();
        for (edge, &kinds) in ids.windows(2).zip(path) {
            for &kind in kinds {
                tree.add_child(kind, edge[0], edge[1]);
            }
        }
        let snapshot = |tree: &UiTree| {
            ids.iter()
                .map(|&id| {
                    TreeKind::ALL.map(|kind| (tree.parent(kind, id), children(tree, kind, id)))
                })
                .collect::<Vec<_>>()
        };
        let before = snapshot(&tree);
        let generation = tree.structure_generation();
        assert_eq!(
            tree.link(Visual, parent, None, child),
            Err(LinkError::Cycle {
                tree: Visual,
                parent,
                child
            })
        );
        assert_eq!(
            tree.link_both(parent, None, child),
            Err(LinkError::Cycle {
                tree: Logical,
                parent,
                child
            })
        );
        for insert in [false, true] {
            let panic = catch_unwind(AssertUnwindSafe(|| {
                if insert {
                    tree.insert_child(Visual, parent, 0, child);
                } else {
                    tree.add_child(Visual, parent, child);
                }
            }))
            .expect_err("a link that closes a cycle must panic");
            assert_eq!(
                panic.downcast_ref::<String>().unwrap(),
                &format!(
                    "adding node {child:?} under {parent:?} in the Visual tree would create a \
                    cycle through the logical and visual trees"
                )
            );
        }
        assert_eq!(snapshot(&tree), before);
        assert_eq!(tree.structure_generation(), generation);
    }
}

// A visual reparent can leave a logical parent in place when both paths join at the control.
#[test]
fn moving_content_between_presenters_preserves_its_logical_parent() {
    let mut tree = UiTree::new();
    let [control, old, new, content] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, control, content);
    for presenter in [old, new] {
        tree.add_child(TreeKind::Visual, control, presenter);
        tree.link(TreeKind::Visual, presenter, None, content)
            .unwrap();
        assert_eq!(tree.parent(TreeKind::Logical, content), Some(control));
        assert_eq!(tree.parent(TreeKind::Visual, content), Some(presenter));
    }
    assert!(children(&tree, TreeKind::Visual, old).is_empty());
}

// The upward walk follows a single chain even where the parent links change trees or agree.
#[test]
fn reaches_up_follows_one_chain() {
    let mut tree = UiTree::new();
    let [root, logical, visual, leaf, other] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, logical);
    tree.add_child(TreeKind::Visual, logical, visual);
    tree.link_both(visual, None, leaf).unwrap();
    assert!(tree.reaches_up(leaf, root));
    assert!(tree.reaches_up(leaf, leaf));
    assert!(!tree.reaches_up(leaf, other));
}

// Both parents are reachable where paths diverge, and rejoining paths can be exhausted.
#[test]
fn reaches_up_follows_both_parents_of_a_diamond() {
    let mut tree = UiTree::new();
    let [root, left, right, leaf, other] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, left);
    tree.add_child(TreeKind::Visual, root, right);
    tree.add_child(TreeKind::Logical, left, leaf);
    tree.add_child(TreeKind::Visual, right, leaf);
    for ancestor in [root, left, right] {
        assert!(tree.reaches_up(leaf, ancestor));
    }
    assert!(!tree.reaches_up(leaf, other));
}

/// Builds the ladder upward so construction only links nodes with no ancestors yet.
fn ladder(tree: &mut UiTree, rungs: usize) -> (NodeId, Vec<NodeId>) {
    let [deepest] = nodes(tree);
    let mut joint = deepest;
    let mut ancestors = vec![deepest];
    for _ in 0..rungs {
        let [logical, visual, above] = nodes(tree);
        tree.add_child(TreeKind::Logical, logical, joint);
        tree.add_child(TreeKind::Visual, visual, joint);
        tree.add_child(TreeKind::Logical, above, logical);
        tree.add_child(TreeKind::Visual, above, visual);
        ancestors.extend([logical, visual, above]);
        joint = above;
    }
    (deepest, ancestors)
}

// The marks for a finished check name exactly the ancestors of its proposed parent.
#[test]
fn a_link_marks_only_the_ladder_ancestors() {
    let mut tree = UiTree::new();
    let (parent, ancestors) = ladder(&mut tree, 3);
    let [child, other] = nodes(&mut tree);
    tree.check_link(TreeKind::Logical, parent, None, child)
        .unwrap();
    for node in ancestors {
        assert_eq!(tree.walk_marks[node.0.index()], tree.walk_epoch);
    }
    for node in [child, other] {
        assert_ne!(tree.walk_marks[node.0.index()], tree.walk_epoch);
    }
}

// Each joint can be reached along both sides of every rung below it.
#[test]
fn a_link_finishes_under_a_64_rung_ladder() {
    let mut tree = UiTree::new();
    let (parent, _) = ladder(&mut tree, 64);
    let [child] = nodes(&mut tree);
    tree.link(TreeKind::Visual, parent, None, child).unwrap();
    assert_eq!(tree.parent(TreeKind::Visual, child), Some(parent));
}

// Old marks must be cleared before their epoch can be used for another check.
#[test]
fn an_epoch_wrap_preserves_cycle_and_chain_checks() {
    let mut tree = UiTree::new();
    let [root, presenter, parent, child, other] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, parent);
    tree.add_child(TreeKind::Visual, root, presenter);
    tree.add_child(TreeKind::Visual, presenter, parent);
    let cycle = Err(LinkError::Cycle {
        tree: TreeKind::Visual,
        parent,
        child: root,
    });
    assert_eq!(tree.check_link(TreeKind::Visual, parent, None, root), cycle);
    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, None, child),
        Ok(())
    );

    tree.walk_epoch = 0;
    tree.check_link(TreeKind::Logical, parent, None, other)
        .unwrap();
    tree.walk_epoch = u32::MAX;
    assert_eq!(tree.check_link(TreeKind::Visual, parent, None, root), cycle);
    assert_eq!(tree.walk_epoch, 1);
    assert_eq!(tree.walk_marks[root.0.index()], 0);
    assert_eq!(tree.walk_marks[parent.0.index()], 1);
    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, None, child),
        Ok(())
    );
}

// Linking under a root checks for a self-link without starting a marked walk.
#[test]
fn a_parentless_link_keeps_the_epoch() {
    let mut tree = UiTree::new();
    let [root, child] = nodes(&mut tree);
    let before = tree.walk_epoch;
    tree.link_both(root, None, child).unwrap();
    assert_eq!(tree.walk_epoch, before);
    assert_eq!(
        tree.link(TreeKind::Visual, root, None, root),
        Err(LinkError::Cycle {
            tree: TreeKind::Visual,
            parent: root,
            child: root
        })
    );
    assert_eq!(tree.walk_epoch, before);
}

// Shared and single parents are both steps on one chain.
#[test]
fn a_single_chain_link_keeps_the_epoch() {
    let mut tree = UiTree::new();
    let [root, middle, parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.link_both(middle, None, parent).unwrap();
    let before = tree.walk_epoch;
    tree.link_both(parent, None, child).unwrap();
    assert_eq!(tree.walk_epoch, before);
}

// A link below templated content marks from the content's two parents onward.
#[test]
fn only_the_branch_and_its_ancestors_get_the_new_epoch() {
    let mut tree = UiTree::new();
    let [control, presenter, content, below, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, control, presenter);
    tree.add_child(TreeKind::Logical, control, content);
    tree.add_child(TreeKind::Visual, presenter, content);
    tree.link_both(content, None, below).unwrap();
    let before = tree.walk_epoch;
    tree.link_both(below, None, child).unwrap();
    assert_eq!(tree.walk_epoch, before + 1);
    for node in [content, presenter, control] {
        assert_eq!(tree.walk_marks[node.0.index()], tree.walk_epoch);
    }
    for node in [below, child] {
        assert_ne!(tree.walk_marks[node.0.index()], tree.walk_epoch);
    }
}

// Holes below a live ancestor's slot still count when a branching walk sizes its marks.
#[test]
fn the_first_branch_sizes_marks_for_all_slots() {
    let mut tree = UiTree::new();
    let [unused, child, joint, left, newest] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, left, joint);
    tree.add_child(TreeKind::Visual, newest, joint);
    tree.free(unused);
    assert!(tree.walk_marks.is_empty());
    assert!(tree.len() <= newest.0.index());
    tree.link_both(joint, None, child).unwrap();
    assert_eq!(tree.walk_marks.len(), newest.0.index() + 1);
    assert_eq!(tree.walk_marks[newest.0.index()], tree.walk_epoch);
}

// The cycle panic names both nodes and the tree.
#[test]
#[should_panic(
    expected = "in the Visual tree would create a cycle through the logical and visual trees"
)]
fn cycle_panic_names_the_tree() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);

    tree.add_child(TreeKind::Visual, node, node);
}

// `descendants` yields a subtree in pre-order, and each tree follows its own links.
#[test]
fn descendants_preorder() {
    let mut tree = UiTree::new();
    let [a, b, c, d, e] = nodes(&mut tree);
    // Logical: a(b(c, d), e)
    tree.add_child(TreeKind::Logical, a, b);
    tree.add_child(TreeKind::Logical, b, c);
    tree.add_child(TreeKind::Logical, b, d);
    tree.add_child(TreeKind::Logical, a, e);
    // Visual: a(e(d, b(c)))
    tree.add_child(TreeKind::Visual, a, e);
    tree.add_child(TreeKind::Visual, e, d);
    tree.add_child(TreeKind::Visual, e, b);
    tree.add_child(TreeKind::Visual, b, c);

    assert_eq!(
        tree.descendants(TreeKind::Logical, a).collect::<Vec<_>>(),
        [b, c, d, e]
    );
    assert_eq!(
        tree.descendants(TreeKind::Visual, a).collect::<Vec<_>>(),
        [e, d, b, c]
    );
    assert_eq!(tree.descendants(TreeKind::Logical, c).count(), 0);
}

// Freeing a control frees its logical content and the visual-only parts of its template, and
// nothing else.
#[test]
fn free_frees_all_descendants() {
    let mut tree = UiTree::new();
    let [panel, button, border, presenter, text, sibling] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, panel, button);
    tree.add_child(TreeKind::Logical, panel, sibling);
    tree.add_child(TreeKind::Logical, button, text);
    tree.add_child(TreeKind::Visual, panel, button);
    tree.add_child(TreeKind::Visual, button, border);
    tree.add_child(TreeKind::Visual, border, presenter);
    tree.add_child(TreeKind::Visual, presenter, text);

    tree.free(button);

    assert_eq!(tree.len(), 2);
    assert!(tree.contains(panel) && tree.contains(sibling));
    assert_eq!(children(&tree, TreeKind::Logical, panel), [sibling]);
    assert_eq!(children(&tree, TreeKind::Visual, panel), []);
}

// A node inside the subtree in one tree but under an outside parent in the other is freed, and the
// outside parent stops listing it.
#[test]
fn free_detaches_nodes_from_outside_parents() {
    let mut tree = UiTree::new();
    let [owner, popup_root, content] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, owner, content);
    tree.add_child(TreeKind::Visual, popup_root, content);

    tree.free(owner);

    assert!(!tree.contains(content));
    assert_eq!(children(&tree, TreeKind::Visual, popup_root), []);
    assert_eq!(tree.len(), 1);
}

// Freeing a root frees the whole tree.
#[test]
fn free_of_a_root_empties_the_arena() {
    let mut tree = UiTree::new();
    let [root, a, b] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, a);
    tree.add_child(TreeKind::Visual, a, b);

    tree.free(root);

    assert!(tree.is_empty());
}

// Adding, moving or removing a visual child marks the parent for layout; logical edits don't.
#[test]
fn visual_edits_mark_the_parent_for_layout() {
    let mut tree = UiTree::new();
    let ids = nodes::<3>(&mut tree);
    let [panel, other, child] = ids[..] else {
        unreachable!()
    };
    clean(&mut tree, &ids);

    tree.add_child(TreeKind::Logical, panel, child);
    assert_eq!(
        tree.dirty(panel),
        Affects::NONE,
        "logical edits leave layout alone"
    );

    tree.add_child(TreeKind::Visual, panel, child);
    assert_eq!(tree.dirty(panel), Affects::LAYOUT);

    clean(&mut tree, &ids);
    tree.add_child(TreeKind::Visual, other, child);
    assert_eq!(
        (tree.dirty(panel), tree.dirty(other)),
        (Affects::LAYOUT, Affects::LAYOUT),
        "both parents of a move"
    );

    clean(&mut tree, &ids);
    tree.detach(TreeKind::Visual, child);
    assert_eq!(tree.dirty(other), Affects::LAYOUT);
}

// `check_link` reports, without changing anything, each case `add_child` and `insert_child` panic
// on.
#[test]
fn check_link_reports_without_changing_anything() {
    let mut tree = UiTree::new();
    let [parent, child, stale] = nodes(&mut tree);
    tree.free(stale);
    tree.add_child(TreeKind::Visual, parent, child);

    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, None, child),
        Ok(())
    );
    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, None, stale),
        Err(LinkError::NotInTree(stale))
    );
    assert_eq!(
        tree.check_link(TreeKind::Visual, child, None, parent),
        Err(LinkError::Cycle {
            tree: TreeKind::Visual,
            parent: child,
            child: parent
        })
    );
    assert_eq!(
        tree.check_link(TreeKind::Logical, parent, Some(1), child),
        Err(LinkError::IndexOutOfRange { index: 1, len: 0 })
    );
    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, Some(0), child),
        Ok(())
    );
    assert_eq!(children(&tree, TreeKind::Visual, parent), [child]);
}

// A child moving within its own parent doesn't count itself: with it gone there is one index
// fewer, so its own position past the end is out of range.
#[test]
fn check_link_counts_the_children_without_the_child_itself() {
    let mut tree = UiTree::new();
    let [parent, first, second] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, first);
    tree.add_child(TreeKind::Visual, parent, second);

    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, Some(1), first),
        Ok(())
    );
    assert_eq!(
        tree.check_link(TreeKind::Visual, parent, Some(2), first),
        Err(LinkError::IndexOutOfRange { index: 2, len: 1 })
    );
}

// Freeing a node frees its children and cuts it from its parent, so no live node names it.
#[test]
fn free_detaches_and_frees_the_subtree() {
    let mut tree = UiTree::new();
    let [root, parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, parent);
    tree.add_child(TreeKind::Logical, parent, child);

    tree.free(parent);

    assert!(!tree.contains(child));
    assert_eq!(children(&tree, TreeKind::Logical, root), []);
}

// Freeing a stale id is a bug, as using one anywhere else in the tree is.
#[test]
#[should_panic(expected = "is not in the arena")]
fn free_of_a_stale_id_panics() {
    let mut tree = UiTree::new();
    let [node] = nodes(&mut tree);
    tree.free(node);

    tree.free(node);
}

// `TreeKind::ALL` names both trees, logical first.
#[test]
fn tree_kind_all_lists_logical_then_visual() {
    assert_eq!(TreeKind::ALL, [TreeKind::Logical, TreeKind::Visual]);
}

// `link` places a child in one tree and leaves the other alone; a link it refuses changes nothing.
#[test]
fn link_places_in_one_tree_and_refuses_a_cycle() {
    let mut tree = UiTree::new();
    let [block, bold, run] = nodes(&mut tree);

    tree.link(TreeKind::Logical, block, None, bold)
        .expect("a free node links");
    tree.link(TreeKind::Logical, block, Some(0), run)
        .expect("an index in range links");

    assert_eq!(children(&tree, TreeKind::Logical, block), [run, bold]);
    assert_eq!(children(&tree, TreeKind::Visual, block), []);
    assert_eq!(
        tree.link(TreeKind::Logical, bold, None, block),
        Err(LinkError::Cycle {
            tree: TreeKind::Logical,
            parent: bold,
            child: block
        })
    );
    assert_eq!(
        tree.link(TreeKind::Logical, bold, Some(1), run),
        Err(LinkError::IndexOutOfRange { index: 1, len: 0 })
    );
    assert_eq!(children(&tree, TreeKind::Logical, block), [run, bold]);
}

/// The nodes of `ids`, as a set.
fn set(ids: &[NodeId]) -> HashSet<NodeId> {
    ids.iter().copied().collect()
}

// `subtree` holds a node and every node below it in the logical tree.
#[test]
fn subtree_follows_a_logical_chain() {
    let mut tree = UiTree::new();
    let [root, child, grandchild, outside] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, child);
    tree.add_child(TreeKind::Logical, child, grandchild);
    tree.add_child(TreeKind::Logical, outside, root);

    assert_eq!(tree.subtree(root), set(&[root, child, grandchild]));
}

// `subtree` holds a node and every node below it in the visual tree.
#[test]
fn subtree_follows_a_visual_chain() {
    let mut tree = UiTree::new();
    let [root, child, grandchild, outside] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, root, child);
    tree.add_child(TreeKind::Visual, child, grandchild);
    tree.add_child(TreeKind::Visual, outside, root);

    assert_eq!(tree.subtree(root), set(&[root, child, grandchild]));
}

// `subtree` follows a chain that changes trees, a logical link then a visual one and the reverse.
#[test]
fn subtree_follows_a_chain_through_both_trees() {
    let mut tree = UiTree::new();
    let [root, logical, under_logical, visual, under_visual] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, logical);
    tree.add_child(TreeKind::Visual, logical, under_logical);
    tree.add_child(TreeKind::Visual, root, visual);
    tree.add_child(TreeKind::Logical, visual, under_visual);

    assert_eq!(
        tree.subtree(root),
        set(&[root, logical, under_logical, visual, under_visual])
    );
}

// A node linked under a different parent in each tree, both inside the subtree, is in it once.
#[test]
fn subtree_holds_a_node_with_two_parents_once() {
    let mut tree = UiTree::new();
    let [root, first, second, shared] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, first);
    tree.add_child(TreeKind::Logical, root, second);
    tree.add_child(TreeKind::Logical, first, shared);
    tree.add_child(TreeKind::Visual, second, shared);

    assert_eq!(tree.subtree(root), set(&[root, first, second, shared]));
}

// A node the tree no longer holds has an empty subtree.
#[test]
fn subtree_of_a_stale_id_is_empty() {
    let mut tree = UiTree::new();
    let [freed] = nodes(&mut tree);
    tree.free(freed);

    assert_eq!(tree.subtree(freed), HashSet::new());
}

/// A tree of the chains above, with a node outside them linked in both trees: its nodes.
fn chains(tree: &mut UiTree) -> [NodeId; 9] {
    let all @ [
        root,
        logical,
        under_logical,
        visual,
        under_visual,
        shared,
        other,
        outside,
        popup,
    ] = nodes(tree);
    tree.add_child(TreeKind::Logical, outside, root);
    tree.add_child(TreeKind::Logical, root, logical);
    tree.add_child(TreeKind::Visual, logical, under_logical);
    tree.add_child(TreeKind::Visual, root, visual);
    tree.add_child(TreeKind::Logical, visual, under_visual);
    tree.add_child(TreeKind::Logical, under_logical, shared);
    tree.add_child(TreeKind::Visual, under_visual, shared);
    tree.add_child(TreeKind::Logical, outside, other);
    tree.add_child(TreeKind::Visual, popup, under_visual);
    all
}

// For every node of a tree that mixes both trees, `subtree` is exactly the set `free` removes.
#[test]
fn subtree_is_what_free_removes() {
    for index in 0..9 {
        let mut tree = UiTree::new();
        let all = chains(&mut tree);
        let reached = tree.subtree(all[index]);

        tree.free(all[index]);

        let removed: HashSet<NodeId> = all
            .into_iter()
            .filter(|node| !tree.contains(*node))
            .collect();
        assert_eq!(reached, removed, "node {index}");
    }
}
