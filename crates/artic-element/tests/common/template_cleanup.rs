//! Refusal must leave every node the factory found in the tree alive.

use super::controls::*;
use artic_core::property::Affects;
use artic_core::reactive::{Scope, assert_no_reactive_leaks, effect, live_counts};
use artic_core::tree::{Handle, NodeId, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementTypes, TemplateInstance, TemplateLimits, Templated, apply_templates,
};
use pretty_assertions::assert_eq;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Checks that a failed link leaves the earlier instance and its scope in place.
fn reject_link(tree: &mut UiTree, chip: Handle<Chip>, template: ControlTemplate) {
    let before = live_counts();
    let count = tree.len();
    let root = chip.get(tree).optional.get().unwrap().id();
    chip.get(tree).template().set(Some(template));
    assert_refused("factory returned a linked root", || {
        run_pass(tree, chip.id());
    });

    assert_eq!(tree.len(), count);
    assert_eq!(chip.get(tree).calls.get(), 1);
    assert_eq!(tree.parent(TreeKind::Visual, root), Some(chip.id()));
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    assert_eq!(live_counts(), before);
}

// A root that belongs to a different control must stay with that control.
#[test]
fn a_refusal_keeps_another_controls_live_root() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let other = tree.alloc_typed(Chip::default());
    let types = ElementTypes::from_link_time();
    apply_templates(&mut tree, &types, other.id(), TemplateLimits::default());
    let part = other.get(&tree).optional.get().unwrap();

    reject_link(
        &mut tree,
        chip,
        ControlTemplate::new::<Chip>(move |_, _| TemplateInstance {
            root: part.id(),
            names: Default::default(),
        }),
    );

    assert_eq!(tree.parent(TreeKind::Visual, part.id()), Some(other.id()));
    assert_eq!(other.get(&tree).optional.get(), Some(part));
    assert_eq!(other.get(&tree).calls.get(), 1);
    tree.free(other.id());
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

/// Moves a live part under a new root that the pass must refuse.
fn moves_under_linked_root(part: NodeId) -> ControlTemplate {
    ControlTemplate::new::<Chip>(move |tree, control| {
        let instance = body(tree, control);
        tree.link_both(instance.root, None, part).unwrap();
        tree.add_child(TreeKind::Visual, control, instance.root);
        instance
    })
}

/// Checks that a borrowed node survives without a parent in either tree.
fn assert_detached(tree: &UiTree, part: NodeId) {
    assert!(tree.contains(part));
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, part), None);
    }
}

// Moving a part under a rejected root leaves the part detached and the old instance in place.
#[test]
fn a_refusal_keeps_a_moved_part_of_the_earlier_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap().id();
    let part = body(&mut tree, root).root;
    tree.link_both(root, None, part).unwrap();

    reject_link(&mut tree, chip, moves_under_linked_root(part));

    assert_detached(&tree, part);
    tree.free(part);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// The app owns the moved node, its children and the effect in their scope.
#[test]
fn a_refusal_keeps_a_moved_app_node() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let owner = Scope::new_root();
    let (app, child) = owner.run(|| {
        effect(|| {});
        let app = tree.alloc_typed(Body::default()).id();
        let child = tree.alloc_typed(Body::default()).id();
        tree.link_both(app, None, child).unwrap();
        (app, child)
    });

    reject_link(&mut tree, chip, moves_under_linked_root(app));

    assert_detached(&tree, app);
    assert!(tree.contains(child));
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, child), Some(app));
    }
    owner.run(|| tree.free(app));
    owner.dispose();
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// Even without a returned root, every allocation belongs to the failed attempt.
#[test]
fn a_refusal_frees_a_stray_created_node() {
    assert_unapplied(
        ControlTemplate::fallible::<Chip>(|tree, control| {
            body(tree, control);
            failing(tree, control)
        }),
        "the template could not be built: missing body",
    );
}

// Neither a stale id nor a descendant already freed with its parent can be freed again.
#[test]
fn a_refusal_skips_a_node_the_factory_freed() {
    assert_unapplied(
        ControlTemplate::fallible::<Chip>(|tree, control| {
            let stale = body(tree, control).root;
            tree.free(stale);
            let parent = body(tree, control).root;
            let child = body(tree, control).root;
            tree.add_child(TreeKind::Visual, parent, child);
            failing(tree, control)
        }),
        "the template could not be built: missing body",
    );
}

/// Panics with both a subtree and an effect owned by the unfinished instance.
fn panicking(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    let parent = body(tree, control).root;
    let child = body(tree, control).root;
    tree.add_child(TreeKind::Visual, parent, child);
    effect(|| {});
    panic!("factory interrupted");
}

/// Checks that the factory's panic reaches the caller after the request was taken.
fn assert_factory_panic(tree: &mut UiTree, chip: Handle<Chip>) {
    chip.get(tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(panicking)));
    let panic = catch_unwind(AssertUnwindSafe(|| run_pass(tree, chip.id())))
        .expect_err("the factory panic should reach the caller");
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"factory interrupted"));
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
}

// An interrupted first application leaves only the control, without a scope or a hook call.
#[test]
fn a_panicking_factory_leaves_nothing_behind() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let chip = tree.alloc_typed(Chip::default());
    assert_factory_panic(&mut tree, chip);

    assert_eq!(tree.len(), 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// An interrupted replacement leaves the earlier root linked and its hook effect alive.
#[test]
fn a_panicking_factory_keeps_the_earlier_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap();
    let first = live_counts();
    assert_factory_panic(&mut tree, chip);

    assert_eq!(tree.len(), 2);
    assert_eq!(tree.parent(TreeKind::Visual, root.id()), Some(chip.id()));
    assert_eq!(chip.get(&tree).optional.get(), Some(root));
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(live_counts(), first);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A replacement failure leaves the earlier root and hook effect alive until a later success.
#[test]
fn a_refused_replacement_keeps_the_earlier_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let old = chip.get(&tree).optional.get().unwrap().id();
    let first = live_counts();

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::fallible::<Chip>(failing)));
    assert_refused("the template could not be built: missing body", || {
        run_pass(&mut tree, chip.id())
    });

    assert_eq!(tree.parent(TreeKind::Visual, old), Some(chip.id()));
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(live_counts(), first);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(unnamed)));
    run_pass(&mut tree, chip.id());

    assert!(!tree.contains(old));
    assert_eq!(chip.get(&tree).calls.get(), 2);
    assert_eq!(live_counts(), first);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A refused replacement cannot free a linked part of the earlier instance.
#[test]
fn a_rejected_link_keeps_the_previous_parts() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap().id();
    let part = body(&mut tree, root);
    tree.add_child(TreeKind::Visual, root, part.root);
    let child = part.root;
    reject_link(
        &mut tree,
        chip,
        ControlTemplate::new::<Chip>(move |_, _| part.clone()),
    );

    assert_eq!(tree.parent(TreeKind::Visual, child), Some(root));
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}
