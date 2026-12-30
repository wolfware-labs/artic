use crate::Object;
use crate::property::{
    Affects, AttachedKey, Inheritance, Precedence, Property, PropertyKey, PropertyVisitor,
};
use crate::tree::{NodeId, TreeKind, UiTree};
use pretty_assertions::assert_eq;
use std::collections::HashSet;

static FONT_SIZE: PropertyKey<i32> =
    PropertyKey::new("FontSize", Affects::LAYOUT, Inheritance::None);
static FOREGROUND: PropertyKey<i32> =
    PropertyKey::new("Foreground", Affects::RENDER, Inheritance::None);

#[derive(Debug)]
struct Label {
    font_size: Property<i32>,
    foreground: Property<i32>,
}

impl Object for Label {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.font_size);
        visitor.visit(&self.foreground);
    }
}

/// Allocates a label, clears the dirty flags every new node starts with, and returns its id with
/// its font size and foreground properties.
fn clean_label(tree: &mut UiTree) -> (NodeId, Property<i32>, Property<i32>) {
    let font_size = Property::new(&FONT_SIZE, 12);
    let foreground = Property::new(&FOREGROUND, 0);
    let id = tree.alloc(Box::new(Label {
        font_size,
        foreground,
    }));
    tree.clear_dirty(id, Affects::LAYOUT | Affects::RENDER);
    (id, font_size, foreground)
}

// Every mark advances the generation, including repeated and redirected marks.
#[test]
fn dirty_generation_moves_with_every_mark() {
    let mut tree = UiTree::new();
    assert_eq!(tree.dirty_generation(), 0);
    let (block, font_size, _) = clean_label(&mut tree);
    let (run, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Logical, block, run);
    tree.set_drawn_by_parent(run, true);

    let before = tree.dirty_generation();
    font_size.set(24);
    let property = tree.dirty_generation();
    assert_ne!(property, before);
    tree.mark_dirty(block, Affects::RENDER);
    let render = tree.dirty_generation();
    assert_ne!(render, property);
    tree.mark_dirty(block, Affects::RENDER);
    let repeated = tree.dirty_generation();
    assert_ne!(repeated, render);
    tree.mark_dirty(run, Affects::RENDER);
    let redirected = tree.dirty_generation();
    assert_ne!(redirected, repeated);
    tree.add_child(TreeKind::Visual, block, run);
    assert_ne!(tree.dirty_generation(), redirected);
}

// Clearing flags, taking queued work and marking no stage leave the generation alone.
#[test]
fn dirty_generation_holds_when_flags_clear() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    tree.mark_dirty(id, Affects::LAYOUT | Affects::RENDER);
    let marked = tree.dirty_generation();

    tree.clear_dirty(id, Affects::RENDER);
    assert_eq!(tree.dirty_generation(), marked);
    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), [id]);
    assert_eq!(tree.dirty_generation(), marked);
    tree.mark_dirty(id, Affects::NONE);
    assert_eq!(tree.dirty_generation(), marked);
}

// A new node needs layout and rendering.
#[test]
fn new_node_starts_dirty() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label {
        font_size: Property::new(&FONT_SIZE, 12),
        foreground: Property::new(&FOREGROUND, 0),
    }));

    assert_eq!(tree.dirty(id), Affects::LAYOUT | Affects::RENDER);
}

static SKIN: PropertyKey<i32> = PropertyKey::new("Skin", Affects::TEMPLATE, Inheritance::None);

/// A node whose skin determines its template.
#[derive(Debug)]
struct Skinned {
    skin: Property<i32>,
}

impl Object for Skinned {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.skin);
    }
}

/// Allocates a node and returns its id and the property that affects its template.
fn skinned(tree: &mut UiTree) -> (NodeId, Property<i32>) {
    let skin = Property::new(&SKIN, 0);
    (tree.alloc(Box::new(Skinned { skin })), skin)
}

/// The nodes queued for template application under `root`.
fn take_templates(tree: &mut UiTree, root: NodeId) -> Vec<NodeId> {
    tree.take_dirty(Affects::TEMPLATE, TreeKind::Visual, root)
}

