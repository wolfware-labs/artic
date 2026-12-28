//! Controls and factories shared by the debug and release template tests.

use artic_core::property::{Affects, AttachedKey, Inheritance};
use artic_core::reactive::{Scope, assert_no_reactive_leaks, effect, live_counts};
use artic_core::tree::{Handle, Names, NodeId, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementImpl, ElementTypes, OverrideDefaults, TemplateCx, TemplateError,
    TemplateInstance, TemplateLimits, TemplateState, Templated, apply_templates, templated_parent,
};
use artic_macros::element;
use pretty_assertions::assert_eq;
use std::any::type_name;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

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

/// A template whose instance has a root with one part below it.
pub fn two_level(tree: &mut UiTree, _: NodeId) -> TemplateInstance {
    let root = tree.alloc_typed(Body::default()).id();
    let part = tree.alloc_typed(Body::default()).id();
    tree.add_child(TreeKind::Visual, root, part);
    TemplateInstance {
        root,
        names: Names::new(vec![("PART_Body".into(), part)]),
    }
}

/// A two-level template whose part owns a nested build scope holding one node linked under it.
pub fn scoped_under_part(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    let instance = two_level(tree, control);
    let part = instance
        .names
        .get("PART_Body")
        .expect("two_level names its part");
    let (result, _) = tree.build_owned(Some(part), |tree| tree.alloc_typed(Body::default()).id());
    tree.add_child(TreeKind::Visual, part, result.unwrap());
    instance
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

/// Wraps `build`, which names its part `PART_Body`, with an effect in the template's scope that
/// reads the control's and the part's `IsEnabled` and adds one to `runs` each time it runs.
pub fn watching(
    runs: &Rc<Cell<usize>>,
    build: fn(&mut UiTree, NodeId) -> TemplateInstance,
) -> impl Fn(&mut UiTree, NodeId) -> TemplateInstance + use<> {
    let runs = Rc::clone(runs);
    move |tree, control| {
        let instance = build(tree, control);
        let part = instance
            .names
            .get("PART_Body")
            .expect("build names its part");
        let mine = tree
            .get_as::<Body>(part)
            .expect("the part is a body")
            .interaction
            .is_enabled;
        let theirs = tree
            .get_as::<Chip>(control)
            .expect("the control is a chip")
            .interaction
            .is_enabled;
        let runs = Rc::clone(&runs);
        effect(move || {
            theirs.get();
            mine.get();
            runs.set(runs.get() + 1);
        });
        instance
    }
}

/// Builds a chip with its first request still queued.
pub fn queued(template: ControlTemplate, required: bool) -> (UiTree, Handle<Chip>) {
    let chip = Chip {
        require_body: required,
        ..Chip::default()
    };
    chip.template().set(Some(template));
    let mut tree = UiTree::new();
    let control = tree.alloc_typed(chip);
    (tree, control)
}

/// Runs the template pass with the linked element types and default limits.
pub fn run_pass(tree: &mut UiTree, root: NodeId) {
    apply_templates(
        tree,
        &ElementTypes::from_link_time(),
        root,
        TemplateLimits::default(),
    );
}

/// A refusal reports its reason in debug builds and returns quietly in release builds.
pub fn assert_refused(expected: &str, pass: impl FnOnce()) {
    check_refusals(pass, |message| {
        assert!(
            message.contains(expected),
            "expected {expected:?} in {message:?}"
        );
    });
}

/// Checks the final panic in debug builds and runs the same pass in release builds.
fn check_refusals(pass: impl FnOnce(), check: impl FnOnce(&str)) {
    if cfg!(debug_assertions) {
        let error = catch_unwind(AssertUnwindSafe(pass)).expect_err("expected a refusal");
        let message = error
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| error.downcast_ref::<&str>().copied())
            .expect("a panic message");
        check(message);
    } else {
        pass();
    }
}

