//! Applies control templates built in Rust or supplied by a UI language.

use crate::{
    ControlTemplate, Element, ElementTypes, HasState, TemplateError, TemplateInstance, state_mut,
};
use artic_core::Object;
use artic_core::error::Chain;
use artic_core::property::{Affects, Property};
use artic_core::reactive::Scope;
use artic_core::tree::{Handle, Names, NodeId, Owned, TreeKind, TypedNode, UiTree};
use artic_macros::UiProperties;
use std::any::type_name;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::panic::resume_unwind;

/// A control's template property and current instance.
///
/// The instance owns the nodes its factory created and a scope that holds the reactive nodes
/// created by the factory and the control's hook, including the properties of the template's
/// nodes. Removing an instance frees the nodes it owns and disposes the scope. A node the app
/// linked under one of them after the apply is detached and kept. A refused replacement leaves
/// the earlier instance in place.
#[derive(Debug, UiProperties)]
pub struct TemplateState {
    /// The template to apply, or `None` to remove the current instance.
    #[ui(affects = template)]
    pub template: Property<Option<ControlTemplate>>,
    /// The instance currently linked to the control.
    applied: Option<Instance>,
}

/// One built instance: what the control asked for, what its factory created and the scope of it.
#[derive(Debug)]
struct Instance {
    template: ControlTemplate,
    control: NodeId,
    owned: Owned,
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

/// Inclusive limits for one template pass. By default the pass runs up to 64 rounds and
/// each origin control can create up to 65,536 nodes across all its instances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateLimits {
    max_rounds: usize,
    max_nodes: usize,
}

impl Default for TemplateLimits {
    fn default() -> Self {
        Self {
            max_rounds: 64,
            max_nodes: 65_536,
        }
    }
}

impl TemplateLimits {
    /// The maximum number of rounds. All controls queued at the start of a round share it.
    #[must_use]
    pub const fn max_rounds(&self) -> usize {
        self.max_rounds
    }

    /// Sets how many rounds of requests the pass can apply.
    #[must_use]
    pub const fn with_max_rounds(mut self, max: usize) -> Self {
        self.max_rounds = max;
        self
    }

    /// The maximum number of nodes allocated by factories for one origin control.
    /// Controls created by those factories share that origin's budget. Allocations count
    /// even if the factory frees the nodes. The pass checks the count after the factory returns.
    #[must_use]
    pub const fn max_nodes(&self) -> usize {
        self.max_nodes
    }

    /// Sets how many nodes one origin can create across all rounds of the pass.
    #[must_use]
    pub const fn with_max_nodes(mut self, max: usize) -> Self {
        self.max_nodes = max;
        self
    }
}

/// The owner of `node` ([`UiTree::owner`]): the node whose build scope created it.
///
/// A node an instance's factory created directly, its root and parts included, names the control
/// the instance belongs to. A control inside an instance names the outer control, and the parts of
/// its own instance name it. A node the factory built in a nested scope owned by one of its created
/// nodes, such as a part, names that node, not the control. The result is `None` for a node built
/// outside any build scope or in a scope with no owner, such as the app's own, and for a stale id.
/// A node built later with `build_owned(Some(x), ..)` names `x`.
///
/// Whether a binding to the templated parent resolves past an owning part up to the control is
/// decided in #85.
#[must_use]
pub fn templated_parent(tree: &UiTree, node: NodeId) -> Option<NodeId> {
    tree.owner(node)
}

/// Applies queued templates under the visual `root`, including those queued by the pass itself.
///
/// A stale root applies nothing. Run this outside any observer so reading the template property
/// creates no subscriptions. A factory runs in an owned build scope
/// ([`UiTree::build_owned`]), so it may write only nodes it created. A new instance links only in
/// the visual tree. It replaces the old one once its factory and link succeed. A refusal frees
/// only nodes the factory created.
///
/// Each control created outside the pass starts a separate node budget. A refusal leaves any
/// earlier instance in place if the control survives. Exceeding the node limit stops work for
/// that origin alone. Exceeding the round limit stops the whole pass.
///
/// # Panics
///
/// In debug builds the pass panics once, after it finishes, if it refused any requests. It
/// reports up to ten reasons. A refusal can mean a wrong target, a factory error or a limit
/// exceeded.
///
/// A factory that breaks its contract panics in both builds, at once. It breaks it by writing a
/// node it did not create (the build scope's panic, at the faulty call), by returning a root it did
/// not create, that is freed or that has a parent, by leaving a node it created that is still live
/// and neither the root nor reachable from it through child links of either tree, by naming a
/// part that is not a live node it created, by giving a name twice, or by creating a node the
/// control does not own: every node it creates is owned by the control or by a node it created, so
/// a nested scope with no owner or another owner breaks it. The pass then cleans up what the
/// factory created and keeps the earlier instance. A factory's own panic gets the same cleanup and
/// resumes unchanged.
/// The rest of that round's queue stays unapplied because taking it already cleared the stage. A
/// panic resumes at once, so refusals recorded earlier in that pass are not reported. In debug
/// builds a control's hook can also panic on a missing required part or a part of the wrong type.
pub fn apply_templates(
    tree: &mut UiTree,
    types: &ElementTypes,
    root: NodeId,
    limits: TemplateLimits,
) {
    let mut pass = Pass {
        types,
        limits,
        origins: HashMap::new(),
        budgets: Vec::new(),
        refusals: Vec::new(),
    };
    for round in 0..=limits.max_rounds() {
        if !tree.contains(root) {
            break;
        }
        let queued = tree.take_dirty(Affects::TEMPLATE, TreeKind::Visual, root);
        if queued.is_empty() {
            break;
        }
        if round == limits.max_rounds() {
            pass.refusals.push(Refusal::Rounds {
                control: control_name(tree, types, queued[0]),
                limit: limits.max_rounds(),
            });
            break;
        }
        for node in queued {
            if let Err(refusal) = pass.apply_one(tree, node) {
                pass.refusals.push(refusal);
            }
        }
    }
    debug_assert!(pass.refusals.is_empty(), "{}", Refusals(&pass.refusals));
}

