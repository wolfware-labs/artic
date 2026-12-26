// A template owns a visual subtree and a scope. Its hook sees just that instance's parts.
// The pass limits successive rounds of work, regardless of the original tree's depth.

#[path = "common/template_cleanup.rs"]
mod cleanup;
#[path = "common/template.rs"]
mod controls;
#[path = "common/template_limits.rs"]
mod limits;

use artic_core::property::{Affects, Precedence, Property};
use artic_core::reactive::{assert_no_reactive_leaks, effect, live_counts};
use artic_core::tree::{Names, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementTypes, TemplateInstance, TemplateLimits, TemplateState, Templated,
    apply_templates,
};
use artic_registry::UiType;
use controls::*;
use pretty_assertions::assert_eq;

// The hook receives the same part that the factory put in the tree, once per template.
#[test]
fn on_apply_template_reaches_the_control() {
    let template = ControlTemplate::new::<Chip>(body);
    let (mut tree, chip) = apply(template.clone(), false);
    chip.get(&tree).template().set(Some(template));
    tree.mark_dirty(chip.id(), Affects::TEMPLATE);
    run_pass(&mut tree, chip.id());

    assert_eq!(chip.get(&tree).calls.get(), 1);
    let part = chip.get(&tree).optional.get().unwrap();
    assert_eq!(
        tree.children(TreeKind::Visual, chip.id()).next(),
        Some(part.id())
    );
}

// The root belongs to the control only in the visual tree.
#[test]
fn template_root_is_visual_child_only() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap().id();

    assert_eq!(tree.parent(TreeKind::Visual, root), Some(chip.id()));
    assert_eq!(tree.parent(TreeKind::Logical, root), None);
    assert_eq!(tree.children(TreeKind::Logical, chip.id()).next(), None);
}

// Replacement frees the old root and the effect made by its hook.
#[test]
fn template_replace_disposes_old_scope() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let first = live_counts();
    assert_eq!(first.effects, baseline.effects + 1);
    let old = chip.get(&tree).optional.get().unwrap().id();

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(body)));
    run_pass(&mut tree, chip.id());

    assert!(!tree.contains(old));
    assert_eq!(chip.get(&tree).calls.get(), 2);
    assert_eq!(live_counts(), first);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// An explicit empty template removes the instance without calling the hook again.
#[test]
fn clearing_the_template_removes_the_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let old = chip.get(&tree).optional.get().unwrap().id();

    chip.get(&tree).template().set(None);
    run_pass(&mut tree, chip.id());

    assert!(!tree.contains(old));
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(live_counts().effects, baseline.effects);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// Clearing after an external free must still dispose the old scope and permit a fresh instance.
#[test]
fn a_freed_instance_can_be_cleared_and_replaced() {
    let baseline = live_counts();
    let types = ElementTypes::from_link_time();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let old = chip.get(&tree).optional.get().unwrap().id();
    tree.free(old);

    chip.get(&tree).template().set(None);
    apply_templates(&mut tree, &types, chip.id(), TemplateLimits::default());
    assert_eq!(tree.len(), 1);
    assert_eq!(live_counts().effects, baseline.effects);

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(body)));
    apply_templates(&mut tree, &types, chip.id(), TemplateLimits::default());

    let new = chip.get(&tree).optional.get().unwrap().id();
    assert!(!tree.contains(old));
    assert_eq!(tree.parent(TreeKind::Visual, new), Some(chip.id()));
    assert_eq!(chip.get(&tree).calls.get(), 2);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// An element can queue template work without supplying template state.
#[test]
fn a_template_property_without_state_clears_its_stage() {
    #[artic_macros::element]
    #[derive(Debug)]
    struct QueuedWithoutState {
        #[ui(affects = template)]
        active: Property<bool>,
    }

    impl artic_element::ElementImpl for QueuedWithoutState {}

    let baseline = live_counts();
    let mut tree = UiTree::new();
    let root = tree.alloc_typed(QueuedWithoutState::default()).id();
    assert!(tree.dirty(root).contains(Affects::TEMPLATE));

    run_pass(&mut tree, root);

    assert!(!tree.dirty(root).contains(Affects::TEMPLATE));
    assert_eq!(tree.len(), 1);
    tree.free(root);
    assert_no_reactive_leaks(baseline);
}

// Replacing the outer instance must also dispose the nested chip's applied instance.
#[test]
fn replacing_an_outer_template_disposes_nested_instances() {
    let baseline = live_counts();
    let template = ControlTemplate::new::<Chip>(|tree, _| TemplateInstance {
        root: tree.alloc_typed(Chip::default()).id(),
        names: Names::default(),
    });
    let (mut tree, outer) = apply(template, false);
    let inner = tree.children(TreeKind::Visual, outer.id()).next().unwrap();
    let leaf = tree
        .get_as::<Chip>(inner)
        .unwrap()
        .optional
        .get()
        .unwrap()
        .id();
    assert_eq!(tree.parent(TreeKind::Visual, leaf), Some(inner));
    assert_eq!(live_counts().effects, baseline.effects + 2);

    outer
        .get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(body)));
    run_pass(&mut tree, outer.id());

    assert!(!tree.contains(inner));
    assert!(!tree.contains(leaf));
    assert_eq!(live_counts().effects, baseline.effects + 1);
    tree.free(outer.id());
    assert_no_reactive_leaks(baseline);
}

// A required part and an optional lookup of the same name reach the same body.
#[test]
fn required_part_found() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(body), true);
    let part = chip.get(&tree).required.get().unwrap();

    assert_eq!(chip.get(&tree).optional.get(), Some(part));
}

