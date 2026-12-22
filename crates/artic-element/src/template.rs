//! Applies control templates built in Rust or supplied by a UI language.

use crate::{ControlTemplate, Element, ElementTypes, HasState, state_mut};
use artic_core::Object;
use artic_core::error::Chain;
use artic_core::property::{Affects, Property};
use artic_core::reactive::Scope;
use artic_core::tree::{Handle, Names, NodeId, TreeKind, TypedNode, UiTree};
use artic_macros::UiProperties;
use std::any::type_name;

/// A control's template property and current instance.
///
/// The instance's scope owns the reactive nodes created by the factory and the control's
/// hook, including the properties of the template's nodes. Removing an instance frees its
/// root before disposing the scope. A refused replacement leaves the earlier instance in place.
#[derive(Debug, UiProperties)]
pub struct TemplateState {
    /// The template to apply, or `None` to remove the current instance.
    #[ui(affects = template)]
    pub template: Property<Option<ControlTemplate>>,
    /// The instance currently linked to the control.
    applied: Option<Applied>,
}

#[derive(Debug)]
struct Applied {
    template: ControlTemplate,
    root: NodeId,
    scope: Scope,
}

impl Drop for TemplateState {
    fn drop(&mut self) {
        if let Some(applied) = &self.applied {
            applied.scope.dispose_if_reachable();
        }
    }
}

/// An element with a control template.
pub trait Templated: Element + HasState<TemplateState> {
    /// The property that selects the control's visual subtree.
    fn template(&self) -> &Property<Option<ControlTemplate>> {
        &HasState::<TemplateState>::state(self).template
    }
}

impl<T: Element + HasState<TemplateState>> Templated for T {}

/// The named parts of one template instance, available inside [`Element::on_apply_template`].
#[derive(Debug)]
pub struct TemplateCx<'a> {
    control: &'static str,
    parts: Vec<(&'a str, TypedNode)>,
    types: &'a ElementTypes,
}

impl<'a> TemplateCx<'a> {
    /// Records each live part's type before the control is borrowed for the hook.
    pub(crate) fn new(
        control: &'static str,
        names: &'a Names,
        types: &'a ElementTypes,
        tree: &UiTree,
    ) -> Self {
        let parts = names
            .iter()
            .filter_map(|(name, id)| Some((name, tree.typed(id)?)))
            .collect();
        Self {
            control,
            parts,
            types,
        }
    }

    /// Looks up a part by its exact name. Returns `None` for a missing part or, in a release
    /// build, for a part of the wrong type.
    ///
    /// # Panics
    ///
    /// In debug builds, if the named part has a different type.
    #[must_use]
    pub fn part<T: Object>(&self, name: &str) -> Option<Handle<T>> {
        let (_, part) = self.parts.iter().find(|(written, _)| *written == name)?;
        let handle = part.handle::<T>();
        debug_assert!(
            handle.is_some(),
            "{}'s template part {name} is a {}, not a {}",
            self.control,
            self.types
                .type_name(part.type_id())
                .unwrap_or("an unregistered type"),
            type_name::<T>(),
        );
        handle
    }

    /// Looks up a required part by its exact name. Returns `None` in release builds if the
    /// part is missing or has the wrong type.
    ///
    /// # Panics
    ///
    /// In debug builds, if the part is missing or has a different type.
    #[must_use]
    pub fn required_part<T: Object>(&self, name: &str) -> Option<Handle<T>> {
        let part = self.part(name);
        debug_assert!(
            part.is_some(),
            "{}'s template has no part {name}",
            self.control
        );
        part
    }
}

/// Maximum rounds of template work in one pass. All controls already queued share a round.
pub const MAX_TEMPLATE_DEPTH: usize = 64;