/// A node and every node its factory creates share one entry in `budgets`.
struct Pass<'a> {
    types: &'a ElementTypes,
    limits: TemplateLimits,
    origins: HashMap<NodeId, usize>,
    budgets: Vec<Budget>,
    refusals: Vec<Refusal>,
}

struct Budget {
    control: &'static str,
    remaining: Option<usize>,
}

enum Refusal {
    WrongTarget {
        control: &'static str,
        target: &'static str,
    },
    FactoryFailed {
        control: &'static str,
        error: TemplateError,
    },
    NodeBudget {
        origin: &'static str,
        limit: usize,
    },
    Rounds {
        control: &'static str,
        limit: usize,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongTarget { control, target } => {
                write!(f, "{control} cannot apply a template for {target}")
            }
            Self::FactoryFailed { control, error } => {
                write!(f, "{control}'s template failed: {}", Chain(error))
            }
            Self::NodeBudget { origin, limit } => {
                write!(f, "{origin} exceeded {limit} template nodes")
            }
            Self::Rounds { control, limit } => {
                write!(f, "{control} exceeded {limit} template rounds")
            }
        }
    }
}

const MAX_LISTED: usize = 10;

struct Refusals<'a>(&'a [Refusal]);

impl fmt::Display for Refusals<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.0.len();
        let noun = if count == 1 { "request" } else { "requests" };
        write!(f, "the template pass refused {count} {noun}:")?;
        for refusal in self.0.iter().take(MAX_LISTED) {
            write!(f, "\n- {refusal}")?;
        }
        if count > MAX_LISTED {
            write!(f, "\nand {} more", count - MAX_LISTED)?;
        }
        Ok(())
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

impl Pass<'_> {
    fn apply_one(&mut self, tree: &mut UiTree, node: NodeId) -> Result<(), Refusal> {
        let origin = self.origins.get(&node).copied();
        if origin.is_some_and(|index| self.budgets[index].remaining.is_none()) {
            return Ok(());
        }
        let Some(element) = element_mut(tree, self.types, node) else {
            return Ok(());
        };
        let Some(state) = state_mut::<TemplateState>(element) else {
            return Ok(());
        };
        let requested = state.template.get();
        if requested.as_ref() == state.applied.as_ref().map(|old| &old.template) {
            return Ok(());
        }
        let Some(template) = requested else {
            if let Some(old) = state.applied.take() {
                old.dispose(tree);
            }
            return Ok(());
        };
        let control = control_name(tree, self.types, node);
        if !(template.target().is)(tree.get(node).expect("the control is still in the tree")) {
            return Err(Refusal::WrongTarget {
                control,
                target: template.target().rust_path,
            });
        }
        let origin = origin.unwrap_or_else(|| {
            let index = self.budgets.len();
            self.budgets.push(Budget {
                control,
                remaining: Some(self.limits.max_nodes()),
            });
            self.origins.insert(node, index);
            index
        });
        let (instance, names) = self.build(tree, node, control, origin, template)?;
        let scope = instance.scope;
        let element =
            element_mut(tree, self.types, node).expect("the control is still in the tree");
        let state = state_mut::<TemplateState>(element).expect("the control has template state");
        if let Some(old) = state.applied.replace(instance) {
            old.dispose(tree);
        }
        let mut cx = TemplateCx::new(control, &names, self.types, tree);
        let element =
            element_mut(tree, self.types, node).expect("the control is still in the tree");
        scope.run(|| element.on_apply_template(&mut cx));
        Ok(())
    }

    /// Builds one instance in an owned scope, charges its nodes to `origin`, checks the factory's
    /// contract and links its root under `node`.
    fn build(
        &mut self,
        tree: &mut UiTree,
        node: NodeId,
        control: &'static str,
        origin: usize,
        template: ControlTemplate,
    ) -> Result<(Instance, Names), Refusal> {
        let scope = Scope::new_root();
        let (outcome, owned) = tree.build_owned(Some(node), |tree| {
            scope.run(|| template.instantiate(tree, node))
        });
        let result = match outcome {
            Ok(result) => result,
            Err(panic) => {
                dispose(tree, node, &owned, scope);
                resume_unwind(panic);
            }
        };
        let budget = &mut self.budgets[origin];
        budget.remaining = budget
            .remaining
            .and_then(|left| left.checked_sub(owned.len()));
        if budget.remaining.is_none() {
            dispose(tree, node, &owned, scope);
            return Err(Refusal::NodeBudget {
                origin: budget.control,
                limit: self.limits.max_nodes(),
            });
        }
        let instance = match result {
            Ok(instance) => instance,
            Err(error) => {
                dispose(tree, node, &owned, scope);
                return Err(Refusal::FactoryFailed { control, error });
            }
        };
        if let Some(breach) = contract_breach(tree, node, &owned, &instance) {
            dispose(tree, node, &owned, scope);
            panic!("{control}'s template factory broke its contract: {breach}");
        }
        tree.link(TreeKind::Visual, node, None, instance.root)
            .expect(
                "the root is a parentless node the factory created, and the control predates it",
            );
        self.origins
            .extend(owned.as_slice().iter().map(|&id| (id, origin)));
        let built = Instance {
            template,
            control: node,
            owned,
            scope,
        };
        Ok((built, instance.names))
    }
}

