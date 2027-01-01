use super::nodes;
use crate::tree::{TreeKind, UiTree};
use pretty_assertions::assert_eq;

// A visual link logs the child once, and taking the log empties it.
#[test]
fn a_visual_link_logs_the_child_once() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.add_child(TreeKind::Visual, parent, child);

    assert_eq!(tree.take_visual_links(), [child]);
    assert_eq!(tree.take_visual_links(), []);
}

// A child linked and moved many times is listed once.
#[test]
fn a_relink_logs_the_child_once() {
    let mut tree = UiTree::new();
    let [first, second, child] = nodes(&mut tree);

    tree.add_child(TreeKind::Visual, first, child);
    tree.add_child(TreeKind::Visual, second, child);
    tree.detach(TreeKind::Visual, child);
    tree.add_child(TreeKind::Visual, first, child);

    assert_eq!(tree.take_visual_links(), [child]);
}

// The log holds visual links only: a logical link logs nothing.
#[test]
fn a_logical_only_link_logs_nothing() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.add_child(TreeKind::Logical, parent, child);

    assert_eq!(tree.take_visual_links(), []);
}

// A child freed before the take is not returned, and the others still are.
#[test]
fn a_freed_child_is_not_returned() {
    let mut tree = UiTree::new();
    let [parent, gone, kept] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, gone);
    tree.add_child(TreeKind::Visual, parent, kept);

    tree.free(gone);

    assert_eq!(tree.take_visual_links(), [kept]);
}

// A node that reuses a freed node's slot replaces its entry, so only the new node is listed.
#[test]
fn a_node_reusing_a_freed_slot_replaces_its_entry() {
    let mut tree = UiTree::new();
    let [parent, gone] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, gone);
    tree.free(gone);
    let [reused] = nodes(&mut tree);

    tree.add_child(TreeKind::Visual, parent, reused);

    assert_eq!(tree.take_visual_links(), [reused]);
}

// `insert_child` logs the child it places.
#[test]
fn insert_child_logs_the_child() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.insert_child(TreeKind::Visual, parent, 0, child);

    assert_eq!(tree.take_visual_links(), [child]);
}

// `link` logs the child it links.
#[test]
fn link_logs_the_child() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.link(TreeKind::Visual, parent, None, child)
        .expect("a valid link");

    assert_eq!(tree.take_visual_links(), [child]);
}

// `link_both` links the visual tree too, so it logs the child once.
#[test]
fn link_both_logs_the_child() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);

    tree.link_both(parent, None, child).expect("a valid link");

    assert_eq!(tree.take_visual_links(), [child]);
}

// Cutting a visual link logs the child that left.
#[test]
fn detach_logs_the_child() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);
    tree.add_child(TreeKind::Visual, parent, child);
    tree.take_visual_links();

    tree.detach(TreeKind::Visual, child);

    assert_eq!(tree.take_visual_links(), [child]);
}

// `unlink_both` cuts the visual link too, so it logs the child that left.
#[test]
fn unlink_both_logs_the_child() {
    let mut tree = UiTree::new();
    let [parent, child] = nodes(&mut tree);
    tree.link_both(parent, None, child).expect("a valid link");
    tree.take_visual_links();

    tree.unlink_both(parent, child).expect("a child");

    assert_eq!(tree.take_visual_links(), [child]);
}

// A detach that finds no parent changes nothing, so it logs nothing.
#[test]
fn a_detach_with_no_parent_logs_nothing() {
    let mut tree = UiTree::new();
    let [child] = nodes(&mut tree);

    tree.detach(TreeKind::Visual, child);

    assert_eq!(tree.take_visual_links(), []);
}