// The first template pass takes a new templated node exactly once.
#[test]
fn a_new_templated_node_is_queued_for_templates() {
    let mut tree = UiTree::new();
    let (id, _) = skinned(&mut tree);

    assert!(!tree.dirty(id).contains(Affects::PARENT_ARRANGE));
    assert_eq!(take_templates(&mut tree, id), [id]);
    assert_eq!(take_templates(&mut tree, id), []);
    assert_eq!(tree.dirty(id), Affects::LAYOUT | Affects::RENDER);
}

// A node with only layout and rendering properties has no template work.
#[test]
fn a_new_plain_node_is_not_queued_for_templates() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);

    assert_eq!(take_templates(&mut tree, id), []);
}

// Only an effective change queues the node for another template pass.
#[test]
fn a_template_write_queues_its_node_again() {
    let mut tree = UiTree::new();
    let (id, skin) = skinned(&mut tree);
    take_templates(&mut tree, id);

    skin.set(1);
    assert_eq!(take_templates(&mut tree, id), [id]);
    skin.set(1);
    assert_eq!(take_templates(&mut tree, id), []);
}

// Changing a property whose key affects layout marks its node layout-dirty.
#[test]
fn layout_affecting_change_sets_measure_dirty() {
    let mut tree = UiTree::new();
    let (id, font_size, _) = clean_label(&mut tree);

    font_size.set(24);

    assert_eq!(tree.dirty(id), Affects::LAYOUT);
}

// Changing a property whose key affects only rendering marks the node render-dirty, not
// layout-dirty.
#[test]
fn render_only_change_does_not_set_measure_dirty() {
    let mut tree = UiTree::new();
    let (id, _, foreground) = clean_label(&mut tree);

    foreground.set(0xff0000);

    assert_eq!(tree.dirty(id), Affects::RENDER);
}

// A write that doesn't change the effective value marks nothing.
#[test]
fn hidden_write_marks_nothing() {
    let mut tree = UiTree::new();
    let (id, font_size, _) = clean_label(&mut tree);
    font_size.set(24);
    tree.clear_dirty(id, Affects::LAYOUT);

    font_size.set_at(Precedence::StyleSetter, 30);
    font_size.set(24);

    assert_eq!(tree.dirty(id), Affects::NONE);
}

// `mark_dirty` adds stages and `clear_dirty` removes only the ones given.
#[test]
fn mark_and_clear_dirty_change_only_the_given_stages() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);

    tree.mark_dirty(id, Affects::LAYOUT | Affects::RENDER);
    tree.clear_dirty(id, Affects::LAYOUT);

    assert_eq!(tree.dirty(id), Affects::RENDER);
}

// A freed node's properties are freed with it, so a copy kept outside the tree can't mark the node
// that takes its slot: writing it panics.
#[test]
#[should_panic(expected = "signal used after it was disposed")]
fn freed_node_property_write_panics() {
    let mut tree = UiTree::new();
    let (old, font_size, _) = clean_label(&mut tree);
    tree.free(old);

    font_size.set(24);
}

// An attached value is freed with its node too.
#[test]
#[should_panic(expected = "signal used after it was disposed")]
fn freed_node_attached_write_panics() {
    let mut tree = UiTree::new();
    let (old, _, _) = clean_label(&mut tree);
    let row = tree.attached_property(old, &ROW);
    tree.free(old);

    row.set(2);
}

static NAME: PropertyKey<i32> = PropertyKey::new("Name", Affects::NONE, Inheritance::None);
static ROW: AttachedKey<i32> = AttachedKey::new("Row", Affects::LAYOUT, Inheritance::None, || 0);

#[derive(Debug)]
struct Named {
    name: Property<i32>,
}

impl Object for Named {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.name);
    }
}

// A new node needs a frame, so allocating it sets the tree's pending flag.
#[test]
fn new_node_sets_pending() {
    let mut tree = UiTree::new();
    assert!(!tree.take_pending());

    let _ = clean_label(&mut tree);

    assert!(tree.take_pending());
}

// A property write that marks its node dirty sets the pending flag, and taking it clears it.
#[test]
fn property_write_sets_pending() {
    let mut tree = UiTree::new();
    let (_, font_size, _) = clean_label(&mut tree);
    let _ = tree.take_pending();

    font_size.set(24);

    assert!(tree.take_pending());
    assert!(!tree.take_pending());
}

// `mark_dirty` sets the pending flag.
#[test]
fn mark_dirty_sets_pending() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    let _ = tree.take_pending();

    tree.mark_dirty(id, Affects::RENDER);

    assert!(tree.take_pending());
}

