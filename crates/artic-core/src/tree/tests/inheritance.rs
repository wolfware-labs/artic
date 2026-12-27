use crate::Object;
use crate::property::{
    Affects, AnyProperty, AttachedKey, Inheritance, Precedence, Property, PropertyKey,
    PropertyVisitor, inherit,
};
use crate::reactive::{Scope, effect, subscriber_count};
use crate::tree::{NodeId, TreeKind, UiTree};
use pretty_assertions::assert_eq;
use std::cell::Cell;
use std::rc::Rc;

static FONT_SIZE: PropertyKey<i32> =
    PropertyKey::new("FontSize", Affects::LAYOUT, Inheritance::Replace);
static WIDTH: PropertyKey<i32> = PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
static ENABLED: PropertyKey<bool> = PropertyKey::new(
    "Enabled",
    Affects::RENDER,
    Inheritance::Combine(inherit::and),
);

static ACCENT: AttachedKey<i32> =
    AttachedKey::new("Accent", Affects::RENDER, Inheritance::Replace, || 0);

/// A root node with an inheritable font size.
#[derive(Debug)]
struct Window {
    font_size: Property<i32>,
}

impl Object for Window {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.font_size);
    }
}

/// A container without a font size, which inheritance passes through.
#[derive(Debug)]
struct StackPanel;

impl Object for StackPanel {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

/// A leaf with an inheritable font size and a width that doesn't inherit.
#[derive(Debug)]
struct TextBlock {
    font_size: Property<i32>,
    width: Property<i32>,
}

impl Object for TextBlock {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.font_size);
        visitor.visit(&self.width);
    }
}

/// A node whose enabled flag combines with its ancestors'.
#[derive(Debug)]
struct Toggle {
    enabled: Property<bool>,
}

impl Object for Toggle {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.enabled);
    }
}

/// Allocates a toggle with `enabled` set locally.
fn new_toggle(tree: &mut UiTree, enabled: bool) -> (NodeId, Property<bool>) {
    let property = Property::new(&ENABLED, true);
    property.set(enabled);
    (tree.alloc(Box::new(Toggle { enabled: property })), property)
}

/// Allocates a window with `font_size` set locally.
fn new_window(tree: &mut UiTree, font_size: i32) -> (NodeId, Property<i32>) {
    let property = Property::new(&FONT_SIZE, 0);
    property.set(font_size);
    (
        tree.alloc(Box::new(Window {
            font_size: property,
        })),
        property,
    )
}

/// Allocates a text block with nothing set, and returns its font size and width.
fn new_text_block(tree: &mut UiTree) -> (NodeId, Property<i32>, Property<i32>) {
    let font_size = Property::new(&FONT_SIZE, 10);
    let width = Property::new(&WIDTH, 100);
    (
        tree.alloc(Box::new(TextBlock { font_size, width })),
        font_size,
        width,
    )
}

// An inheritable value set on a window reaches a text block two logical levels down, through a
// container type that doesn't have the property.
#[test]
fn inherited_value_flows_from_logical_ancestor() {
    let mut tree = UiTree::new();
    let (window, window_font_size) = new_window(&mut tree, 20);
    let panel = tree.alloc(Box::new(StackPanel));
    let (text, font_size, _) = new_text_block(&mut tree);

    tree.add_child(TreeKind::Logical, window, panel);
    tree.add_child(TreeKind::Logical, panel, text);

    assert_eq!(font_size.get(), 20);
    assert_eq!(font_size.effective_source(), Precedence::Inherited);
    window_font_size.set(24);
    assert_eq!(font_size.get(), 24);
}

// A node with its own value hides the inherited one, for itself and for everything below it.
#[test]
fn local_value_blocks_inheritance() {
    let mut tree = UiTree::new();
    let (window, window_font_size) = new_window(&mut tree, 20);
    let (border, border_font_size, _) = new_text_block(&mut tree);
    let (text, font_size, _) = new_text_block(&mut tree);
    border_font_size.set(12);
    tree.add_child(TreeKind::Logical, window, border);
    tree.add_child(TreeKind::Logical, border, text);
    tree.clear_dirty(text, Affects::LAYOUT | Affects::RENDER);

    window_font_size.set(30);

    assert_eq!(font_size.get(), 12);
    assert_eq!(tree.dirty(text), Affects::NONE);
}

