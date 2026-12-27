//! A refusal, a panic or a replacement frees only the nodes the factory created.

use super::controls::*;
use artic_core::property::Affects;
use artic_core::reactive::{assert_no_reactive_leaks, effect, live_counts};
use artic_core::tree::{Handle, Names, NodeId, TreeKind, UiTree};
use artic_element::{ControlTemplate, TemplateInstance, Templated};
use pretty_assertions::assert_eq;
use std::panic::{AssertUnwindSafe, catch_unwind};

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

/// The message of the panic a pass raises, in either build.
fn panic_message(pass: impl FnOnce()) -> String {
    let error = catch_unwind(AssertUnwindSafe(pass)).expect_err("expected a panic");
    error
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| error.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .expect("a panic message")
}

/// Applies a template that breaks the factory contract over a chip holding an earlier instance.
/// Checks that the pass panics with `expected`, that the earlier instance, the app's node under
/// its own parent and the reactive counts are as they were, and that the request is consumed.
fn assert_breaks_contract(expected: &str, make: impl FnOnce(NodeId) -> ControlTemplate) {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap().id();
    let app_parent = tree.alloc_typed(Body::default()).id();
    let app = tree.alloc_typed(Body::default()).id();
    tree.link_both(app_parent, None, app).unwrap();
    let before = live_counts();
    let count = tree.len();
    chip.get(&tree).template().set(Some(make(app)));

    let message = panic_message(|| run_pass(&mut tree, chip.id()));

    assert!(
        message.contains(expected),
        "expected {expected:?} in {message:?}"
    );
    assert_eq!(tree.len(), count);
    assert_eq!(tree.parent(TreeKind::Visual, root), Some(chip.id()));
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, app), Some(app_parent));
    }
    assert_eq!(chip.get(&tree).calls.get(), 1);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    assert_eq!(live_counts(), before);
    tree.free(app_parent);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A factory that links, moves or frees a node it did not create panics, in both builds.
#[test]
fn a_factory_that_writes_a_node_it_did_not_create_panics() {
    assert_breaks_contract("which the open build scope did not create", |app| {
        ControlTemplate::new::<Chip>(move |tree, control| {
            let instance = body(tree, control);
            tree.add_child(TreeKind::Visual, instance.root, app);
            instance
        })
    });
}

// A factory returns a live, parentless root and names of live nodes it created, in both builds.
#[test]
fn a_factory_returning_a_root_or_name_it_did_not_create_panics() {
    type Case = fn(&mut UiTree, NodeId, NodeId) -> TemplateInstance;
    let cases: [(&str, Case); 11] = [
        ("its root was not created by the call", |_, _, app| {
            TemplateInstance {
                root: app,
                names: Names::default(),
            }
        }),
        ("its root is not live", |tree, control, _| {
            let instance = body(tree, control);
            tree.free(instance.root);
            instance
        }),
        ("its root already has a parent", |tree, control, _| {
            let instance = body(tree, control);
            let parent = body(tree, control).root;
            tree.add_child(TreeKind::Visual, parent, instance.root);
            instance
        }),
        (
            "points to a node the call did not create",
            |tree, control, app| TemplateInstance {
                names: Names::new(vec![("PART_Body".into(), app)]),
                ..unnamed(tree, control)
            },
        ),
        (
            "points to a node that is no longer live",
            |tree, control, _| {
                let part = tree.alloc_typed(Body::default()).id();
                tree.free(part);
                TemplateInstance {
                    names: Names::new(vec![("PART_Body".into(), part)]),
                    ..unnamed(tree, control)
                }
            },
        ),
        ("it created a node outside its root", |tree, control, _| {
            let instance = body(tree, control);
            let _stray = tree.alloc_typed(Body::default());
            instance
        }),
        ("the name PART_Body is given twice", |tree, control, _| {
            let instance = body(tree, control);
            let middle = tree.alloc_typed(Body::default()).id();
            let last = tree.alloc_typed(Body::default()).id();
            tree.add_child(TreeKind::Visual, instance.root, middle);
            tree.add_child(TreeKind::Visual, instance.root, last);
            TemplateInstance {
                names: Names::new(vec![
                    ("PART_Body".into(), instance.root),
                    ("PART_Above".into(), middle),
                    ("PART_Body".into(), last),
                ]),
                ..instance
            }
        }),
        (
            "it created a node the control does not own",
            |tree, control, _| {
                let instance = body(tree, control);
                let (result, _) =
                    tree.build_owned(None, |tree| tree.alloc_typed(Body::default()).id());
                tree.add_child(TreeKind::Visual, instance.root, result.unwrap());
                instance
            },
        ),
        (
            "it created a node the control does not own",
            |tree, control, app| {
                let instance = body(tree, control);
                let (result, _) =
                    tree.build_owned(Some(app), |tree| tree.alloc_typed(Body::default()).id());
                tree.add_child(TreeKind::Visual, instance.root, result.unwrap());
                instance
            },
        ),
        (
            "it created a node the control does not own",
            |tree, control, _| {
                let instance = body(tree, control);
                let earlier = tree.children(TreeKind::Visual, control).next().unwrap();
                let (result, _) =
                    tree.build_owned(Some(earlier), |tree| tree.alloc_typed(Body::default()).id());
                tree.add_child(TreeKind::Visual, instance.root, result.unwrap());
                instance
            },
        ),
        (
            "points to a node the call did not create",
            |tree, control, app| {
                let instance = body(tree, control);
                let last = tree.alloc_typed(Body::default()).id();
                tree.add_child(TreeKind::Visual, instance.root, last);
                TemplateInstance {
                    names: Names::new(vec![
                        ("PART_Body".into(), instance.root),
                        ("PART_Body".into(), last),
                        ("PART_Foreign".into(), app),
                    ]),
                    ..instance
                }
            },
        ),
    ];

    for (expected, build) in cases {
        assert_breaks_contract(expected, |app| {
            ControlTemplate::new::<Chip>(move |tree, control| build(tree, control, app))
        });
    }
}