// A template may omit an optional part.
#[test]
fn optional_part_missing_is_none() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(unnamed), false);

    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert_eq!(chip.get(&tree).optional.get(), None);
}

// The missing part message names the control and the required part.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "Chip's template has no part PART_Body")]
fn required_part_missing_errors_in_debug() {
    apply(ControlTemplate::new::<Chip>(unnamed), true);
}

// A wrong optional part names the found and requested types.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "is a template::controls::Other, not a template::controls::Body")]
fn wrong_type_part_panics_in_debug() {
    apply(ControlTemplate::new::<Chip>(wrong_type), false);
}

// A required part of the wrong type gives the same type error.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "is a template::controls::Other, not a template::controls::Body")]
fn wrong_type_required_part_panics_in_debug() {
    apply(ControlTemplate::new::<Chip>(wrong_type), true);
}

// A stale root never reaches the stage queue.
#[test]
fn a_stale_root_applies_nothing() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let root = tree.alloc_typed(Chip::default()).id();
    tree.free(root);

    run_pass(&mut tree, root);

    assert!(tree.is_empty());
    assert_no_reactive_leaks(baseline);
}

// Already queued controls share a round even in a tree deeper than the round limit.
#[test]
fn nested_templated_controls_all_apply() {
    let mut tree = UiTree::new();
    let chips: Vec<_> = (0..100)
        .map(|_| tree.alloc_typed(Chip::default()))
        .collect();
    for pair in chips.windows(2) {
        tree.link_both(pair[0].id(), None, pair[1].id()).unwrap();
    }

    run_pass(&mut tree, chips[0].id());

    for chip in chips {
        let part = chip.get(&tree).optional.get().unwrap();
        assert_eq!(tree.parent(TreeKind::Visual, part.id()), Some(chip.id()));
    }
}

// Freeing a templated control frees its entire instance and hook effect.
#[test]
fn freeing_a_control_disposes_its_template_scope() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    tree.free(chip.id());

    assert_no_reactive_leaks(baseline);
}

// A control held by an effect can outlive access to its thread's runtime.
#[test]
fn a_template_state_drops_during_runtime_teardown() {
    std::thread::spawn(|| {
        let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
        let applied = tree.take(chip.id());
        effect(move || assert!(applied.is::<Chip>()));
    })
    .join()
    .unwrap();
}

// A local template replaces the built-in default.
#[test]
fn built_in_template_applies_when_unset() {
    let mut tree = UiTree::new();
    let chip = tree.alloc_typed(Chip::default());
    let types = ElementTypes::from_link_time();
    apply_templates(&mut tree, &types, chip.id(), TemplateLimits::default());
    let built_in = chip.get(&tree).optional.get().unwrap();

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(unnamed)));
    apply_templates(&mut tree, &types, chip.id(), TemplateLimits::default());

    assert!(!tree.contains(built_in.id()));
    assert_eq!(chip.get(&tree).calls.get(), 2);
    assert_eq!(chip.get(&tree).optional.get(), None);
}

// A loader reaches the template property through its access: text, a node and an object are
// refused, null replaces the local value and clearing it brings the built-in template back.
#[test]
fn a_loader_writes_the_template_property_through_its_access() {
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(unnamed), false);
    let access = Chip::TYPE_INFO
        .property("Template")
        .and_then(|property| property.info.access)
        .expect("the template property has an access");
    let node = tree.alloc_typed(Body::default()).id();

    assert!((access.set_text)(&mut tree, chip.id(), "text", Precedence::Local).is_err());
    assert!((access.set_node)(&mut tree, chip.id(), node, Precedence::Local).is_err());
    assert!((access.set_object)(&mut tree, chip.id(), node, Precedence::Local).is_err());
    assert!(chip.get(&tree).template().get().is_some());
    (access.set_null)(&mut tree, chip.id(), Precedence::Local).unwrap();
    assert!(chip.get(&tree).template().get().is_none());
    (access.clear)(&mut tree, chip.id(), Precedence::Local).unwrap();
    assert!(chip.get(&tree).template().get().is_some());
}

// A control that leaves the hook alone still gets its instance.
#[test]
fn a_control_without_a_hook_applies_its_template() {
    #[artic_macros::element]
    #[derive(Debug)]
    struct Quiet {
        #[element(state)]
        #[ui(flatten)]
        template: TemplateState,
    }

    impl artic_element::ElementImpl for Quiet {}

    let baseline = live_counts();
    let quiet = Quiet::default();
    quiet
        .template()
        .set(Some(ControlTemplate::new::<Quiet>(body)));
    let mut tree = UiTree::new();
    let id = tree.alloc_typed(quiet).id();

    run_pass(&mut tree, id);

    assert_eq!(tree.children(TreeKind::Visual, id).count(), 1);
    tree.free(id);
    assert_no_reactive_leaks(baseline);
}

// A node that queues template work but is no registered element leaves the stage unapplied.
#[test]
fn a_queued_node_that_is_not_an_element_is_skipped() {
    #[derive(Debug, artic_macros::UiProperties)]
    struct Plain {
        #[ui(affects = template)]
        active: Property<bool>,
    }

    impl artic_core::Object for Plain {
        fn visit_properties(&self, visitor: &mut artic_core::property::PropertyVisitor<'_>) {
            visitor.visit(&self.active);
        }
    }

    let baseline = live_counts();
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Plain::default()));
    assert!(tree.dirty(id).contains(Affects::TEMPLATE));

    run_pass(&mut tree, id);

    assert!(!tree.dirty(id).contains(Affects::TEMPLATE));
    assert_eq!(tree.len(), 1);
    tree.free(id);
    assert_no_reactive_leaks(baseline);
}