// A change on an ancestor marks dirty every node that inherits it.
#[test]
fn inherited_change_marks_inheriting_nodes_dirty() {
    let mut tree = UiTree::new();
    let (window, window_font_size) = new_window(&mut tree, 20);
    let panel = tree.alloc(Box::new(StackPanel));
    let (text, _, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, window, panel);
    tree.add_child(TreeKind::Logical, panel, text);
    tree.clear_dirty(text, Affects::LAYOUT | Affects::RENDER);

    window_font_size.set(24);

    assert_eq!(tree.dirty(text), Affects::LAYOUT);
}

// Moving a node to another logical parent makes it inherit from its new ancestors, and marks it
// dirty.
#[test]
fn reparent_updates_inherited_value() {
    let mut tree = UiTree::new();
    let (large, _) = new_window(&mut tree, 20);
    let (small, _) = new_window(&mut tree, 12);
    let (text, font_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, large, text);
    tree.clear_dirty(text, Affects::LAYOUT | Affects::RENDER);

    tree.add_child(TreeKind::Logical, small, text);

    assert_eq!(font_size.get(), 12);
    assert_eq!(tree.dirty(text), Affects::LAYOUT);
}

// Detaching a node from the logical tree leaves it with nothing to inherit from.
#[test]
fn detach_stops_inheriting() {
    let mut tree = UiTree::new();
    let (window, _) = new_window(&mut tree, 20);
    let (text, font_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, window, text);

    tree.detach(TreeKind::Logical, text);

    assert_eq!(font_size.get(), 10);
    assert_eq!(font_size.effective_source(), Precedence::Default);
}

// Inheritance follows the logical parent, not a template part that is the visual parent.
#[test]
fn inheritance_follows_logical_not_visual_parent() {
    let mut tree = UiTree::new();
    let (window, _) = new_window(&mut tree, 20);
    let (template_part, _) = new_window(&mut tree, 12);
    let (text, font_size, _) = new_text_block(&mut tree);

    tree.add_child(TreeKind::Logical, window, text);
    tree.add_child(TreeKind::Visual, window, template_part);
    tree.add_child(TreeKind::Visual, template_part, text);

    assert_eq!(font_size.get(), 20);
}

// A property whose key doesn't inherit keeps its own value under an ancestor that has one.
#[test]
fn non_inheriting_property_is_not_linked() {
    let mut tree = UiTree::new();
    let (parent, _, parent_width) = new_text_block(&mut tree);
    let (child, _, width) = new_text_block(&mut tree);
    parent_width.set(300);

    tree.add_child(TreeKind::Logical, parent, child);

    assert_eq!(width.get(), 100);
}

// Freeing an ancestor's subtree unlinks the freed followers, so a later change on the surviving
// root walks nothing that was freed.
#[test]
fn freeing_a_subtree_unlinks_its_followers() {
    let mut tree = UiTree::new();
    let (window, window_font_size) = new_window(&mut tree, 20);
    let panel = tree.alloc(Box::new(StackPanel));
    let (text, _, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, window, panel);
    tree.add_child(TreeKind::Logical, panel, text);

    tree.free(panel);
    window_font_size.set(24);

    assert_eq!(window_font_size.get(), 24);
    assert!(!tree.contains(text));
}

// Moving a container re-resolves everything below it: a text block that inherited through the
// container now inherits from the container's new ancestors.
#[test]
fn reparenting_a_container_updates_its_descendants() {
    let mut tree = UiTree::new();
    let (large, _) = new_window(&mut tree, 20);
    let (small, _) = new_window(&mut tree, 12);
    let panel = tree.alloc(Box::new(StackPanel));
    let (text, font_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, large, panel);
    tree.add_child(TreeKind::Logical, panel, text);

    tree.add_child(TreeKind::Logical, small, panel);

    assert_eq!(font_size.get(), 12);
}