// An app node linked under a part after the apply is cut loose and kept when the instance goes.
#[test]
fn disposal_detaches_a_node_linked_under_a_part_after_the_apply() {
    for clear in [false, true] {
        let baseline = live_counts();
        let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
        let root = chip.get(&tree).optional.get().unwrap().id();
        let app = tree.alloc_typed(Body::default()).id();
        let below = tree.alloc_typed(Body::default()).id();
        tree.link_both(app, None, below).unwrap();
        tree.link_both(root, None, app).unwrap();

        let next = (!clear).then(|| ControlTemplate::new::<Chip>(unnamed));
        chip.get(&tree).template().set(next);
        run_pass(&mut tree, chip.id());

        assert!(!tree.contains(root), "clear: {clear}");
        assert!(tree.contains(app) && tree.contains(below), "clear: {clear}");
        for kind in TreeKind::ALL {
            assert_eq!(tree.parent(kind, app), None, "clear: {clear}");
            assert_eq!(tree.parent(kind, below), Some(app), "clear: {clear}");
        }
        tree.free(app);
        tree.free(chip.id());
        assert_no_reactive_leaks(baseline);
    }
}

// An instance the app moved under one of its own nodes goes with its control, and the app node
// stays.
#[test]
fn freeing_a_control_frees_its_instance_where_the_app_moved_it() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let root = chip.get(&tree).optional.get().unwrap().id();
    let app = tree.alloc_typed(Body::default()).id();
    assert_eq!(tree.detach(TreeKind::Visual, root), Some(chip.id()));
    tree.add_child(TreeKind::Visual, app, root);

    tree.free(chip.id());

    assert!(!tree.contains(root));
    assert!(tree.contains(app));
    assert_eq!(tree.children(TreeKind::Visual, app).count(), 0);
    tree.free(app);
    assert_no_reactive_leaks(baseline);
}

// A part the app cut out of the instance and linked under its own node goes with the control, and
// the app node stays.
#[test]
fn a_part_cut_from_its_instance_goes_with_the_control() {
    let baseline = live_counts();
    let template = ControlTemplate::new::<Chip>(|tree, _| {
        let root = tree.alloc_typed(Body::default()).id();
        let part = tree.alloc_typed(Body::default()).id();
        tree.add_child(TreeKind::Visual, root, part);
        TemplateInstance {
            root,
            names: Names::new(vec![("PART_Body".into(), part)]),
        }
    });
    let (mut tree, chip) = apply(template, false);
    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let part = tree.children(TreeKind::Visual, root).next().unwrap();
    let app = tree.alloc_typed(Body::default()).id();
    tree.detach(TreeKind::Visual, part);
    tree.add_child(TreeKind::Visual, app, part);

    tree.free(chip.id());

    assert!(!tree.contains(root) && !tree.contains(part));
    assert!(tree.contains(app));
    assert_eq!(tree.children(TreeKind::Visual, app).count(), 0);
    tree.free(app);
    assert_no_reactive_leaks(baseline);
}