/// A refusal consumes the request and leaves only the control, without a live template scope.
pub fn assert_unapplied(template: ControlTemplate, expected: &str) {
    let baseline = live_counts();
    let (mut tree, chip) = queued(template, false);
    assert_refused(expected, || {
        run_pass(&mut tree, chip.id());
    });

    assert_eq!(tree.len(), 1);
    assert_eq!(chip.get(&tree).calls.get(), 0);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    assert_eq!(live_counts().scopes, baseline.scopes);
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

/// Allocates a control with the requested template and applies it.
pub fn apply(template: ControlTemplate, required: bool) -> (UiTree, Handle<Chip>) {
    let (mut tree, control) = queued(template, required);
    run_pass(&mut tree, control.id());
    (tree, control)
}

/// A mismatched target must be refused before the factory runs.
fn wrong_target() -> ControlTemplate {
    ControlTemplate::new::<Other>(|_, _| panic!("wrong target"))
}

/// The control and target in a wrong-target diagnostic.
fn wrong_target_message() -> String {
    format!(
        "{} cannot apply a template for {}",
        type_name::<Chip>(),
        type_name::<Other>()
    )
}

// The target must match the control before the factory runs.
#[test]
fn template_for_another_type_is_refused() {
    let reason = wrong_target_message();
    assert_unapplied(
        wrong_target(),
        &format!("the template pass refused 1 request:\n- {reason}"),
    );
}

/// Runs a group of bad requests and checks that the pass consumed and cleaned up all of them.
fn assert_all_refused<const N: usize>(templates: [ControlTemplate; N], check: impl FnOnce(&str)) {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let root = tree.alloc_typed(Body::default()).id();
    let chips = templates.map(|template| {
        let chip = tree.alloc_typed(Chip::default());
        chip.get(&tree).template().set(Some(template));
        tree.add_child(TreeKind::Visual, root, chip.id());
        chip
    });

    check_refusals(|| run_pass(&mut tree, root), check);

    assert_eq!(tree.len(), N + 1);
    for chip in chips {
        assert_eq!(chip.get(&tree).calls.get(), 0);
        assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    }
    assert_eq!(live_counts().scopes, baseline.scopes);
    tree.free(root);
    assert_no_reactive_leaks(baseline);
}

// The pass reports both reasons together regardless of the order of the requests.
#[test]
fn two_refusals_in_one_pass_are_reported_together() {
    let templates = [wrong_target(), ControlTemplate::fallible::<Chip>(failing)];
    assert_all_refused(templates, |message| {
        let mut lines = message.lines();
        assert_eq!(lines.next(), Some("the template pass refused 2 requests:"));
        let reasons: Vec<_> = lines.collect();
        assert_eq!(reasons.len(), 2);
        let target = format!("- {}", wrong_target_message());
        let factory = format!(
            "- {}'s template failed: the template could not be built: missing body",
            type_name::<Chip>()
        );
        assert!(reasons.contains(&target.as_str()), "{message}");
        assert!(reasons.contains(&factory.as_str()), "{message}");
    });
}

// Ten reasons fit exactly. With twelve refusals the pass counts the two it omits.
#[test]
fn a_long_refusal_list_is_cut() {
    let listed = format!("\n- {}", wrong_target_message()).repeat(10);
    assert_all_refused([(); 10].map(|_| wrong_target()), |message| {
        assert_eq!(
            message,
            format!("the template pass refused 10 requests:{listed}")
        );
    });
    assert_all_refused([(); 12].map(|_| wrong_target()), |message| {
        assert_eq!(
            message,
            format!("the template pass refused 12 requests:{listed}\nand 2 more")
        );
    });
}

// A local type's full name includes the function that defines it.
#[test]
fn local_control_name() {
    let baseline = live_counts();
    #[element]
    #[derive(Debug)]
    struct Local {
        #[element(state)]
        #[ui(flatten)]
        template: TemplateState,
    }

    impl ElementImpl for Local {}

    let local = Local::default();
    local
        .template()
        .set(Some(ControlTemplate::fallible::<Local>(failing)));
    let mut tree = UiTree::new();
    let id = tree.alloc_typed(local).id();
    assert_refused(
        &format!("{}'s template failed", type_name::<Local>()),
        || {
            run_pass(&mut tree, id);
        },
    );

    assert_eq!(tree.len(), 1);
    assert!(!tree.dirty(id).contains(Affects::TEMPLATE));
    tree.free(id);
    assert_no_reactive_leaks(baseline);
}

// A factory error reaches the diagnostic with its cause.
#[test]
fn a_failing_factory_is_refused() {
    assert_unapplied(
        ControlTemplate::fallible::<Chip>(failing),
        "the template could not be built: missing body",
    );
}

// Repeated requests from a hook stop after the default round limit.
#[test]
fn hook_resetting_its_own_template_ends() {
    let baseline = live_counts();
    let mut tree = UiTree::new();
    let chip = tree.alloc_typed(Chip {
        reset: true,
        ..Chip::default()
    });
    assert_refused("Chip exceeded 64 template rounds", || {
        run_pass(&mut tree, chip.id())
    });

    assert_eq!(
        chip.get(&tree).calls.get(),
        TemplateLimits::default().max_rounds()
    );
    assert_eq!(tree.len(), 2);
    assert!(!tree.dirty(chip.id()).contains(Affects::TEMPLATE));
    tree.free(chip.id());
    assert_no_reactive_leaks(baseline);
}

// A part of an instance names the control whose template built it.
#[test]
fn templated_parent_names_the_control() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let part = chip.get(&tree).optional.get().unwrap().id();

    assert_eq!(templated_parent(&tree, part), Some(chip.id()));
}

