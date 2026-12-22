// Release builds refuse bad templates without panicking. Run with
// cargo test --locked --release -p artic-element --test template_release.

#![cfg(not(debug_assertions))]

#[path = "common/template.rs"]
mod controls;

use artic_core::property::Affects;
use artic_core::reactive::{assert_no_reactive_leaks, live_counts};
use artic_core::tree::{Names, TreeKind};
use artic_element::{
    ControlTemplate, ElementTypes, MAX_TEMPLATE_DEPTH, TemplateInstance, Templated, apply_templates,
};
use controls::*;
use pretty_assertions::assert_eq;

// A missing required part leaves the hook without a handle.
#[test]
fn required_part_missing_is_none() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(unnamed), true);

    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(chip.get(&tree).required.get(), None);
}

// Neither lookup hands out the wrong type of handle.
#[test]
fn wrong_type_part_is_none() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(wrong_type), true);

    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(chip.get(&tree).optional.get(), None);
    assert_eq!(chip.get(&tree).required.get(), None);
}

/// A refusal consumes the request and leaves just the control, without a live template scope.
fn assert_unapplied(template: ControlTemplate) {
    let baseline = live_counts();
    let (mut tree, chip) = apply(template, false);

    assert_eq!(tree.len(), 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    assert_eq!(live_counts().scopes, baseline.scopes);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// The factory of a template for another control never runs.
#[test]
fn template_for_another_type_is_left_unapplied() {
    assert_unapplied(ControlTemplate::new::<Other>(|_, _| panic!("wrong target")));
}

// An error leaves no instance or factory effect.
#[test]
fn a_failing_factory_is_left_unapplied() {
    assert_unapplied(ControlTemplate::fallible::<Chip>(failing));
}

// A replacement failure leaves the earlier root and hook effect alive until a later success.
#[test]
fn a_refused_replacement_keeps_the_earlier_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let types = ElementTypes::from_link_time();
    let old = chip.get(&tree).optional.get().unwrap().id();
    let first = live_counts();

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::fallible::<Chip>(failing)));
    apply_templates(&mut tree, &types, chip.id());

    assert_eq!(tree.parent(TreeKind::Visual, old), Some(chip.id()));
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(live_counts(), first);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(unnamed)));
    apply_templates(&mut tree, &types, chip.id());

    assert!(!tree.contains(old));
    assert_eq!(chip.get(&tree).calls.get(), 2);
    assert_eq!(live_counts(), first);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A factory cannot leave its root behind after freeing the control.
#[test]
fn a_factory_that_frees_its_control_is_left_unapplied() {
    let baseline = live_counts();
    let (tree, _) = apply(ControlTemplate::new::<Chip>(frees_control), false);

    assert!(tree.is_empty());
    assert_no_reactive_leaks(baseline);
}

// A stale root cannot reach the hook.
#[test]
fn a_factory_returning_a_freed_root_is_left_unapplied() {
    assert_unapplied(ControlTemplate::new::<Chip>(freed_root));
}

// A visual or logical parent on the new root breaks the factory contract.
#[test]
fn a_factory_returning_a_linked_root_is_left_unapplied() {
    assert_unapplied(ControlTemplate::new::<Chip>(linked));
    assert_unapplied(ControlTemplate::new::<Chip>(|tree, control| {
        let instance = body(tree, control);
        tree.add_child(TreeKind::Logical, control, instance.root);
        instance
    }));
}

// A root equal to its control would form a cycle. Refusing it must preserve the control.
#[test]
fn a_factory_returning_the_control_is_left_unapplied() {
    assert_unapplied(ControlTemplate::new::<Chip>(|_, root| TemplateInstance {
        root,
        names: Names::default(),
    }));
}

// Each round applies one level, leaving the last control with no template children.
#[test]
fn self_instantiating_template_stops_quietly() {
    let (tree, mut chip) = apply(ControlTemplate::new::<Chip>(nested), false);
    for _ in 0..MAX_TEMPLATE_DEPTH {
        assert_eq!(chip.get(&tree).calls.get(), 1);
        let child = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
        chip = tree.handle::<Chip>(child).unwrap();
    }

    assert_eq!(tree.len(), MAX_TEMPLATE_DEPTH + 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
}

// Repeated requests from a hook stop after the same number of rounds.
#[test]
fn hook_resetting_its_own_template_ends_quietly() {
    let (tree, chip) = resetting();

    assert_eq!(chip.get(&tree).calls.get(), MAX_TEMPLATE_DEPTH);
    assert_eq!(tree.len(), 2);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
}