// A combining value ANDs down a chain: a disabled root disables a grandchild that enables itself,
// through a parent that enables itself too.
#[test]
fn combine_chains_through_ancestors() {
    let mut tree = UiTree::new();
    let (root, _) = new_toggle(&mut tree, false);
    let (middle, _) = new_toggle(&mut tree, true);
    let (leaf, enabled) = new_toggle(&mut tree, true);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.add_child(TreeKind::Logical, middle, leaf);

    assert!(!enabled.get());
}

// A combining node is marked dirty when its source changes, even with a value of its own.
#[test]
fn combining_follower_is_marked_dirty_despite_own_value() {
    let mut tree = UiTree::new();
    let (parent, parent_enabled) = new_toggle(&mut tree, true);
    let (child, _) = new_toggle(&mut tree, true);
    tree.add_child(TreeKind::Logical, parent, child);
    tree.clear_dirty(child, Affects::LAYOUT | Affects::RENDER);

    parent_enabled.set(false);

    assert_eq!(tree.dirty(child), Affects::RENDER);
}

// A root's change reaches deeper followers through the ones between, not by each follower reading
// the root: the root's signal has one reader, its child, however deep the chain.
#[test]
fn followers_hear_their_source_through_the_ones_between() {
    let mut tree = UiTree::new();
    let (root, root_enabled) = new_toggle(&mut tree, true);
    let mut parent = root;
    for _ in 0..3 {
        let (child, _) = new_toggle(&mut tree, true);
        tree.add_child(TreeKind::Logical, parent, child);
        parent = child;
    }

    assert_eq!(subscriber_count(AnyProperty::new(&root_enabled).id()), 1);
}

// A node in the middle of a chain disposed by its scope cuts the chain: a change above it no longer
// reaches the node below, and doesn't panic reading the disposed one.
#[test]
fn a_disposed_middle_node_cuts_the_chain() {
    let mut tree = UiTree::new();
    let (root, root_enabled) = new_toggle(&mut tree, true);
    let scope = Scope::new_root();
    let middle = scope.run(|| new_toggle(&mut tree, true).0);
    let (leaf, _) = new_toggle(&mut tree, true);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.add_child(TreeKind::Logical, middle, leaf);
    tree.clear_dirty(leaf, Affects::LAYOUT | Affects::RENDER);

    scope.dispose();
    root_enabled.set(false);

    assert_eq!(tree.dirty(leaf), Affects::NONE);
}

// A change reaches a combining grandchild through a parent with its own value, marking both dirty.
#[test]
fn combine_marks_dirty_through_a_node_with_its_own_value() {
    let mut tree = UiTree::new();
    let (root, root_enabled) = new_toggle(&mut tree, true);
    let (middle, _) = new_toggle(&mut tree, true);
    let (leaf, enabled) = new_toggle(&mut tree, true);
    tree.add_child(TreeKind::Logical, root, middle);
    tree.add_child(TreeKind::Logical, middle, leaf);
    tree.clear_dirty(middle, Affects::LAYOUT | Affects::RENDER);
    tree.clear_dirty(leaf, Affects::LAYOUT | Affects::RENDER);

    root_enabled.set(false);

    assert_eq!(
        (tree.dirty(middle), tree.dirty(leaf)),
        (Affects::RENDER, Affects::RENDER)
    );
    assert!(!enabled.get());
    root_enabled.set(true);
    assert!(enabled.get());
}

// Freeing a node whose value was inherited stops it following its parent without setting the
// pending flag: the node is gone, so nothing needs a frame.
#[test]
fn freeing_an_inheriting_node_sets_no_pending() {
    let mut tree = UiTree::new();
    let font_size = Property::new(&FONT_SIZE, 12);
    let window = tree.alloc(Box::new(Window { font_size }));
    font_size.set(20);
    let text = tree.alloc(Box::new(TextBlock {
        font_size: Property::new(&FONT_SIZE, 12),
        width: Property::new(&WIDTH, 0),
    }));
    tree.add_child(TreeKind::Logical, window, text);
    let _ = tree.take_pending();

    tree.free(text);

    assert!(!tree.take_pending());
}