// A nested scope owned by a node the factory created passes the contract, and its node goes with
// the control after the app cut it away and linked it elsewhere.
#[test]
fn a_nested_scope_owned_by_a_created_node_passes_and_goes_with_the_control() {
    let baseline = live_counts();
    let template = ControlTemplate::new::<Chip>(|tree, _| {
        let root = tree.alloc_typed(Body::default()).id();
        let part = tree.alloc_typed(Body::default()).id();
        tree.add_child(TreeKind::Visual, root, part);
        let (result, _) =
            tree.build_owned(Some(part), |tree| tree.alloc_typed(Body::default()).id());
        tree.add_child(TreeKind::Visual, part, result.unwrap());
        TemplateInstance {
            root,
            names: Names::new(vec![("PART_Body".into(), part)]),
        }
    });
    let (mut tree, chip) = apply(template, false);
    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let part = tree.children(TreeKind::Visual, root).next().unwrap();
    let nested = tree.children(TreeKind::Visual, part).next().unwrap();
    let app = tree.alloc_typed(Body::default()).id();
    tree.detach(TreeKind::Visual, nested);
    tree.add_child(TreeKind::Visual, app, nested);

    tree.free(chip.id());

    assert!(!tree.contains(nested) && !tree.contains(part));
    assert!(tree.contains(app));
    assert_eq!(tree.children(TreeKind::Visual, app).count(), 0);
    tree.free(app);
    assert_no_reactive_leaks(baseline);
}

/// A template whose instance has a root with one part below it.
fn two_level(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    let root = tree.alloc_typed(Body::default()).id();
    let part = tree.alloc_typed(Body::default()).id();
    tree.add_child(TreeKind::Visual, root, part);
    TemplateInstance {
        root,
        names: Names::new(vec![("PART_Body".into(), part)]),
    }
}

// A replacement that owns a nested scope by a part deep inside the earlier instance is refused, and
// the earlier instance and the control's visual child stay.
#[test]
fn a_replacement_cannot_own_its_nodes_by_the_earlier_instance() {
    let baseline = live_counts();
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(two_level), false);
    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let part = tree.children(TreeKind::Visual, root).next().unwrap();
    let count = tree.len();
    let replacement = ControlTemplate::new::<Chip>(move |tree, control| {
        let instance = body(tree, control);
        let (result, _) =
            tree.build_owned(Some(part), |tree| tree.alloc_typed(Body::default()).id());
        tree.add_child(TreeKind::Visual, instance.root, result.unwrap());
        instance
    });
    chip.get(&tree).template().set(Some(replacement));

    let message = panic_message(|| run_pass(&mut tree, chip.id()));

    assert!(
        message.contains("it created a node the control does not own"),
        "{message:?}"
    );
    assert_eq!(tree.len(), count);
    assert!(tree.contains(root) && tree.contains(part));
    assert_eq!(
        tree.children(TreeKind::Visual, chip.id()).next(),
        Some(root)
    );
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A nested scope owned by the control itself passes, and its node goes with the control.
#[test]
fn a_nested_scope_owned_by_the_control_passes() {
    let baseline = live_counts();
    let template = ControlTemplate::new::<Chip>(|tree, control| {
        let instance = body(tree, control);
        let (result, _) =
            tree.build_owned(Some(control), |tree| tree.alloc_typed(Body::default()).id());
        tree.add_child(TreeKind::Visual, instance.root, result.unwrap());
        instance
    });
    let (mut tree, chip) = apply(template, false);
    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let nested = tree.children(TreeKind::Visual, root).next().unwrap();

    tree.free(chip.id());

    assert!(!tree.contains(nested) && !tree.contains(root));
    assert_no_reactive_leaks(baseline);
}

// The same holds when the moved root holds a control with an instance of its own.
#[test]
fn freeing_a_control_frees_a_moved_nested_instance() {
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
    let app = tree.alloc_typed(Body::default()).id();
    tree.detach(TreeKind::Visual, inner);
    tree.add_child(TreeKind::Visual, app, inner);

    tree.free(outer.id());

    assert!(!tree.contains(inner) && !tree.contains(leaf));
    assert!(tree.contains(app));
    tree.free(app);
    assert_no_reactive_leaks(baseline);
}

// A control the factory created takes its own instance with it when the outer one goes.
#[test]
fn a_nested_instance_goes_with_its_control() {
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
    assert_eq!(live_counts().effects, baseline.effects + 2);

    outer.get(&tree).template().set(None);
    run_pass(&mut tree, outer.id());

    assert!(!tree.contains(inner) && !tree.contains(leaf));
    assert_eq!(live_counts().effects, baseline.effects);
    tree.free(outer.id());
    assert_no_reactive_leaks(baseline);
}
