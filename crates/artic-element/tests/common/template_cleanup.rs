//! Refusal must leave every node the factory found in the tree alive.

use super::controls::*;
use artic_core::property::Affects;
use artic_core::reactive::{Scope, assert_no_reactive_leaks, live_counts};
use artic_core::tree::{Handle, NodeId, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementTypes, TemplateInstance, TemplateLimits, Templated, apply_templates,
};
use pretty_assertions::assert_eq;

/// Checks that a failed link leaves the earlier instance and its scope in place.
fn reject_link(tree: &mut UiTree, chip: Handle<Chip>, template: ControlTemplate) {
    let before = live_counts();
    let count = tree.len();
    let root = chip.get(tree).optional.get().unwrap().id();
    chip.get(tree).template().set(Some(template));
    assert_refused("factory returned a linked root", || {
        apply_templates(
            tree,
            &ElementTypes::from_link_time(),
            chip.id(),
            TemplateLimits::default(),
        );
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
        artic_core::reactive::effect(|| {});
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
