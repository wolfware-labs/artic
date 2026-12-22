//! Controls and factories shared by the debug and release template tests.

use artic_core::reactive::effect;
use artic_core::tree::{Handle, Names, NodeId, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementImpl, ElementTypes, OverrideDefaults, TemplateCx, TemplateInstance,
    TemplateState, Templated, apply_templates,
};
use artic_macros::element;
use artic_registry::TemplateError;
use std::cell::Cell;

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
pub fn frees_control(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    tree.free(control);
    body(tree, control)
}

/// Violates the contract by freeing the new root before returning it.
pub fn freed_root(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    let instance = body(tree, control);
    tree.free(instance.root);
    instance
}

/// Violates the contract by linking the new root before returning it.
pub fn linked(tree: &mut UiTree, control: NodeId) -> TemplateInstance {
    let instance = body(tree, control);
    tree.add_child(TreeKind::Visual, control, instance.root);
    instance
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

/// Allocates a control with the requested template and applies it.
pub fn apply(template: ControlTemplate, required: bool) -> (UiTree, Handle<Chip>) {
    let chip = Chip {
        require_body: required,
        ..Chip::default()
    };
    chip.template().set(Some(template));
    let mut tree = UiTree::new();
    let control = tree.alloc_typed(chip);
    apply_templates(&mut tree, &ElementTypes::from_link_time(), control.id());
    (tree, control)
}

/// Applies a template to a control whose hook requests another one.
pub fn resetting() -> (UiTree, Handle<Chip>) {
    let mut tree = UiTree::new();
    let control = tree.alloc_typed(Chip {
        reset: true,
        ..Chip::default()
    });
    apply_templates(&mut tree, &ElementTypes::from_link_time(), control.id());
    (tree, control)
}
