//! Controls and factories shared by the debug and release template tests.

use artic_core::property::Affects;
use artic_core::reactive::{assert_no_reactive_leaks, effect, live_counts};
use artic_core::tree::{Handle, Names, NodeId, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementImpl, ElementTypes, OverrideDefaults, TemplateCx, TemplateError,
    TemplateInstance, TemplateLimits, TemplateState, Templated, apply_templates,
};
use artic_macros::element;
use pretty_assertions::assert_eq;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A control that records the parts it finds when a template is applied.
#[element]
#[derive(Debug)]
#[ui(override_defaults)]
pub struct Chip {
    #[element(state)]
    #[ui(flatten)]
    template: TemplateState,
    pub calls: Cell<usize>,
    pub optional: Cell<Option<Handle<Body>>>,
    pub required: Cell<Option<Handle<Body>>>,
    pub require_body: bool,
    pub reset: bool,
}

impl OverrideDefaults for Chip {
    fn override_defaults(&self) {
        self.template()
            .set_default(Some(ControlTemplate::new::<Chip>(body)));
    }
}

impl ElementImpl for Chip {
    fn on_apply_template(&mut self, cx: &mut TemplateCx<'_>) {
        self.calls.set(self.calls.get() + 1);
        if self.require_body {
            self.required.set(cx.required_part("PART_Body"));
        }
        self.optional.set(cx.part("PART_Body"));
        effect(|| {});
        if self.reset {
            self.template()
                .set(Some(ControlTemplate::new::<Chip>(body)));
        }
    }
}

/// The part the chip looks for.
#[element]
#[derive(Debug)]
pub struct Body;

impl ElementImpl for Body {}

/// A part with the wrong type.
#[element]
#[derive(Debug)]
pub struct Other;

impl ElementImpl for Other {}

/// Gives the single part its public name.
fn named(root: NodeId) -> TemplateInstance {
    TemplateInstance {
        root,
        names: Names::new(vec![("PART_Body".into(), root)]),
    }
}

/// A body with the expected name and type.
pub fn body(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    named(tree.alloc_typed(Body::default()).id())
}

/// A body with no part name.
pub fn unnamed(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    TemplateInstance {
        root: tree.alloc_typed(Body::default()).id(),
        names: Names::default(),
    }
}

/// A different type under the expected name.
pub fn wrong_type(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    named(tree.alloc_typed(Other::default()).id())
}

/// A factory error after creating an effect in the new scope.
pub fn failing(_: &mut UiTree, _: NodeId) -> Result<TemplateInstance, TemplateError> {
    effect(|| {});
    Err(TemplateError::new("missing body"))
}

/// Violates the contract by freeing the control before returning the root.
fn frees_control(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    tree.free(control);
    body(tree, control)
}

/// Violates the contract by freeing the new root before returning it.
pub fn freed_root(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    let instance = body(tree, control);
    tree.free(instance.root);
    instance
}

/// A factory must leave the root unlinked in both trees.
pub fn assert_linked_root_refused() {
    for kind in TreeKind::ALL {
        assert_unapplied(
            ControlTemplate::new::<Chip>(move |tree, control| {
                let instance = body(tree, control);
                tree.add_child(kind, control, instance.root);
                instance
            }),
            "factory returned a linked root",
        );
    }
}

/// A cycle refusal must leave the control alive.
pub fn assert_cycle_refused() {
    assert_unapplied(
        ControlTemplate::new::<Chip>(|_, root| TemplateInstance {
            root,
            names: Names::default(),
        }),
        "factory returned a root that would create a cycle",
    );
}

/// Each instance queues one more control for the next round.
pub fn nested(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    let chip = Chip::default();
    chip.template()
        .set(Some(ControlTemplate::new::<Chip>(nested)));
    TemplateInstance {
        root: tree.alloc_typed(chip).id(),
        names: Names::default(),
    }
}

/// Builds a chip with its first request still queued.
fn queued(template: ControlTemplate, required: bool) -> (UiTree, Handle<Chip>) {
    let chip = Chip {
        require_body: required,
        ..Chip::default()
    };
    chip.template().set(Some(template));
    let mut tree = UiTree::new();
    let control = tree.alloc_typed(chip);
    (tree, control)
}

/// A refusal reports its reason in debug builds and returns quietly in release builds.
pub fn assert_refused(expected: &str, pass: impl FnOnce()) {
    if cfg!(debug_assertions) {
        let error = catch_unwind(AssertUnwindSafe(pass)).expect_err("expected a refusal");
        let message = error
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| error.downcast_ref::<&str>().copied())
            .expect("a panic message");
        assert!(
            message.contains(expected),
            "expected {expected:?} in {message:?}"
        );
    } else {
        pass();
    }
}

/// A refusal consumes the request and leaves only the control, without a live template scope.
pub fn assert_unapplied(template: ControlTemplate, expected: &str) {
    let baseline = live_counts();
    let (mut tree, chip) = queued(template, false);
    assert_refused(expected, || {
        apply_templates(
            &mut tree,
            &ElementTypes::from_link_time(),
            chip.id(),
            TemplateLimits::default(),
        );
    });

    assert_eq!(tree.len(), 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    assert_eq!(live_counts().scopes, baseline.scopes);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

/// A factory that freed the control leaves neither a root nor a live scope.
pub fn assert_freed_control_refused() {
    let baseline = live_counts();
    let (mut tree, chip) = queued(ControlTemplate::new::<Chip>(frees_control), false);
    assert_refused("factory freed its control", || {
        apply_templates(
            &mut tree,
            &ElementTypes::from_link_time(),
            chip.id(),
            TemplateLimits::default(),
        );
    });

    assert!(tree.is_empty());
    assert_no_reactive_leaks(baseline);
}

/// Allocates a control with the requested template and applies it.
pub fn apply(template: ControlTemplate, required: bool) -> (UiTree, Handle<Chip>) {
    let (mut tree, control) = queued(template, required);
    apply_templates(
        &mut tree,
        &ElementTypes::from_link_time(),
        control.id(),
        TemplateLimits::default(),
    );
    (tree, control)
}

/// Applies a template to a control whose hook requests another one.
pub fn resetting() -> (UiTree, Handle<Chip>) {
    let mut tree = UiTree::new();
    let control = tree.alloc_typed(Chip {
        reset: true,
        ..Chip::default()
    });
    apply_templates(
        &mut tree,
        &ElementTypes::from_link_time(),
        control.id(),
        TemplateLimits::default(),
    );
    (tree, control)
}