/// A window with `font_size`, and a container that is its logical child, standing for a control.
fn control_under_window(tree: &mut UiTree, font_size: i32) -> (NodeId, NodeId) {
    let (window, _) = new_window(tree, font_size);
    let control = tree.alloc(Box::new(StackPanel));
    tree.add_child(TreeKind::Logical, window, control);
    (window, control)
}

/// A text block built in a scope owned by `control`, as the template pass builds a root.
fn root_built_for(tree: &mut UiTree, control: NodeId) -> (NodeId, Property<i32>) {
    let (built, _) = tree.build_owned(Some(control), new_text_block);
    let (root, font_size, _) = built.unwrap();
    (root, font_size)
}

/// Links `root` as `control`'s visual child only, as the pass links an instance root.
fn link_root(tree: &mut UiTree, control: NodeId, root: NodeId) {
    tree.add_child(TreeKind::Visual, control, root);
}

// A node built for a control and linked only visually under it inherits from the control, and so
// does its logical child.
#[test]
fn a_bridged_root_inherits_from_its_owner() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (root, root_size) = root_built_for(&mut tree, control);
    let (part, part_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, root, part);

    link_root(&mut tree, control, root);

    assert_eq!(root_size.get(), 20);
    assert_eq!(root_size.effective_source(), Precedence::Inherited);
    assert_eq!(part_size.get(), 20);
}

// Cutting the visual link ends the inheritance of the root and everything below it.
#[test]
fn unlinking_the_root_visually_ends_its_inheritance() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (root, root_size) = root_built_for(&mut tree, control);
    let (part, part_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, root, part);
    link_root(&mut tree, control, root);
    assert_eq!(part_size.get(), 20);

    tree.detach(TreeKind::Visual, root);

    assert_eq!(root_size.get(), 10);
    assert_eq!(part_size.get(), 10);
}

// Moving the control logically moves its instance's values with it.
#[test]
fn moving_the_owner_relinks_its_instance() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (other, _) = new_window(&mut tree, 30);
    let (root, root_size) = root_built_for(&mut tree, control);
    link_root(&mut tree, control, root);

    tree.add_child(TreeKind::Logical, other, control);

    assert_eq!(root_size.get(), 30);
}

// A root with a logical parent follows it, not its owner.
#[test]
fn a_logical_parent_wins_over_the_bridge() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (other, _) = new_window(&mut tree, 40);
    let (root, root_size) = root_built_for(&mut tree, control);
    link_root(&mut tree, control, root);

    tree.add_child(TreeKind::Logical, other, root);

    assert_eq!(root_size.get(), 40);
}

// A root that loses its logical parent falls back to its owner while it is still its visual child.
#[test]
fn losing_the_logical_parent_falls_back_to_the_bridge() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (other, _) = new_window(&mut tree, 40);
    let (root, root_size) = root_built_for(&mut tree, control);
    link_root(&mut tree, control, root);
    tree.add_child(TreeKind::Logical, other, root);

    tree.detach(TreeKind::Logical, root);

    assert_eq!(root_size.get(), 20);
}

// A value on the owner's side that is created after the link reaches the instance.
#[test]
fn an_attached_value_on_the_owner_reaches_the_instance() {
    let mut tree = UiTree::new();
    let (window, control) = control_under_window(&mut tree, 20);
    let (root, _) = root_built_for(&mut tree, control);
    let held = tree.attached_property(root, &ACCENT);
    link_root(&mut tree, control, root);
    assert_eq!(held.get(), 0);

    tree.attached_property(window, &ACCENT).set(7);

    assert_eq!(held.get(), 7);
}

