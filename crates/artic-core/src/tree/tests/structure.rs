use super::nodes;
use crate::property::{Affects, AttachedKey, Inheritance};
use crate::tree::{TreeKind, UiTree};
use pretty_assertions::{assert_eq, assert_ne};

static DEPTH: AttachedKey<i32> =
    AttachedKey::new("Depth", Affects::LAYOUT, Inheritance::Replace, || 0);

// Linking in one tree or both changes the structure generation.
#[test]
fn links_change_the_structure_generation() {
    let mut tree = UiTree::new();
    let [panel, a, b, c] = nodes(&mut tree);

    let before = tree.structure_generation();
    tree.add_child(TreeKind::Logical, panel, a);
    assert_ne!(tree.structure_generation(), before);

    let before = tree.structure_generation();
    tree.insert_child(TreeKind::Visual, panel, 0, b);
    assert_ne!(tree.structure_generation(), before);

    let before = tree.structure_generation();
    tree.link_both(c, None, b).expect("a link both trees take");
    assert_ne!(tree.structure_generation(), before);
}

// Cutting a link changes the structure generation.
#[test]
fn cuts_change_the_structure_generation() {
    let mut tree = UiTree::new();
    let [panel, a, b] = nodes(&mut tree);
    tree.link_both(panel, None, b)
        .expect("a link both trees take");
    tree.add_child(TreeKind::Visual, a, panel);

    let before = tree.structure_generation();
    tree.unlink_both(panel, b).expect("b is the panel's child");
    assert_ne!(tree.structure_generation(), before);

    let before = tree.structure_generation();
    tree.detach(TreeKind::Visual, panel);
    assert_ne!(tree.structure_generation(), before);
}

// Allocating a node and freeing one, alone or with its subtree, change the structure generation.
#[test]
fn alloc_and_free_change_the_structure_generation() {
    let mut tree = UiTree::new();
    let [panel, child, grandchild] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, panel, child);
    tree.add_child(TreeKind::Visual, child, grandchild);

    let before = tree.structure_generation();
    let [loose] = nodes(&mut tree);
    assert_ne!(tree.structure_generation(), before);

    let before = tree.structure_generation();
    tree.free(loose);
    assert_ne!(tree.structure_generation(), before);

    let before = tree.structure_generation();
    tree.free(child);
    assert_ne!(tree.structure_generation(), before);
    assert!(!tree.contains(grandchild));
}

// Linking a child where it already is counts: the link is cut and made again.
#[test]
fn relinking_in_place_changes_the_structure_generation() {
    let mut tree = UiTree::new();
    let [panel, a] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, panel, a);

    let before = tree.structure_generation();
    tree.add_child(TreeKind::Logical, panel, a);
    assert_ne!(tree.structure_generation(), before);
}

// Edits that make or cut no link leave the structure generation as it was, an inherited attached
// value included.
#[test]
fn other_edits_leave_the_structure_generation() {
    let mut tree = UiTree::new();
    let [panel, a, b, loose] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, panel, a);
    tree.add_child(TreeKind::Logical, panel, a);
    let before = tree.structure_generation();

    tree.attached_property(panel, &DEPTH).set(2);
    tree.attached_property(a, &DEPTH);
    tree.mark_dirty(a, Affects::LAYOUT);
    tree.clear_dirty(a, Affects::LAYOUT);
    let _ = tree.get_mut(a);
    tree.detach(TreeKind::Logical, loose);
    tree.link_both(a, None, panel).expect_err("a cycle");
    tree.unlink_both(loose, b)
        .expect_err("b isn't loose's child");

    assert_eq!(tree.structure_generation(), before);
}

// A link made or cut under a root is reported to that root once.
#[test]
fn take_relinked_reports_a_link_under_the_root_once() {
    let mut tree = UiTree::new();
    let [root, parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, root, parent);
    assert!(tree.take_relinked(TreeKind::Visual, root));
    assert!(!tree.take_relinked(TreeKind::Visual, root));

    tree.add_child(TreeKind::Visual, parent, child);
    assert!(tree.take_relinked(TreeKind::Visual, root));
    tree.detach(TreeKind::Visual, child);
    assert!(tree.take_relinked(TreeKind::Visual, root));
    assert!(!tree.take_relinked(TreeKind::Visual, root));
}