// Adding a visual child marks the parent for layout, which sets the pending flag.
#[test]
fn child_change_sets_pending() {
    let mut tree = UiTree::new();
    let (parent, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    let _ = tree.take_pending();

    tree.add_child(TreeKind::Visual, parent, child);

    assert!(tree.take_pending());
}

// A write to an attached property sets the pending flag like any other property.
#[test]
fn attached_property_write_sets_pending() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    let row = tree.attached_property(id, &ROW);
    let _ = tree.take_pending();

    row.set(2);

    assert!(tree.take_pending());
}

// A write that changes nothing, a change to a property affecting no stage, and clearing flags
// leave the pending flag unset.
#[test]
fn change_affecting_nothing_sets_no_pending() {
    let mut tree = UiTree::new();
    let (id, font_size, _) = clean_label(&mut tree);
    let name = Property::new(&NAME, 0);
    let named = tree.alloc(Box::new(Named { name }));
    font_size.set(24);
    let _ = tree.take_pending();

    font_size.set(24);
    name.set(1);
    tree.clear_dirty(id, Affects::LAYOUT);
    tree.clear_dirty(named, Affects::LAYOUT | Affects::RENDER);

    assert!(!tree.take_pending());
}

/// The nodes under `root` queued for layout, handed over in any order.
fn take_layout(tree: &mut UiTree, root: NodeId) -> HashSet<NodeId> {
    tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, root)
        .into_iter()
        .collect()
}

// A node marked for layout is handed over once, and is no longer marked after.
#[test]
fn take_dirty_hands_over_a_marked_node_once() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    tree.mark_dirty(id, Affects::LAYOUT);
    tree.mark_dirty(id, Affects::LAYOUT);

    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), [id]);
    assert!(!tree.dirty(id).contains(Affects::LAYOUT));
    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), []);
}

// The parent layout queue is independent of a node's own layout queue.
#[test]
fn take_dirty_hands_over_parent_layout_once() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    tree.mark_dirty(id, Affects::LAYOUT | Affects::PARENT_LAYOUT);
    tree.mark_dirty(id, Affects::PARENT_LAYOUT);
    let take = |tree: &mut UiTree| tree.take_dirty(Affects::PARENT_LAYOUT, TreeKind::Visual, id);

    assert_eq!(take(&mut tree), [id]);
    assert_eq!(tree.dirty(id), Affects::LAYOUT);
    assert_eq!(take(&mut tree), []);
    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), [id]);
}

// Taking a parent arrange request leaves both layout queues intact.
#[test]
fn take_dirty_hands_over_parent_arrange_once() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    let layout = Affects::LAYOUT | Affects::PARENT_LAYOUT;
    tree.mark_dirty(id, layout | Affects::PARENT_ARRANGE);
    tree.mark_dirty(id, Affects::PARENT_ARRANGE);
    let mut take = |stage| tree.take_dirty(stage, TreeKind::Visual, id);

    assert_eq!(take(Affects::PARENT_ARRANGE), [id]);
    assert_eq!(take(Affects::PARENT_ARRANGE), []);
    assert_eq!(tree.dirty(id), layout);
    assert_eq!(
        tree.take_dirty(Affects::PARENT_LAYOUT, TreeKind::Visual, id),
        [id]
    );
    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), [id]);
}

// A node whose layout flag was cleared since it was marked isn't handed over.
#[test]
fn take_dirty_skips_a_cleared_node() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id);
    tree.mark_dirty(id, Affects::LAYOUT);
    tree.clear_dirty(id, Affects::LAYOUT);

    assert_eq!(tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id), []);
}

// Taking layout leaves the node's other stages marked.
#[test]
fn take_dirty_clears_only_its_stage() {
    let mut tree = UiTree::new();
    let (id, _, _) = clean_label(&mut tree);
    tree.mark_dirty(id, Affects::LAYOUT | Affects::RENDER);

    tree.take_dirty(Affects::LAYOUT, TreeKind::Visual, id);

    assert_eq!(tree.dirty(id), Affects::RENDER);
}