/// Applies queued templates under the visual `root`, including those queued by the pass itself.
///
/// A stale root applies nothing. Run this outside any observer so reading the template property
/// creates no subscriptions.
/// A new instance links only in the visual tree. It replaces the old one once its factory and
/// link succeed. In release builds a refusal leaves any earlier instance in place and the pass
/// skips work beyond [`MAX_TEMPLATE_DEPTH`] rounds.
///
/// # Panics
///
/// In debug builds, if a template targets another type, its factory fails, frees the control,
/// returns a freed or linked root or creates a cycle, or the pass exceeds its round limit.
/// A control's hook can also panic on a missing required part or a part of the wrong type.
pub fn apply_templates(tree: &mut UiTree, types: &ElementTypes, root: NodeId) {
    for round in 0..=MAX_TEMPLATE_DEPTH {
        if !tree.contains(root) {
            return;
        }
        let queued = tree.take_dirty(Affects::TEMPLATE, TreeKind::Visual, root);
        if queued.is_empty() {
            return;
        }
        if round == MAX_TEMPLATE_DEPTH {
            debug_assert!(
                false,
                "{} exceeded {MAX_TEMPLATE_DEPTH} template rounds",
                control_name(tree, types, queued[0]),
            );
            return;
        }
        for node in queued {
            apply_one(tree, types, node);
        }
    }
}

fn control_name(tree: &UiTree, types: &ElementTypes, node: NodeId) -> &'static str {
    tree.typed(node)
        .and_then(|node| types.type_name(node.type_id()))
        .unwrap_or("an unregistered type")
}

fn element_mut<'a>(
    tree: &'a mut UiTree,
    types: &ElementTypes,
    node: NodeId,
) -> Option<&'a mut dyn Element> {
    types.element_mut(tree.get_mut(node)?)
}

fn apply_one(tree: &mut UiTree, types: &ElementTypes, node: NodeId) {
    let Some(element) = element_mut(tree, types, node) else {
        return;
    };
    let Some(state) = state_mut::<TemplateState>(element) else {
        return;
    };
    let requested = state.template.get();
    if requested.as_ref() == state.applied.as_ref().map(|old| &old.template) {
        return;
    }
    let Some(template) = requested else {
        if let Some(old) = state.applied.take() {
            old.remove(tree);
        }
        return;
    };
    let old_root = state.applied.as_ref().map(|old| old.root);
    let control = control_name(tree, types, node);
    if !(template.target().is)(tree.get(node).expect("the control is still in the tree")) {
        debug_assert!(
            false,
            "{control} cannot apply a template for {}",
            template.target().rust_path
        );
        return;
    }
    let scope = Scope::new_root();
    let instance = match scope.run(|| template.instantiate(tree, node)) {
        Ok(instance) => instance,
        Err(error) => {
            scope.dispose();
            debug_assert!(false, "{control}'s template failed: {}", Chain(&error));
            return;
        }
    };
    let applied = Applied {
        template,
        root: instance.root,
        scope,
    };
    if !applied.link(tree, node, control, old_root) {
        return;
    }
    let element = element_mut(tree, types, node).expect("the control is still in the tree");
    let state = state_mut::<TemplateState>(element).expect("the control has template state");
    if let Some(old) = state.applied.replace(applied) {
        old.remove(tree);
    }
    let mut cx = TemplateCx::new(control, &instance.names, types, tree);
    let element = element_mut(tree, types, node).expect("the control is still in the tree");
    scope.run(|| element.on_apply_template(&mut cx));
}

impl Applied {
    fn remove(self, tree: &mut UiTree) {
        if tree.contains(self.root) {
            tree.free(self.root);
        }
        self.scope.dispose();
    }

    fn link(
        &self,
        tree: &mut UiTree,
        node: NodeId,
        control: &str,
        old_root: Option<NodeId>,
    ) -> bool {
        let root = self.root;
        let reason = if !tree.contains(node) {
            "factory freed its control"
        } else if !tree.contains(root) {
            "factory returned a freed root"
        } else if TreeKind::ALL
            .into_iter()
            .any(|kind| tree.parent(kind, root).is_some())
        {
            "factory returned a linked root"
        } else if tree.link(TreeKind::Visual, node, None, root).is_err() {
            "factory returned a root that would create a cycle"
        } else {
            return true;
        };
        let subtree = tree.subtree(root);
        let overlaps = old_root.is_some_and(|id| !tree.subtree(id).is_disjoint(&subtree));
        if !subtree.is_empty() && !subtree.contains(&node) && !overlaps {
            tree.free(root);
        }
        self.scope.dispose();
        debug_assert!(false, "{control}'s template {reason}");
        false
    }
}