// A link under one root stays for that root, and isn't reported to another.
#[test]
fn take_relinked_leaves_other_roots_links() {
    let mut tree = UiTree::new();
    let [first, second, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, second, child);

    assert!(!tree.take_relinked(TreeKind::Visual, first));
    assert!(tree.take_relinked(TreeKind::Visual, second));
}

// A link under no root, found by every root, is set aside, so later frames don't look at it.
#[test]
fn take_relinked_parks_a_link_under_no_root() {
    let mut tree = UiTree::new();
    let [root, parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, child);

    assert!(!tree.take_relinked(TreeKind::Visual, root));

    assert_eq!(
        tree.relinked[TreeKind::Visual as usize].iter_mut().count(),
        0
    );
}

// A root asking for the first time since the structure changed is told of the links other roots
// set aside.
#[test]
fn take_relinked_tells_a_new_root_what_others_set_aside() {
    let mut tree = UiTree::new();
    let [first, second, child, extra] = nodes(&mut tree);
    assert!(!tree.take_relinked(TreeKind::Visual, second));
    assert!(!tree.take_relinked(TreeKind::Visual, first));
    tree.add_child(TreeKind::Visual, second, child);
    tree.add_child(TreeKind::Visual, first, extra);

    assert!(tree.take_relinked(TreeKind::Visual, first));
    assert!(tree.take_relinked(TreeKind::Visual, second));
}

// A parent set aside and then freed doesn't hide the links of the node that reuses its slot.
#[test]
fn take_relinked_tells_of_a_link_under_a_node_in_a_freed_parents_slot() {
    let mut tree = UiTree::new();
    let [root, parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, child);
    assert!(!tree.take_relinked(TreeKind::Visual, root));
    tree.detach(TreeKind::Visual, child);
    tree.free(child);
    tree.free(parent);
    let [reused] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, root, reused);
    assert!(tree.take_relinked(TreeKind::Visual, root));
    let [grandchild] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, reused, grandchild);

    assert!(tree.take_relinked(TreeKind::Visual, root));
}

// A root asking in one tree leaves the links set aside in the other for that tree's roots.
#[test]
fn take_relinked_keeps_what_the_other_tree_set_aside() {
    let mut tree = UiTree::new();
    let [first, second, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, second, child);
    assert!(!tree.take_relinked(TreeKind::Logical, first));

    assert!(!tree.take_relinked(TreeKind::Visual, second));
    assert!(tree.take_relinked(TreeKind::Logical, second));
}

// Links in the other tree, new nodes and freeing a detached one aren't visual links.
#[test]
fn take_relinked_counts_only_its_trees_links() {
    let mut tree = UiTree::new();
    let [root, logical, detached] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, root, logical);
    let _ = nodes::<1>(&mut tree);
    tree.free(detached);

    assert!(!tree.take_relinked(TreeKind::Visual, root));
    assert!(tree.take_relinked(TreeKind::Logical, root));
}

// Freeing a node under the root cuts its link, which the root is told of.
#[test]
fn freeing_a_node_under_the_root_is_a_relink() {
    let mut tree = UiTree::new();
    let [root, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, root, child);
    tree.take_relinked(TreeKind::Visual, root);

    tree.free(child);

    assert!(tree.take_relinked(TreeKind::Visual, root));
}

// Taking a linked node out returns its object, frees its subtree and leaves its parent without it,
// as freeing it would.
#[test]
fn take_frees_the_subtree_and_detaches_the_node() {
    let mut tree = UiTree::new();
    let [panel, child, grandchild] = nodes(&mut tree);
    tree.add_child(TreeKind::Logical, panel, child);
    tree.add_child(TreeKind::Visual, panel, child);
    tree.add_child(TreeKind::Logical, child, grandchild);

    let object = tree.take(child);

    assert!(object.is::<super::Control>());
    assert!(!tree.contains(child) && !tree.contains(grandchild));
    for kind in TreeKind::ALL {
        assert_eq!(tree.children(kind, panel).count(), 0);
    }
}