// A dirty node under another root stays queued for that root.
#[test]
fn take_dirty_leaves_nodes_under_other_roots() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, second, child);
    tree.mark_dirty(child, Affects::LAYOUT);
    tree.mark_dirty(first, Affects::LAYOUT);

    assert_eq!(take_layout(&mut tree, first), [first].into());
    assert_eq!(take_layout(&mut tree, second), [second, child].into());
}

// A dirty node found outside a root, frame after frame, is handed over once it's linked under it.
#[test]
fn take_dirty_takes_an_outside_node_once_linked_under_the_root() {
    let mut tree = UiTree::new();
    let (root, _, _) = clean_label(&mut tree);
    let (node, _, _) = clean_label(&mut tree);
    tree.mark_dirty(node, Affects::LAYOUT);
    assert_eq!(take_layout(&mut tree, root), [].into());
    assert_eq!(take_layout(&mut tree, root), [].into());

    tree.add_child(TreeKind::Visual, root, node);

    assert!(take_layout(&mut tree, root).contains(&node));
}

// A node one root keeps finding outside it is still handed over to the root it's under.
#[test]
fn take_dirty_outside_one_root_is_inside_another() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, second, child);
    let _ = take_layout(&mut tree, second);
    tree.mark_dirty(child, Affects::LAYOUT);

    assert_eq!(take_layout(&mut tree, first), [].into());
    assert_eq!(take_layout(&mut tree, first), [].into());
    assert_eq!(take_layout(&mut tree, second), [child].into());
}

// A node found outside a root and then freed doesn't hide the node that reuses its slot under it.
#[test]
fn take_dirty_takes_a_node_reusing_an_outside_node_slot() {
    let mut tree = UiTree::new();
    let (root, _, _) = clean_label(&mut tree);
    let (outside, _, _) = clean_label(&mut tree);
    tree.mark_dirty(outside, Affects::LAYOUT);
    assert_eq!(take_layout(&mut tree, root), [].into());
    tree.free(outside);

    let (reused, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, root, reused);
    tree.mark_dirty(reused, Affects::LAYOUT);

    assert!(take_layout(&mut tree, root).contains(&reused));
}

/// How many nodes `stage`'s queue holds.
fn queued(tree: &UiTree, stage: Affects) -> usize {
    let mut count = 0;
    tree.dirty_flags.retain_queued(stage, |_| {
        count += 1;
        true
    });
    count
}

// A dirty node every root has found outside it leaves the queue, so later frames don't visit it.
#[test]
fn take_dirty_parks_a_node_outside_every_root() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let (detached, _, _) = clean_label(&mut tree);
    tree.mark_dirty(detached, Affects::LAYOUT);

    assert_eq!(take_layout(&mut tree, first), [].into());
    assert_eq!(take_layout(&mut tree, second), [].into());

    assert_eq!(queued(&tree, Affects::LAYOUT), 0);
    assert!(tree.dirty(detached).contains(Affects::LAYOUT));
}

// A root that asks for the first time since the structure changed gets the nodes the other
// roots set aside, since the node may be under it.
#[test]
fn take_dirty_gives_a_new_root_what_others_set_aside() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, second, child);
    let _ = take_layout(&mut tree, second);
    let _ = take_layout(&mut tree, first);
    let (extra, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, first, extra);
    tree.mark_dirty(child, Affects::LAYOUT);

    assert!(!take_layout(&mut tree, first).contains(&child));
    assert_eq!(take_layout(&mut tree, second), [child].into());
}

// A root that asked while nothing was queued, first since the structure changed, still gets a node
// marked under it after, which another root set aside first.
#[test]
fn take_dirty_gives_a_root_that_found_nothing_what_others_set_aside() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    let (freed, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, second, child);
    let _ = take_layout(&mut tree, first);
    let _ = take_layout(&mut tree, second);
    tree.free(freed);
    assert!(take_layout(&mut tree, second).is_empty());
    tree.mark_dirty(child, Affects::LAYOUT);

    assert!(take_layout(&mut tree, first).is_empty());
    assert_eq!(queued(&tree, Affects::LAYOUT), 0);
    assert_eq!(take_layout(&mut tree, second), [child].into());
}

// The queue is empty once taken, and holds a node again when a mark adds the stage to it.
#[test]
fn is_queue_empty_follows_the_marks() {
    let mut tree = UiTree::new();
    let (root, _, _) = clean_label(&mut tree);
    let _ = take_layout(&mut tree, root);
    assert!(tree.dirty_flags.is_queue_empty(Affects::LAYOUT));

    tree.mark_dirty(root, Affects::LAYOUT);

    assert!(!tree.dirty_flags.is_queue_empty(Affects::LAYOUT));
}

