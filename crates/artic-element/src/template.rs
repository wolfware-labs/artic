//! Applies control templates built in Rust or supplied by a UI language.

use crate::{ControlTemplate, Element, ElementTypes, HasState, TemplateError, state_mut};
use artic_core::Object;
use artic_core::error::Chain;
use artic_core::property::{Affects, Property};
use artic_core::reactive::Scope;
use artic_core::tree::{Handle, Names, NodeId, TreeKind, TypedNode, UiTree};
use artic_macros::UiProperties;
use std::any::type_name;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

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

/// Applies queued templates under the visual `root`, including those queued by the pass itself.
///
/// A stale root applies nothing. Run this outside any observer so reading the template property
/// creates no subscriptions. A new instance links only in the visual tree. It replaces the old
/// one once its factory and link succeed. A refusal frees only nodes the factory created.
///
/// Each control created outside the pass starts a separate node budget. A refusal leaves any
/// earlier instance in place if the control survives. Exceeding the node limit stops work for
/// that origin alone. Exceeding the round limit stops the whole pass.
///
/// # Panics
///
/// In debug builds the pass panics once, after it finishes, if it refused any requests. It
/// reports up to ten reasons. A refusal can mean a wrong target, a factory error, a freed
/// control, a freed or linked root, a node the factory did not create or a limit exceeded.
///
/// If a factory panics, the pass cleans up its allocations and scope, then resumes the panic.
/// The rest of that round's queue stays unapplied because taking it already cleared the stage.
/// A factory or hook panic resumes at once, so refusals recorded earlier in that pass are not
/// reported. In debug builds a control's hook can also panic on a missing required part or a
/// part of the wrong type.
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
    FreedControl {
        control: &'static str,
    },
    FreedRoot {
        control: &'static str,
    },
    ForeignNode {
        control: &'static str,
    },
    LinkedRoot {
        control: &'static str,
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
            Self::FreedControl { control } => {
                write!(f, "{control}'s template factory freed its control")
            }
            Self::FreedRoot { control } => {
                write!(f, "{control}'s template factory returned a freed root")
            }
            Self::ForeignNode { control } => {
                write!(
                    f,
                    "{control}'s template factory returned an instance holding a node it did \
                     not create"
                )
            }
            Self::LinkedRoot { control } => {
                write!(f, "{control}'s template factory returned a linked root")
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
                old.remove(tree);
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
        let (applied, names) = self.build(tree, node, control, origin, template)?;
        let scope = applied.scope;
        let element =
            element_mut(tree, self.types, node).expect("the control is still in the tree");
        let state = state_mut::<TemplateState>(element).expect("the control has template state");
        if let Some(old) = state.applied.replace(applied) {
            old.remove(tree);
        }
        let mut cx = TemplateCx::new(control, &names, self.types, tree);
        let element =
            element_mut(tree, self.types, node).expect("the control is still in the tree");
        scope.run(|| element.on_apply_template(&mut cx));
        Ok(())
    }

    fn build(
        &mut self,
        tree: &mut UiTree,
        node: NodeId,
        control: &'static str,
        origin: usize,
        template: ControlTemplate,
    ) -> Result<(Applied, Names), Refusal> {
        let scope = Scope::new_root();
        let (result, created) = tree.record_allocations(|tree| {
            catch_unwind(AssertUnwindSafe(|| {
                scope.run(|| template.instantiate(tree, node))
            }))
        });
        let owned: HashSet<_> = created.iter().copied().collect();
        let result = match result {
            Ok(result) => result,
            Err(panic) => {
                discard(tree, created, &owned, scope);
                resume_unwind(panic);
            }
        };
        let budget = &mut self.budgets[origin];
        budget.remaining = budget
            .remaining
            .and_then(|left| left.checked_sub(created.len()));
        let result = match result {
            _ if budget.remaining.is_none() => Err(Refusal::NodeBudget {
                origin: budget.control,
                limit: self.limits.max_nodes(),
            }),
            Err(error) => Err(Refusal::FactoryFailed { control, error }),
            Ok(instance) => {
                let applied = Applied {
                    template,
                    root: instance.root,
                    scope,
                };
                applied
                    .link(tree, node, control, &owned)
                    .map(|()| (applied, instance.names))
            }
        };
        if result.is_ok() {
            self.origins
                .extend(created.into_iter().map(|id| (id, origin)));
        } else {
            discard(tree, created, &owned, scope);
        }
        result
    }
}

/// Finds every edge from a node the factory created to a child it did not create.
fn foreign_children(tree: &UiTree, owned: &HashSet<NodeId>) -> Vec<(TreeKind, NodeId)> {
    let mut borrowed = Vec::new();
    for &parent in owned {
        for kind in TreeKind::ALL {
            for child in tree.children(kind, parent) {
                if !owned.contains(&child) {
                    borrowed.push((kind, child));
                }
            }
        }
    }
    borrowed
}

/// Detach every edge from a new parent to an existing child before freeing any subtree.
fn discard(tree: &mut UiTree, created: Vec<NodeId>, owned: &HashSet<NodeId>, scope: Scope) {
    for (kind, child) in foreign_children(tree, owned) {
        tree.detach(kind, child);
    }
    for node in created {
        if tree.contains(node) {
            tree.free(node);
        }
    }
    scope.dispose();
}

impl Applied {
    fn remove(self, tree: &mut UiTree) {
        if tree.contains(self.root) {
            tree.free(self.root);
        }
        self.scope.dispose();
    }

    /// Checks the control's liveness, the root's liveness, ownership, then the root's parents.
    /// A subtree made entirely by this call cannot contain the control that predates it.
    fn link(
        &self,
        tree: &mut UiTree,
        node: NodeId,
        control: &'static str,
        owned: &HashSet<NodeId>,
    ) -> Result<(), Refusal> {
        if !tree.contains(node) {
            return Err(Refusal::FreedControl { control });
        }
        if !tree.contains(self.root) {
            return Err(Refusal::FreedRoot { control });
        }
        if !owned.contains(&self.root) || !foreign_children(tree, owned).is_empty() {
            return Err(Refusal::ForeignNode { control });
        }
        if TreeKind::ALL
            .into_iter()
            .any(|kind| tree.parent(kind, self.root).is_some())
        {
            return Err(Refusal::LinkedRoot { control });
        }
        tree.link(TreeKind::Visual, node, None, self.root)
            .expect("an instance of created nodes cannot contain its control");
        Ok(())
    }
}