/// What a factory's result gets wrong that its build scope could not stop: a root that is not a
/// live, parentless node the call created, a node it created that is still live and neither the
/// root nor reachable from it through child links of either tree, a name that points to a node
/// that is not a live one it created, a name given twice, or a created node whose owner is neither
/// `control` nor a node the call created, such as one built in a nested scope that has no owner or
/// is owned by the earlier instance.
fn contract_breach(
    tree: &UiTree,
    control: NodeId,
    owned: &Owned,
    instance: &TemplateInstance,
) -> Option<String> {
    let created: HashSet<NodeId> = owned.as_slice().iter().copied().collect();
    if !created.contains(&instance.root) {
        return Some("its root was not created by the call".to_owned());
    }
    if !tree.contains(instance.root) {
        return Some("its root is not live".to_owned());
    }
    if TreeKind::ALL
        .into_iter()
        .any(|kind| tree.parent(kind, instance.root).is_some())
    {
        return Some("its root already has a parent".to_owned());
    }
    if owned.as_slice().iter().any(|&id| {
        tree.contains(id)
            && !tree
                .owner(id)
                .is_some_and(|owner| owner == control || created.contains(&owner))
    }) {
        return Some("it created a node the control does not own".to_owned());
    }
    let under_root = tree.subtree(instance.root);
    if owned
        .as_slice()
        .iter()
        .any(|&id| tree.contains(id) && !under_root.contains(&id))
    {
        return Some("it created a node outside its root".to_owned());
    }
    let foreign = instance.names.iter().find_map(|(name, id)| {
        if !created.contains(&id) {
            Some(format!(
                "the name {name} points to a node the call did not create"
            ))
        } else if !tree.contains(id) {
            Some(format!(
                "the name {name} points to a node that is no longer live"
            ))
        } else {
            None
        }
    });
    foreign.or_else(|| {
        repeated_name(&instance.names).map(|name| format!("the name {name} is given twice"))
    })
}

/// A name `names` gives more than once, if any. Of several, the first in sorted order.
fn repeated_name(names: &Names) -> Option<&str> {
    let mut sorted: Vec<&str> = names.iter().map(|(name, _)| name).collect();
    sorted.sort_unstable();
    sorted
        .windows(2)
        .find(|pair| pair[0] == pair[1])
        .map(|pair| pair[0])
}

/// Whether `node` was built for `control`: its owner, or that owner's owner, and so on, is
/// `control`.
fn belongs_to(tree: &UiTree, node: NodeId, control: NodeId) -> bool {
    let mut at = node;
    while let Some(owner) = tree.owner(at) {
        if owner == control {
            return true;
        }
        at = owner;
    }
    false
}

/// Frees what an instance's build created and disposes its scope. A node linked under a created
/// node that was not built for `control` is detached first and kept, so only nodes the factory
/// created, and the instances of the controls among them, are freed.
fn dispose(tree: &mut UiTree, control: NodeId, owned: &Owned, scope: Scope) {
    let mut kept = Vec::new();
    for &node in owned.as_slice() {
        for kind in TreeKind::ALL {
            kept.extend(
                tree.children(kind, node)
                    .filter(|&child| !belongs_to(tree, child, control))
                    .map(|child| (kind, child)),
            );
        }
    }
    for (kind, child) in kept {
        tree.detach(kind, child);
    }
    for &node in owned.as_slice() {
        if tree.contains(node) {
            tree.free(node);
        }
    }
    scope.dispose();
}

impl Instance {
    /// Removes the instance: frees what it owns and disposes its scope.
    fn dispose(self, tree: &mut UiTree) {
        dispose(tree, self.control, &self.owned, self.scope);
    }
}