// A node set aside comes back to a root it was linked under, even when nothing else is queued.
#[test]
fn take_dirty_takes_a_set_aside_node_linked_under_the_root_with_nothing_queued() {
    let mut tree = UiTree::new();
    let [root, node] = super::nodes(&mut tree);
    tree.clear_dirty(root, Affects::LAYOUT);
    tree.mark_dirty(node, Affects::LAYOUT);
    assert!(
        tree.take_dirty(Affects::LAYOUT, TreeKind::Logical, root)
            .is_empty()
    );
    tree.add_child(TreeKind::Logical, root, node);

    assert_eq!(
        tree.take_dirty(Affects::LAYOUT, TreeKind::Logical, root),
        [node]
    );
}

// Nodes are found under the root through the tree asked for, not the other one.
#[test]
fn take_dirty_follows_the_tree_kind() {
    let mut tree = UiTree::new();
    let (root, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Logical, root, child);
    tree.mark_dirty(child, Affects::LAYOUT);

    assert_eq!(take_layout(&mut tree, root), [].into());
    assert_eq!(take_layout(&mut tree, child), [child].into());
}

// A node freed while queued is never handed over.
#[test]
fn take_dirty_skips_freed_nodes() {
    let mut tree = UiTree::new();
    let (root, _, _) = clean_label(&mut tree);
    let (child, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, root, child);
    tree.mark_dirty(child, Affects::LAYOUT);
    tree.free(child);
    let (reused, _, _) = clean_label(&mut tree);
    tree.add_child(TreeKind::Visual, root, reused);

    assert_eq!(take_layout(&mut tree, root), [root].into());
}

// A new node is queued for layout, and a change to a property affecting layout queues it again.
#[test]
fn new_nodes_and_layout_changes_are_queued() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label {
        font_size: Property::new(&FONT_SIZE, 12),
        foreground: Property::new(&FOREGROUND, 0),
    }));
    assert_eq!(take_layout(&mut tree, id), [id].into());
    let font_size = tree.get_as::<Label>(id).unwrap().font_size;

    font_size.set(24);

    assert_eq!(take_layout(&mut tree, id), [id].into());
}

// A change affecting only rendering doesn't queue the node for layout.
#[test]
fn render_changes_are_not_queued_for_layout() {
    let mut tree = UiTree::new();
    let (id, _, foreground) = clean_label(&mut tree);

    foreground.set(1);

    assert_eq!(take_layout(&mut tree, id), [].into());
}

// A node drawn by its logical parent marks the parent instead of itself, through every ancestor
// that is drawn by its own parent, so a change deep inside an inline reaches the box that draws it.
#[test]
fn drawn_by_parent_marks_its_drawing_ancestor() {
    let mut tree = UiTree::new();
    let (block, _, _) = clean_label(&mut tree);
    let (bold, _, _) = clean_label(&mut tree);
    let (run, font_size, foreground) = clean_label(&mut tree);
    tree.add_child(TreeKind::Logical, block, bold);
    tree.add_child(TreeKind::Logical, bold, run);
    tree.set_drawn_by_parent(bold, true);
    tree.set_drawn_by_parent(run, true);
    tree.clear_dirty(block, Affects::LAYOUT | Affects::RENDER);

    font_size.set(24);
    foreground.set(0xff0000);

    assert_eq!(tree.dirty(block), Affects::LAYOUT | Affects::RENDER);
    assert_eq!(tree.dirty(bold), Affects::NONE);
    assert_eq!(tree.dirty(run), Affects::NONE);
}

