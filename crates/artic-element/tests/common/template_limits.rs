//! Limits apply to a pass and to each control that started its own chain of instances.

use super::controls::*;
use artic_core::property::Affects;
use artic_core::reactive::{assert_no_reactive_leaks, live_counts};
use artic_core::tree::{Handle, Names, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementTypes, TemplateInstance, TemplateLimits, Templated, apply_templates,
};
use pretty_assertions::assert_eq;
use std::cell::Cell;
use std::rc::Rc;

// Both limits count work in one pass.
#[test]
fn default_template_limits() {
    assert_eq!(TemplateLimits::default().max_nodes(), 65_536);
    assert_eq!(TemplateLimits::default().max_rounds(), 64);
}

// A shorter pass takes the remaining requests without applying them.
#[test]
fn a_lower_round_limit_stops_earlier() {
    let baseline = live_counts();
    let limits = TemplateLimits::default().with_max_rounds(2);
    let mut tree = UiTree::new();
    let chip = tree.alloc_typed(Chip::default());
    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(nested)));
    assert_refused("Chip exceeded 2 template rounds", || {
        apply_templates(
            &mut tree,
            &ElementTypes::from_link_time(),
            chip.id(),
            limits,
        );
    });

    assert_eq!(tree.len(), 3);
    let first = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let child = tree.children(TreeKind::Visual, first).next().unwrap();
    assert!(!tree.dirty(child).contains(Affects::TEMPLATE));
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

/// A root and its child both request the same factory in the next round.
fn doubling(round: usize, attempts: Rc<Cell<(usize, usize)>>) -> ControlTemplate {
    ControlTemplate::new::<Chip>(move |tree, _| {
        let count = attempts.get().1 + 2;
        assert!(count <= 65_538, "the pass kept building after the refusal");
        attempts.set((round, count));
        let next = doubling(round + 1, attempts.clone());
        let [root, child] = [(); 2].map(|_| {
            let chip = Chip::default();
            chip.template().set(Some(next.clone()));
            tree.alloc_typed(chip).id()
        });
        tree.add_child(TreeKind::Visual, root, child);
        TemplateInstance {
            root,
            names: Names::default(),
        }
    })
}

/// Checks every doubling origin and the independent control that hosts them.
fn assert_doubling_stops<const N: usize>(
    limits: TemplateLimits,
    round: usize,
    kept: usize,
    attempted: usize,
) {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let plain = tree.alloc_typed(Chip::default());
    let origins = [(); N].map(|_| {
        let attempts = Rc::new(Cell::new((0, 0)));
        let chip = tree.alloc_typed(Chip::default());
        chip.get(&tree)
            .template()
            .set(Some(doubling(1, attempts.clone())));
        tree.add_child(TreeKind::Visual, plain.id(), chip.id());
        (chip, attempts)
    });
    let expected = format!("Chip exceeded {} template nodes", limits.max_nodes());

    assert_refused(&expected, || {
        apply_templates(
            &mut tree,
            &ElementTypes::from_link_time(),
            plain.id(),
            limits,
        )
    });

    for (chip, attempts) in origins {
        assert_eq!(attempts.get(), (round, attempted));
        assert_eq!(chip.get(&tree).calls.get(), 1);
    }
    assert_plain_instance(&tree, plain);
    assert_eq!(tree.len(), 2 + N * (kept + 1));
    assert_eq!(live_counts().effects, baseline.effects + 1 + N * (kept / 2));
    tree.free(plain.id());
    assert_no_reactive_leaks(baseline);
}

/// Checks that the other origin got its own linked instance.
fn assert_plain_instance(tree: &UiTree, plain: Handle<Chip>) {
    let body = plain.get(tree).optional.get().expect("the default body");
    assert_eq!(tree.parent(TreeKind::Visual, body.id()), Some(plain.id()));
    assert_eq!(plain.get(tree).calls.get(), 1);
    assert!(!tree.dirty(plain.id()).contains(Affects::TEMPLATE));
}

// Round 16 starts at 65,534 nodes. The first pair fits at 65,536 and the next would reach 65,538.
// node -e 'let n=2*(2**15-1); console.log(n,n+2,n+4)'
#[test]
fn a_doubling_template_is_refused_at_65_536_nodes() {
    assert_doubling_stops::<1>(TemplateLimits::default(), 16, 65_536, 65_538);
}