// Each root bridges to its control, and a control inside an instance is a part of it.
#[test]
fn a_nested_instance_inherits_through_both_bridges() {
    let mut tree = UiTree::new();
    let (_, outer) = control_under_window(&mut tree, 20);
    let (outer_root, _) = root_built_for(&mut tree, outer);
    link_root(&mut tree, outer, outer_root);
    let inner = tree.alloc(Box::new(StackPanel));
    tree.add_child(TreeKind::Logical, outer_root, inner);
    let (inner_root, inner_size) = root_built_for(&mut tree, inner);
    link_root(&mut tree, inner, inner_root);

    assert_eq!(inner_size.get(), 20);
}

// A visual child nobody built for the control inherits nothing, as before.
#[test]
fn an_unowned_visual_child_inherits_nothing() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (child, font_size, _) = new_text_block(&mut tree);

    link_root(&mut tree, control, child);

    assert_eq!(
        child,
        tree.children(TreeKind::Visual, control).next().unwrap()
    );
    assert_eq!(font_size.get(), 10);
}

// A visual child built for another node inherits nothing from the node it hangs under.
#[test]
fn a_child_owned_by_another_node_inherits_nothing() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let stranger = tree.alloc(Box::new(StackPanel));
    let (root, font_size) = root_built_for(&mut tree, stranger);

    link_root(&mut tree, control, root);

    assert_eq!(font_size.get(), 10);
}

// An inherited value that combines with AND follows the owner across the bridge.
#[test]
fn a_combining_property_ands_across_the_bridge() {
    let mut tree = UiTree::new();
    let (control, _) = new_toggle(&mut tree, false);
    let (built, _) = tree.build_owned(Some(control), |tree| new_toggle(tree, true));
    let (root, enabled) = built.unwrap();

    link_root(&mut tree, control, root);

    assert!(!enabled.get());
}

// A part that holds no attached value reads the owner side's value through the bridge.
#[test]
fn an_attached_read_on_a_part_crosses_the_bridge() {
    let mut tree = UiTree::new();
    let (window, control) = control_under_window(&mut tree, 20);
    tree.attached_property(window, &ACCENT).set(9);
    let (root, _) = root_built_for(&mut tree, control);
    link_root(&mut tree, control, root);

    assert_eq!(tree.attached(root, &ACCENT), 9);
}

// Moving the root to a visual parent that is not its owner ends the bridge, and moving it back
// restores it.
#[test]
fn a_root_moved_to_another_visual_parent_inherits_nothing_until_moved_back() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let elsewhere = tree.alloc(Box::new(StackPanel));
    let (root, root_size) = root_built_for(&mut tree, control);
    link_root(&mut tree, control, root);

    tree.add_child(TreeKind::Visual, elsewhere, root);
    assert_eq!(root_size.get(), 10);

    link_root(&mut tree, control, root);
    assert_eq!(root_size.get(), 20);
}

// Freeing a bridged root cuts it from its owner without a walk, so nothing below it re-runs.
#[test]
fn freeing_a_bridged_root_relinks_nothing() {
    let mut tree = UiTree::new();
    let (_, control) = control_under_window(&mut tree, 20);
    let (root, _) = root_built_for(&mut tree, control);
    let (part, part_size, _) = new_text_block(&mut tree);
    tree.add_child(TreeKind::Logical, root, part);
    link_root(&mut tree, control, root);
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    effect(move || {
        part_size.get();
        seen.set(seen.get() + 1);
    });
    assert_eq!(runs.get(), 1);

    tree.free(root);

    assert_eq!(runs.get(), 1);
}

// A node's inheritance parent is its logical parent, else its owner when it hangs under it
// visually; a visual child nobody built for the node has none.
#[test]
fn the_inheritance_parent_is_the_logical_parent_or_the_bridging_owner() {
    let mut tree = UiTree::new();
    let (window, control) = control_under_window(&mut tree, 20);
    let (root, _) = root_built_for(&mut tree, control);
    let (stranger, _, _) = new_text_block(&mut tree);
    link_root(&mut tree, control, root);
    tree.add_child(TreeKind::Visual, control, stranger);

    assert_eq!(tree.inheritance_parent(control), Some(window));
    assert_eq!(tree.inheritance_parent(root), Some(control));
    assert_eq!(tree.inheritance_parent(stranger), None);
    assert_eq!(tree.inheritance_parent(window), None);
}