// Becoming drawn by its parent hands the node's own marks to the parent, and joining or leaving
// such a parent marks it, since what it draws changed.
#[test]
fn drawn_by_parent_follows_the_logical_parent() {
    let mut tree = UiTree::new();
    let (first, _, _) = clean_label(&mut tree);
    let (second, _, _) = clean_label(&mut tree);
    let run = tree.alloc(Box::new(Label {
        font_size: Property::new(&FONT_SIZE, 12),
        foreground: Property::new(&FOREGROUND, 0),
    }));
    tree.set_drawn_by_parent(run, true);

    tree.add_child(TreeKind::Logical, first, run);
    assert_eq!(
        tree.dirty(first),
        Affects::LAYOUT | Affects::RENDER,
        "joining marks the parent"
    );
    assert_eq!(tree.dirty(run), Affects::NONE, "its own marks moved up");

    tree.clear_dirty(first, Affects::LAYOUT | Affects::RENDER);
    tree.add_child(TreeKind::Logical, second, run);
    assert_eq!(
        tree.dirty(first),
        Affects::LAYOUT | Affects::RENDER,
        "leaving marks the old parent"
    );
    assert_eq!(
        tree.dirty(second),
        Affects::LAYOUT | Affects::RENDER,
        "and the new one"
    );

    tree.clear_dirty(first, Affects::LAYOUT | Affects::RENDER);
    tree.clear_dirty(second, Affects::LAYOUT | Affects::RENDER);
    tree.mark_dirty(run, Affects::RENDER);
    assert_eq!(tree.dirty(first), Affects::NONE);
    assert_eq!(
        tree.dirty(second),
        Affects::RENDER,
        "marks follow the current parent"
    );

    tree.clear_dirty(second, Affects::LAYOUT | Affects::RENDER);
    tree.set_drawn_by_parent(run, false);
    assert_eq!(
        tree.dirty(run),
        Affects::LAYOUT | Affects::RENDER,
        "drawn on its own again, it needs both"
    );
    assert_eq!(
        tree.dirty(second),
        Affects::LAYOUT | Affects::RENDER,
        "and its parent draws less"
    );
    tree.clear_dirty(second, Affects::LAYOUT | Affects::RENDER);
    tree.mark_dirty(run, Affects::RENDER);
    assert_eq!(tree.dirty(second), Affects::NONE, "it keeps its own marks");
}

/// A tree that holds one node, so its dirty flags have queues to ask.
fn tree_with_queues() -> UiTree {
    let mut tree = UiTree::new();
    let _ = clean_label(&mut tree);
    tree
}

// A stage that is not queued has no queue to ask, even a real one.
#[test]
#[should_panic(expected = "only a queued stage has a queue")]
fn asking_the_queue_of_an_unqueued_stage_panics() {
    let _ = tree_with_queues()
        .dirty_flags
        .is_queue_empty(Affects::RENDER);
}

// Two queued stages together are not one queue: neither queue answers for the pair.
#[test]
#[should_panic(expected = "only a queued stage has a queue")]
fn asking_the_queue_of_two_stages_panics() {
    let stages = Affects::LAYOUT | Affects::TEMPLATE;
    let _ = tree_with_queues().dirty_flags.is_queue_empty(stages);
}

// No stage has no queue either.
#[test]
#[should_panic(expected = "only a queued stage has a queue")]
fn asking_the_queue_of_no_stage_panics() {
    let _ = tree_with_queues().dirty_flags.is_queue_empty(Affects::NONE);
}

/// The stages that have a queue.
const QUEUED_STAGES: [Affects; 4] = [
    Affects::LAYOUT,
    Affects::PARENT_LAYOUT,
    Affects::PARENT_ARRANGE,
    Affects::TEMPLATE,
];

/// How many nodes each queued stage's queue holds, in `QUEUED_STAGES` order.
fn queue_lengths(tree: &UiTree) -> [usize; 4] {
    QUEUED_STAGES.map(|stage| queued(tree, stage))
}

// Rendering has no queue, so marking it queues the node for no stage.
#[test]
fn a_render_mark_queues_nothing() {
    let mut tree = UiTree::new();
    let (node, _, _) = clean_label(&mut tree);
    let before = queue_lengths(&tree);

    tree.mark_dirty(node, Affects::RENDER);

    assert_eq!(queue_lengths(&tree), before);
}

// A mark with a stage and rendering together puts the node in that stage's queue once and in no
// other.
#[test]
fn each_stage_marks_only_its_own_queue() {
    for (index, stage) in QUEUED_STAGES.into_iter().enumerate() {
        let mut tree = UiTree::new();
        let (node, _, _) = clean_label(&mut tree);
        let before = queue_lengths(&tree);

        tree.mark_dirty(node, stage | Affects::RENDER);

        let mut expected = before;
        expected[index] += 1;
        assert_eq!(queue_lengths(&tree), expected, "{stage:?}");
    }
}