// Both origins reach six nodes in round two and attempt eight in round three.
#[test]
fn a_lower_node_budget_refuses_earlier() {
    assert_doubling_stops::<2>(TemplateLimits::default().with_max_nodes(6), 3, 6, 8);
}

/// Builds one instance with a named root and enough children to reach `count` nodes.
fn wide_template(count: usize) -> ControlTemplate {
    ControlTemplate::new::<Chip>(move |tree, control| {
        let instance = body(tree, control);
        for _ in 1..count {
            let child = tree.alloc_typed(Body::default()).id();
            tree.add_child(TreeKind::Visual, instance.root, child);
        }
        instance
    })
}

// Three nodes fit exactly. Four would exceed the same budget by one.
#[test]
fn an_exact_fit_applies_and_one_more_is_refused() {
    let baseline = live_counts();
    let limits = TemplateLimits::default().with_max_nodes(3);
    let types = ElementTypes::from_link_time();
    let mut tree = UiTree::new();
    let chip = tree.alloc_typed(Chip::default());
    chip.get(&tree).template().set(Some(wide_template(3)));
    apply_templates(&mut tree, &types, chip.id(), limits);
    let root = chip.get(&tree).optional.get().unwrap().id();
    assert_eq!(tree.len(), 4);

    chip.get(&tree).template().set(Some(wide_template(4)));
    assert_refused("Chip exceeded 3 template nodes", || {
        apply_templates(&mut tree, &types, chip.id(), limits);
    });

    assert_eq!(tree.len(), 4);
    assert_eq!(tree.parent(TreeKind::Visual, root), Some(chip.id()));
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A refusal ends one origin's work. The next queued control can still build its body.
#[test]
fn only_the_refused_origin_stops() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let first = tree.alloc_typed(Chip::default());
    let plain = tree.alloc_typed(Chip::default());
    tree.add_child(TreeKind::Visual, first.id(), plain.id());
    let attempts = Rc::new(Cell::new((0, 0)));
    first
        .get(&tree)
        .template()
        .set(Some(doubling(1, attempts.clone())));
    assert_refused("Chip exceeded 1 template nodes", || {
        apply_templates(
            &mut tree,
            &ElementTypes::from_link_time(),
            first.id(),
            TemplateLimits::default().with_max_nodes(1),
        );
    });

    assert_eq!(attempts.get(), (1, 2));
    assert_eq!(tree.len(), 3);
    assert_eq!(first.get(&tree).calls.get(), 0);
    assert_plain_instance(&tree, plain);
    assert!(!tree.dirty(first.id()).contains(Affects::TEMPLATE));
    tree.free(first.id());
    assert_no_reactive_leaks(baseline);
}

// The 257 controls create 65,792 nodes between them, only 256 per origin.
#[test]
fn a_wide_app_is_never_refused() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let root = tree.alloc_typed(Body::default()).id();
    let template = wide_template(256);
    let controls = [(); 257].map(|_| {
        let chip = tree.alloc_typed(Chip::default());
        chip.get(&tree).template().set(Some(template.clone()));
        tree.add_child(TreeKind::Visual, root, chip.id());
        chip
    });

    run_pass(&mut tree, root);

    assert_eq!(tree.len(), 1 + 257 + 65_792);
    for chip in controls {
        assert_eq!(chip.get(&tree).calls.get(), 1);
    }
    tree.free(root);
    assert_no_reactive_leaks(baseline);
}

// Each round applies one level, leaving the last control with no template children.
#[test]
fn self_instantiating_template_stops_at_the_bound() {
    let baseline = live_counts();
    let (mut tree, mut chip) = queued(ControlTemplate::new::<Chip>(nested), false);
    let root = chip.id();
    assert_refused("Chip exceeded 64 template rounds", || {
        run_pass(&mut tree, root)
    });
    for _ in 0..TemplateLimits::default().max_rounds() {
        assert_eq!(chip.get(&tree).calls.get(), 1);
        let child = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
        chip = tree.handle::<Chip>(child).unwrap();
    }

    assert_eq!(tree.len(), TemplateLimits::default().max_rounds() + 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    tree.free(root);
    assert_no_reactive_leaks(baseline);
}