// A control inside an instance is built for the outer one and builds its own parts.
#[test]
fn a_nested_node_names_its_own_control() {
    let template = ControlTemplate::new::<Chip>(|tree, _| TemplateInstance {
        root: tree.alloc_typed(Chip::default()).id(),
        names: Names::default(),
    });
    let (tree, outer) = apply(template, false);
    let inner = tree.children(TreeKind::Visual, outer.id()).next().unwrap();
    let leaf = tree.get_as::<Chip>(inner).unwrap().optional.get().unwrap();

    assert_eq!(templated_parent(&tree, inner), Some(outer.id()));
    assert_eq!(templated_parent(&tree, leaf.id()), Some(inner));
}

// A node built in a scope a part owns names that part, and the part and root name the control.
#[test]
fn a_node_of_a_nested_scope_names_the_part_that_owns_it() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(scoped_under_part), false);
    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let part = tree.children(TreeKind::Visual, root).next().unwrap();
    let nested = tree.children(TreeKind::Visual, part).next().unwrap();

    assert_eq!(templated_parent(&tree, nested), Some(part));
    assert_eq!(templated_parent(&tree, part), Some(chip.id()));
    assert_eq!(templated_parent(&tree, root), Some(chip.id()));
}

// The control itself and a node the app made are built for no control.
#[test]
fn a_node_outside_any_instance_has_none() {
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let app = tree.alloc_typed(Body::default()).id();

    assert_eq!(templated_parent(&tree, chip.id()), None);
    assert_eq!(templated_parent(&tree, app), None);
}

static ACCENT: AttachedKey<i32> =
    AttachedKey::new("Accent", Affects::RENDER, Inheritance::Replace, || 0);

// A disabled control disables the parts of its instance, whatever they set themselves.
#[test]
fn a_disabled_control_disables_its_parts() {
    let (tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let part = chip.get(&tree).optional.get().unwrap();
    assert!(part.get(&tree).interaction.is_enabled.get());

    chip.get(&tree).interaction.is_enabled.set(false);

    assert!(!part.get(&tree).interaction.is_enabled.get());
}

// An attached value set above the control reaches a part that holds the same key.
#[test]
fn an_inherited_attached_value_reaches_the_parts() {
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    let part = chip.get(&tree).optional.get().unwrap();
    let held = tree.attached_property(part.id(), &ACCENT);
    let host = tree.alloc_typed(Body::default()).id();
    tree.add_child(TreeKind::Logical, host, chip.id());

    tree.attached_property(host, &ACCENT).set(5);

    assert_eq!(held.get(), 5);
    assert_eq!(tree.attached(part.id(), &ACCENT), 5);
}

// A replacement instance follows the control as the first one did.
#[test]
fn replacing_the_template_keeps_inheritance() {
    let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
    chip.get(&tree).interaction.is_enabled.set(false);

    chip.get(&tree)
        .template()
        .set(Some(ControlTemplate::new::<Chip>(unnamed)));
    run_pass(&mut tree, chip.id());

    let root = tree.children(TreeKind::Visual, chip.id()).next().unwrap();
    let part = tree.handle::<Body>(root).unwrap();
    assert!(!part.get(&tree).interaction.is_enabled.get());
}

// Removing an instance frees its parts without re-running what read their inherited values.
#[test]
fn replacing_or_clearing_the_template_runs_no_effect_on_the_old_parts() {
    for clear in [false, true] {
        let (mut tree, chip) = apply(ControlTemplate::new::<Chip>(body), false);
        let part = chip.get(&tree).optional.get().unwrap();
        let enabled = part.get(&tree).interaction.is_enabled;
        let runs = Rc::new(Cell::new(0));
        let seen = runs.clone();
        let scope = Scope::new_root();
        scope.run(|| {
            effect(move || {
                enabled.get();
                seen.set(seen.get() + 1);
            });
        });
        assert_eq!(runs.get(), 1);

        let next = (!clear).then(|| ControlTemplate::new::<Chip>(unnamed));
        chip.get(&tree).template().set(next);
        run_pass(&mut tree, chip.id());

        assert_eq!(runs.get(), 1, "clear: {clear}");
        scope.dispose();
        tree.free(chip.id());
    }
}
