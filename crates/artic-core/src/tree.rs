//! The UI tree: every node, the two trees that link them, and what each node needs redone.
//!
//! [`UiTree`] owns every node as a `Box<dyn Object>`, and [`NodeId`] is the handle used to reach
//! one. Handles are checked against a per-slot generation, so a handle to a freed node stops
//! resolving instead of pointing at whatever node reuses its slot.
//!
//! Every node belongs to two trees at once, each with its own parent and ordered children: the
//! logical tree the view declares, and the visual tree that is laid out and drawn. Methods that
//! work on links take a [`TreeKind`] to say which one, such as [`add_child`](UiTree::add_child) and
//! [`descendants`](UiTree::descendants).
//!
//! Every node also has [dirty flags](UiTree::dirty) saying which frame stages it needs redone.
//! [Allocation](UiTree::alloc) sets the initial flags. A change to one of the node's properties
//! adds the stages the property's key affects.
//!
//! # How this module is organized
//!
//! `UiTree`, defined here with all its methods, is a front over parts with one job each, one file
//! per part:
//!
//! - `objects`: the objects themselves, and the only part that knows whether an id is live.
//! - `hierarchy`: `Tree`, one tree's parent and child links; `UiTree` keeps one per kind.
//! - `dirty`: which frame stages each node needs redone.
//! - `attached`: attached property values, stored per node.
//! - `handlers`: event handlers, stored per node and owned by their subscription scopes.
//! - `inheritance`: how inheritable properties follow the logical tree, as functions over the
//!   objects and the logical links.
//! - `outside`: the queued nodes `take_dirty` and `take_relinked` found under no root, set aside so
//!   frames stop visiting them.
//! - `link_log`: the children whose visual parent changed, which `take_visual_links` hands out.
//!
//! The other parts keep their data under the same `NodeId`, in a `SlotMap` each; only `objects`
//! knows whether an id is live, so `UiTree` checks an id there before it reaches them. `UiTree`
//! also keeps the rules that span parts: a new node gets a place in every part and its properties
//! share its dirty flags; a freed node leaves every part; a logical edit reconnects inheritance; a
//! visual edit marks the parent for layout; a new attached value shares its node's dirty flags and,
//! when its key inherits, joins inheritance. Before linking, `check_link` checks both trees
//! together for a cycle. A walk that branches first sizes its marks to cover every slot. Every
//! link edit goes through `attach` or `unlink`, so those rules hold for each public one.
//!
//! The tests in `tests` check `UiTree`'s behavior, one file per concern.

mod attached;
mod dirty;
mod handle;
mod handlers;
mod hierarchy;
mod inheritance;
mod link_log;
mod names;
mod node_map;
mod objects;
mod outside;

use crate::Object;
use crate::arena::SlotId;
use crate::arena::SlotMap;
use crate::event::EventKey;
use crate::object::for_each_property;
use crate::property::{
    Affects, AnyProperty, AttachedKey, KeyId, Property, PropertyKey, PropertyView,
};
use crate::reactive::{Scope, SignalId};
use attached::AttachedValues;
use dirty::DirtyFlags;
pub(crate) use dirty::DirtyHandle;
pub use handle::{Handle, TypedNode};
pub use handlers::HandlerRef;
use handlers::Handlers;
use hierarchy::Tree;
use link_log::LinkLog;
pub use names::Names;
pub use node_map::NodeMap;
use objects::Objects;
use outside::{Outside, Place};
#[cfg(debug_assertions)]
use std::cell::RefCell;
#[cfg(debug_assertions)]
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Debug;
#[cfg(debug_assertions)]
use std::hash::{BuildHasherDefault, DefaultHasher};
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicU64, Ordering};

/// The UI tree: owns every node, links them into the logical and visual trees, and tracks what each
/// node needs redone.
///
/// Every node is stored as a `Box<dyn Object>` in a slot and referenced by a [`NodeId`] handle
/// instead of a pointer or an `Rc<RefCell<_>>`. A handle stays valid until its node is
/// [freed](UiTree::free); after that, every lookup through it returns `None`, even once the slot
/// has been reused for another node.
///
/// Freed slots are kept in a free list and reused by later allocations, so the backing storage only
/// grows when there is no free slot left.
///
/// # Examples
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::PropertyVisitor;
/// use artic_core::tree::UiTree;
///
/// #[derive(Debug)]
/// struct Label(&'static str);
/// impl Object for Label {
///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
/// }
///
/// let mut tree = UiTree::new();
/// let id = tree.alloc(Box::new(Label("hello")));
///
/// assert_eq!(tree.get_as::<Label>(id).map(|label| label.0), Some("hello"));
///
/// tree.free(id);
/// assert!(tree.get(id).is_none());
/// ```
#[derive(Debug, Default)]
pub struct UiTree {
    objects: Objects,
    build_slots: Vec<BuildSlot>,
    /// For each owner, the nodes it owns that may be out of reach of everything else it owns: the
    /// roots of its build scopes and the nodes at an ownership boundary, which have no parent or
    /// hang under a node with another owner, and nodes a public write cut from their parent. Every
    /// node an owner owns is in the subtree of one of them, so freeing the owner reaches it
    /// wherever the app linked it. An entry counts only while it is live and owned by this owner.
    owned_roots: SlotMap<OwnerRoots>,
    /// How many lists `owned_roots` holds, so a free that finds none skips its lookups.
    owners_with_roots: usize,
    stamp_counter: u64,
    /// Which tree this is among all trees of the process, so an [`Owned`] is adopted or discarded
    /// only by the tree that made it. Zero until the tree opens its first build scope, then
    /// nonzero for the tree's life. `UiTree` is not `Clone`, so no two trees share one.
    id: u64,
    /// The builds owners adopted, by owner: a free that reaches a node one of them created removes
    /// the whole build in the same call (see [`UiTree::adopt_build`]).
    adopted: SlotMap<AdoptedBuild>,
    /// How many builds `adopted` holds, so a free that finds none skips its walk.
    adopted_builds: usize,
    /// The largest stamp any adopted build holds: the next build adopted starts after it, so the
    /// stamp ranges of adopted builds never overlap.
    adopted_end: u64,
    /// The owners whose adopted build a free found damaged and no drain has removed yet.
    damaged: Vec<NodeId>,
    /// Whether a drain of `damaged` is running, so the frees it makes start no second drain.
    draining: bool,
    /// The scopes of builds whose owner a free is freeing, disposed once every node is freed.
    released: Vec<Scope>,
    scopes: Vec<BuildScope>,
    scope_log: Vec<NodeId>,
    logical: Tree,
    visual: Tree,
    walk_marks: Vec<u32>,
    walk_epoch: u32,
    walk_stack: Vec<NodeId>,
    dirty_flags: DirtyFlags,
    attached_values: AttachedValues,
    handlers: Handlers,
    /// The properties each node's fields hold, which `free` disposes; its attached values are kept
    /// in `attached_values`. Each property has a sink that marks the node dirty when its effective
    /// value changes, and that goes when the property is disposed.
    listed: SlotMap<Vec<SignalId>>,
    structure_generation: u64,
    /// The parents each tree, logical first, made or cut a link under since a root above them last
    /// took them.
    relinked: [NodeMap<()>; 2],
    /// The children whose visual parent changed since `take_visual_links` last took them.
    visual_links: LinkLog,
    /// How many edits to one tree's child list alone have been made, which can make a parent's two
    /// lists differ.
    one_sided: u64,
    /// The parent whose two child lists `check_pair` last found equal, and the `one_sided` count it
    /// found them at: while the count is the same, only edits to both trees at once have been made,
    /// which keep the lists equal.
    paired: Option<(NodeId, u64)>,
    /// The queued nodes under no root that `take_dirty` found, and those it set aside off the
    /// queue.
    outside: Outside<Affects>,
    /// The relinked parents under no root that `take_relinked` found, and those it set aside.
    relinked_outside: Outside<TreeKind>,
    #[cfg(debug_assertions)]
    touched: RefCell<HashMap<NodeId, Vec<SignalId>, BuildHasherDefault<DefaultHasher>>>,
}

/// The nodes a [`UiTree::build_owned`] scope created, in allocation order.
///
/// An id can already be stale if the scope freed or took the node. Check
/// [`contains`](UiTree::contains) before using it.
///
/// It also records which build created a node, the owner its scope was opened with and the tree it
/// was made in: only that owner, in that tree, can adopt or discard it. [`UiTree::adopt_build`]
/// uses all three.
#[derive(Debug)]
pub struct Owned {
    nodes: Vec<NodeId>,
    stamps: RangeInclusive<u64>,
    owner: Option<NodeId>,
    tree: u64,
}

impl Owned {
    /// The ids, in allocation order.
    #[must_use]
    pub fn as_slice(&self) -> &[NodeId] {
        &self.nodes
    }

    /// How many nodes the scope created, stale ids included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the scope created no node.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// The id the next tree to open a build scope takes. `Relaxed` is enough: only the uniqueness of
/// each value matters, and nothing else is published through the counter.
static NEXT_TREE: AtomicU64 = AtomicU64::new(1);

/// A build an owner adopted: the nodes it created and the reactive scope their properties and
/// effects live in.
#[derive(Debug)]
struct AdoptedBuild {
    owned: Owned,
    scope: Scope,
}

/// What the tree keeps for each slot about the build that created its node: a stamp that grows with
/// every allocation, and the owner of the scope that was open then.
#[derive(Debug, Clone, Copy)]
struct BuildSlot {
    stamp: u64,
    owner: Option<NodeId>,
}

/// One owner's recorded roots, and how long the list was after its last prune.
#[derive(Debug)]
struct OwnerRoots {
    list: Vec<NodeId>,
    kept: usize,
}

impl OwnerRoots {
    /// How many entries the list holds, stale and duplicate ones included.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.list.len()
    }
}

/// One open [`UiTree::build_owned`] scope: who owns what it creates, the first stamp it hands out,
/// and where its nodes start in the shared log.
#[derive(Debug)]
struct BuildScope {
    owner: Option<NodeId>,
    start: u64,
    log_start: usize,
}

/// What an edit to a parent's children says about the other tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Sides {
    /// Only this tree's list changes: the pair may stop matching. Every edit says this unless it
    /// knows better, so a new way to edit one tree needs no call of its own.
    One,
    /// The other tree gets the same edit at the same parent, so the pair stays as it was.
    Both,
}

/// A handle to a node stored in a [`UiTree`].
///
/// A `NodeId` pairs a slot index with the generation that slot had when the node was allocated.
/// Lookups compare both, so an id whose node was freed never resolves to whatever node later takes
/// its slot.
///
/// Ids are cheap to copy and compare, and `Option<NodeId>` is the same size as `NodeId`. An id is
/// only meaningful for the tree that returned it.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct NodeId(SlotId);

impl NodeId {
    /// The id as one number: the generation in the high 32 bits, the slot index in the low 32.
    /// Stable for the node's life; a node that later reuses the slot has another generation, so its
    /// bits differ from the old node's.
    #[must_use]
    pub const fn to_bits(self) -> u64 {
        self.0.to_bits()
    }
}

/// Which of a node's two trees an operation works on.
///
/// Every node in a [`UiTree`] belongs to two trees at once, with independent parent and child
/// links. The *logical* tree is the structure the view declares; names, resources and inherited
/// values follow it. The *visual* tree is what gets measured and drawn, including the nodes a
/// control's template adds around its content.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum TreeKind {
    /// The tree the view declares.
    Logical,
    /// The tree that is laid out and drawn.
    Visual,
}

impl TreeKind {
    /// Both trees, logical first.
    pub const ALL: [TreeKind; 2] = [TreeKind::Logical, TreeKind::Visual];
}

/// Why a link between two nodes can't be made, or a node isn't where it was expected.
#[derive(Debug, Clone, Copy, Eq, PartialEq, thiserror::Error)]
pub enum LinkError {
    /// A node was freed, or never belonged to this tree.
    #[error("node {0:?} is not in the arena")]
    NotInTree(NodeId),
    /// An insertion index past the end of the parent's children.
    #[error("child index {index} is out of range for {len} children")]
    IndexOutOfRange {
        /// The index asked for.
        index: usize,
        /// How many children the parent has, not counting the node being moved.
        len: usize,
    },
    /// The child is the parent or an ancestor reached through logical or visual parent links.
    #[error(
        "adding node {child:?} under {parent:?} in the {tree:?} tree would create a cycle \
        through the logical and visual trees"
    )]
    Cycle {
        /// The tree the link is in.
        tree: TreeKind,
        /// The would-be parent.
        parent: NodeId,
        /// The would-be child.
        child: NodeId,
    },
    /// A node's logical and visual children differ, where they should be the same, in order.
    #[error("the logical and visual children of node {parent:?} differ")]
    ChildrenDiffer {
        /// The node.
        parent: NodeId,
    },
    /// A node expected under `parent` isn't its child.
    #[error("node {child:?} is not a child of {parent:?}")]
    NotAChild {
        /// The expected parent.
        parent: NodeId,
        /// The node.
        child: NodeId,
    },
}

/// Dropping a tree frees every node still in it, as [`free`](UiTree::free) would, so their
/// properties, attached values and handler subscriptions don't outlive it.
impl Drop for UiTree {
    fn drop(&mut self) {
        let nodes: Vec<NodeId> = self.objects.ids().collect();
        for node in nodes {
            self.free_node(node);
        }
        self.damaged.clear();
        self.dispose_released();
    }
}

impl UiTree {
    /// Creates an empty tree.
    ///
    /// It doesn't allocate until the first node is added.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            objects: Objects::new(),
            build_slots: Vec::new(),
            owned_roots: SlotMap::new(),
            owners_with_roots: 0,
            stamp_counter: 0,
            id: 0,
            adopted: SlotMap::new(),
            adopted_builds: 0,
            adopted_end: 0,
            damaged: Vec::new(),
            draining: false,
            released: Vec::new(),
            scopes: Vec::new(),
            scope_log: Vec::new(),
            logical: Tree::new(),
            visual: Tree::new(),
            walk_marks: Vec::new(),
            walk_epoch: 0,
            walk_stack: Vec::new(),
            dirty_flags: DirtyFlags::new(),
            attached_values: AttachedValues::new(),
            handlers: Handlers::new(),
            listed: SlotMap::new(),
            structure_generation: 0,
            relinked: [NodeMap::new(), NodeMap::new()],
            visual_links: LinkLog::new(),
            one_sided: 0,
            paired: None,
            outside: Outside::new(),
            relinked_outside: Outside::new(),
            #[cfg(debug_assertions)]
            touched: RefCell::new(HashMap::with_hasher(BuildHasherDefault::new())),
        }
    }

    /// Moves `value` into the tree and returns the id that refers to it.
    ///
    /// The most recently freed slot is reused if there is one; otherwise a new slot is appended.
    /// The new node has no parent or children in either tree and starts with layout and rendering
    /// dirty. If any property it lists through [`Object::visit_properties`] affects
    /// [`Affects::TEMPLATE`], the node also starts queued for template application. Each listed
    /// property marks the node dirty when its effective value changes.
    ///
    /// # Panics
    ///
    /// Panics if the tree would need more than `u32::MAX` slots, or, leaving the tree as it was, if
    /// `value` lists a property that was disposed or that another node in a tree already lists.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::{Object};
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::UiTree;
    ///
    /// #[derive(Debug)]
    /// struct Label;
    /// impl Object for Label {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let id = tree.alloc(Box::new(Label));
    ///
    /// assert!(tree.get(id).is_some());
    /// assert_eq!(tree.len(), 1);
    /// ```
    #[must_use = "node ID needed to get or free the node from the tree"]
    pub fn alloc(&mut self, value: Box<dyn Object>) -> NodeId {
        for_each_property(value.as_ref(), |property| {
            assert!(
                !property.is_listed(),
                "a property belongs to one node, and this one is already listed by another"
            );
        });
        let id = self.objects.alloc(value);
        self.structure_generation += 1;
        self.logical.insert(id);
        self.visual.insert(id);
        let dirty = self.dirty_flags.insert(id);
        let mut listed: Vec<SignalId> = Vec::new();
        let mut needs_template = false;
        for_each_property(self.objects.object(id), |property| {
            if !listed.contains(&property.id()) {
                let affects = marking(property, &dirty);
                needs_template |= affects.contains(Affects::TEMPLATE);
                listed.push(property.id());
            }
        });
        if needs_template {
            dirty.mark(Affects::TEMPLATE);
        }
        self.listed.insert(id.0, listed);
        let index = id.0.index();
        if index >= self.build_slots.len() {
            self.build_slots.resize(
                index + 1,
                BuildSlot {
                    stamp: 0,
                    owner: None,
                },
            );
        }
        self.stamp_counter += 1;
        self.build_slots[index] = BuildSlot {
            stamp: self.stamp_counter,
            owner: self.scopes.last().and_then(|scope| scope.owner),
        };
        if !self.scopes.is_empty() {
            self.scope_log.push(id);
        }
        id
    }

    /// Runs `f` in a build scope owned by `owner` and returns its outcome with the nodes the
    /// scope created, in allocation order.
    ///
    /// Each node the scope creates remembers `owner`, which [`owner`](Self::owner) returns later.
    /// Nested scopes share one log: an outer scope also lists what an inner one created, while
    /// the owner of such a node is the inner scope's. Outside a scope, allocation grows no log.
    ///
    /// `f`'s outcome is its value, or the payload of its panic for the caller to clean up after
    /// and resume. The scope is closed on every exit.
    ///
    /// The owner frees the nodes its scopes built when it is freed, wherever they are linked.
    ///
    /// A build the owner [adopts](Self::adopt_build) is also removed when anything else frees one
    /// of its nodes: its other nodes are freed and its reactive scope is disposed in the same
    /// call, and the owner is marked for [`Affects::TEMPLATE`]. A node built for the owner later,
    /// outside the adopted build, is freed alone.
    ///
    /// Code that creates nodes for an owner after the owner's instance was applied, such as a
    /// presenter's generated content, builds them with `build_owned(Some(<the node that owns
    /// them>), ..)` so they belong to that instance and go with it. A node built outside a scope
    /// and linked in stays its creator's to free.
    ///
    /// While the scope is open, a structural write may name only nodes the innermost scope
    /// created: [`add_child`](Self::add_child), [`insert_child`](Self::insert_child),
    /// [`link`](Self::link), [`link_both`](Self::link_both), [`unlink_both`](Self::unlink_both),
    /// [`detach`](Self::detach), [`free`](Self::free) and [`take`](Self::take) panic at the
    /// caller's line on any other live node, before they change anything, so the tree is as it was.
    /// A write that returns an error instead of linking changes nothing and panics in no case.
    /// Reads, [`get_mut`](Self::get_mut), property writes, attached values, handlers and dirty
    /// marks are not guarded: none of them changes which nodes a scope's result holds.
    ///
    /// # Panics
    ///
    /// Panics, before the scope opens, if `owner` is a stale id.
    #[track_caller]
    pub fn build_owned<R>(
        &mut self,
        owner: Option<NodeId>,
        f: impl FnOnce(&mut UiTree) -> R,
    ) -> (std::thread::Result<R>, Owned) {
        if let Some(owner) = owner {
            self.check(owner);
        }
        if self.id == 0 {
            self.id = NEXT_TREE.fetch_add(1, Ordering::Relaxed);
        }
        self.scopes.push(BuildScope {
            owner,
            start: self.stamp_counter + 1,
            log_start: self.scope_log.len(),
        });
        let result = catch_unwind(AssertUnwindSafe(|| f(self)));
        let scope = self.scopes.pop().expect("the scope is open");
        let nodes = if self.scopes.is_empty() {
            std::mem::take(&mut self.scope_log)
        } else {
            self.scope_log[scope.log_start..].to_vec()
        };
        if let Some(owner) = scope.owner {
            for &node in &nodes {
                self.record_if_root(owner, node);
            }
        }
        let stamps = scope.start..=self.stamp_counter;
        let owner = scope.owner;
        let tree = self.id;
        (
            result,
            Owned {
                nodes,
                stamps,
                owner,
                tree,
            },
        )
    }

    /// Records `owned`, the nodes of a closed [`build_owned`](Self::build_owned) scope, as
    /// `owner`'s build, together with the reactive `scope` their properties and effects live in.
    ///
    /// From then on, a [`free`](Self::free) or [`take`](Self::take) outside any build scope that
    /// frees a node the build created, and not `owner` with it, removes the whole build in the same
    /// call, as [`remove_build`](Self::remove_build) does, and marks `owner` for
    /// [`Affects::TEMPLATE`], the stage that asks for a new build. A node the build created is one
    /// whose chain of owners leads to `owner` and whose creation fell in the scope, so a node built
    /// for `owner` or one of its nodes later, by another scope, is not damaging. Adoption checks
    /// that the owner of every live node of `owned` is `owner` or a node of `owned`, the rule the
    /// template pass applies. When the free also frees `owner`, the record goes with it and the
    /// scope is disposed after every node is freed, as when the tree is dropped.
    ///
    /// The stamp ranges of adopted builds never overlap: only the `Owned` of a closed scope is
    /// adopted, and adoption panics while a scope is open, so a build's stamps are all older than
    /// the next scope's. A nested scope's `Owned`, which lies inside its outer scope's range, is
    /// refused once the outer one was adopted, and so is any build that does not start after every
    /// build adopted before it. Two adopted builds therefore never claim one node.
    ///
    /// `scope` must be the reactive scope the build ran in; it is disposed with the build.
    ///
    /// # Panics
    ///
    /// Panics if `owner` is a stale id, if a build scope is open, if `owner` already has an adopted
    /// build, if the build does not start after every build adopted before it, if `owned` does not
    /// come from a [`build_owned`](Self::build_owned) scope opened with `Some(owner)`, if `owned`
    /// was made in another tree, or if a live node of `owned` is owned by neither `owner` nor a
    /// node of `owned`.
    #[track_caller]
    pub fn adopt_build(&mut self, owner: NodeId, owned: Owned, scope: Scope) {
        self.check(owner);
        assert!(
            !self.is_building(),
            "a build scope is open, so a build cannot be adopted"
        );
        self.check_build(&owned, owner);
        assert!(
            self.adopted.get(owner.0).is_none(),
            "node {owner:?} already has an adopted build"
        );
        assert!(
            *owned.stamps.start() > self.adopted_end,
            "the build does not start after every build adopted before it"
        );
        if let Some(&node) = owned.as_slice().iter().find(|&&node| {
            self.contains(node)
                && !self
                    .owner(node)
                    .is_some_and(|o| o == owner || self.made_in(o, &owned))
        }) {
            panic!("node {node:?} of the build was not built for {owner:?}");
        }
        self.adopted_end = self.adopted_end.max(*owned.stamps.end());
        self.adopted.insert(owner.0, AdoptedBuild { owned, scope });
        self.adopted_builds += 1;
    }

    /// Removes the build `owner` adopted and returns whether it had one: detaches and keeps the
    /// children of its nodes that were not built for `owner`, frees the nodes still live, and
    /// disposes its reactive scope.
    ///
    /// A node is built for `owner` when its owner, or that owner's owner, and so on, is `owner`.
    /// Nothing is marked or queued. Returns `false` for an owner with no adopted build and for a
    /// stale id.
    /// It never frees `owner`.
    ///
    /// # Panics
    ///
    /// Panics if a build scope is open.
    #[track_caller]
    pub fn remove_build(&mut self, owner: NodeId) -> bool {
        assert!(
            !self.is_building(),
            "a build scope is open, so a build cannot be removed"
        );
        let Some(build) = self.adopted.remove(owner.0) else {
            return false;
        };
        self.adopted_builds -= 1;
        self.remove_nodes(owner, &build.owned, build.scope);
        true
    }

    /// Removes a build that was never adopted, as [`remove_build`](Self::remove_build) removes an
    /// adopted one: a build a caller refused after its scope closed. Unlike
    /// [`adopt_build`](Self::adopt_build), it accepts nodes not built for `owner`: they are the
    /// refused attempt's, and it frees them.
    ///
    /// # Panics
    ///
    /// Panics if a build scope is open, if `owned` does not come from a
    /// [`build_owned`](Self::build_owned) scope opened with `Some(owner)`, or if `owned` was made
    /// in another tree.
    #[track_caller]
    pub fn discard_build(&mut self, owner: NodeId, owned: Owned, scope: Scope) {
        assert!(
            !self.is_building(),
            "a build scope is open, so a build cannot be discarded"
        );
        self.check_build(&owned, owner);
        self.remove_nodes(owner, &owned, scope);
    }

    /// Panics at the caller's line unless `owned` was made in this tree, in a scope opened with
    /// `Some(owner)`.
    #[track_caller]
    fn check_build(&self, owned: &Owned, owner: NodeId) {
        assert!(owned.tree == self.id, "the build was made in another tree");
        assert!(
            owned.owner == Some(owner),
            "the build was not made in a scope {owner:?} opened"
        );
    }

    /// Whether `node` is live and one of the nodes `owned` lists: it was allocated while the scope
    /// was open, which is exactly when its stamp lies in the scope's range. A stale id is not.
    fn made_in(&self, node: NodeId, owned: &Owned) -> bool {
        self.contains(node)
            && owned
                .stamps
                .contains(&self.build_slots[node.0.index()].stamp)
    }

    /// Whether `owner` has an adopted build. A stale id has none.
    #[must_use]
    pub fn has_build(&self, owner: NodeId) -> bool {
        self.adopted.get(owner.0).is_some()
    }

    /// Whether a [`build_owned`](Self::build_owned) scope is open. While one is, structural writes
    /// are guarded, and [`adopt_build`](Self::adopt_build), [`remove_build`](Self::remove_build)
    /// and [`discard_build`](Self::discard_build) panic.
    #[must_use]
    pub fn is_building(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// Whether `node` was built for `owner`: its owner, or that owner's owner, and so on, is
    /// `owner`.
    fn belongs_to(&self, node: NodeId, owner: NodeId) -> bool {
        let mut at = node;
        while let Some(next) = self.owner(at) {
            if next == owner {
                return true;
            }
            at = next;
        }
        false
    }

    /// The rule behind [`remove_build`](Self::remove_build) and
    /// [`discard_build`](Self::discard_build): the children of the build's nodes that were not
    /// built for `owner` are detached and kept, the nodes still live are freed, and `scope` is
    /// disposed last.
    #[track_caller]
    fn remove_nodes(&mut self, owner: NodeId, owned: &Owned, scope: Scope) {
        let mut kept = Vec::new();
        for &node in owned.as_slice() {
            for kind in TreeKind::ALL {
                kept.extend(
                    self.children(kind, node)
                        .filter(|&child| !self.belongs_to(child, owner))
                        .map(|child| (kind, child)),
                );
            }
        }
        for (kind, child) in kept {
            self.detach(kind, child);
        }
        for &node in owned.as_slice() {
            if self.contains(node) {
                self.free(node);
            }
        }
        scope.dispose();
    }

    /// Notes in `damaged` each owner whose adopted build created a node of `freed`, unless the
    /// owner is in `freed` too. Each node's chain of owners is walked up to the first owner in
    /// `freed`, or whose build's stamps hold the node's own. An adopted owner whose build lacks
    /// the stamp is passed over: the node was made for it by the build of an owner above.
    fn find_damaged(&mut self, freed: &HashSet<NodeId>) {
        for &node in freed {
            let slot = self.build_slots[node.0.index()];
            let mut owner = slot.owner;
            while let Some(at) = owner {
                if freed.contains(&at) {
                    break;
                }
                if self
                    .adopted
                    .get(at.0)
                    .is_some_and(|build| build.owned.stamps.contains(&slot.stamp))
                {
                    if !self.damaged.contains(&at) {
                        self.damaged.push(at);
                    }
                    break;
                }
                owner = self.owner(at);
            }
        }
    }

    /// Removes each build `damaged` names and marks its live owner for [`Affects::TEMPLATE`].
    /// Frees that the removals make add to the list, which the loop empties. Does nothing while a
    /// drain runs or a build scope is open, and clears `draining` on every exit.
    #[track_caller]
    fn drain_damaged(&mut self) {
        if self.draining || self.is_building() || self.damaged.is_empty() {
            return;
        }
        self.draining = true;
        let drained = catch_unwind(AssertUnwindSafe(|| {
            while let Some(owner) = self.damaged.pop() {
                if self.remove_build(owner) {
                    self.dirty_flags.mark(owner, Affects::TEMPLATE);
                }
            }
        }));
        self.draining = false;
        if let Err(panic) = drained {
            resume_unwind(panic);
        }
    }

    /// Disposes the scopes of the builds whose owners were freed, once every node of the free is.
    fn dispose_released(&mut self) {
        for scope in std::mem::take(&mut self.released) {
            scope.dispose_if_reachable();
        }
    }

    /// Records `node` among `owner`'s roots when it is live, owned by `owner` and either has no
    /// parent in either tree or hangs under a node of another owner in one of them: it is then out
    /// of reach of the owner's other nodes, which is how a scope's result leaves the scope.
    fn record_if_root(&mut self, owner: NodeId, node: NodeId) {
        if self.objects.get(node).is_none() || self.build_slots[node.0.index()].owner != Some(owner)
        {
            return;
        }
        let boundary = TreeKind::ALL.into_iter().any(|tree| {
            self.parent(tree, node)
                .is_some_and(|parent| self.build_slots[parent.0.index()].owner != Some(owner))
        });
        let parentless = TreeKind::ALL
            .into_iter()
            .all(|tree| self.parent(tree, node).is_none());
        if boundary || parentless {
            self.record_root(owner, node);
        }
    }

    /// Adds `node` to `owner`'s roots. The list is pruned of entries that are no longer live, no
    /// longer owned by `owner` or repeated only when it has doubled since the last prune, so a
    /// record costs constant time on average and a list of an owner whose instances come and go
    /// stays within twice its live roots.
    fn record_root(&mut self, owner: NodeId, node: NodeId) {
        if self.objects.get(owner).is_none() {
            return;
        }
        if self.owned_roots.get(owner.0).is_none() {
            self.owned_roots.insert(
                owner.0,
                OwnerRoots {
                    list: Vec::new(),
                    kept: 1,
                },
            );
            self.owners_with_roots += 1;
        }
        let objects = &self.objects;
        let slots = &self.build_slots;
        let roots = self.owned_roots.get_mut(owner.0).expect("the list exists");
        if roots.list.len() >= 2 * roots.kept {
            let mut seen = HashSet::new();
            roots.list.retain(|entry| {
                objects.get(*entry).is_some()
                    && slots[entry.0.index()].owner == Some(owner)
                    && seen.insert(*entry)
            });
            roots.kept = roots.list.len().max(1);
        }
        roots.list.push(node);
    }

    /// Records `node` as a root of its owner, if it has one, after a public write cut it from its
    /// parent: the owner's other nodes may no longer reach it.
    fn record_cut(&mut self, node: NodeId) {
        if let Some(owner) = self.build_slots[node.0.index()].owner {
            self.record_root(owner, node);
        }
    }

    /// The owner passed to the innermost [`build_owned`](Self::build_owned) scope that was open
    /// when `id` was allocated, or `None` for a node made outside any scope, a scope with no
    /// owner, or a stale id.
    #[must_use]
    pub fn owner(&self, id: NodeId) -> Option<NodeId> {
        self.objects.get(id)?;
        self.build_slots.get(id.0.index())?.owner
    }

    /// Panics at the caller's line when a build scope is open and one of `nodes` is live but was
    /// not created by the innermost scope. A stale id passes: the write itself refuses it. Called
    /// before a write changes anything.
    #[track_caller]
    fn guard(&self, nodes: &[NodeId]) {
        let Some(scope) = self.scopes.last() else {
            return;
        };
        for &node in nodes {
            assert!(
                self.objects.get(node).is_none()
                    || self.build_slots[node.0.index()].stamp >= scope.start,
                "structural write names {node:?}, which the open build scope did not create"
            );
        }
    }

    /// Adds `node` to the tree, as [`alloc`](UiTree::alloc) does, and returns a handle that knows
    /// its type.
    #[must_use = "the handle is needed to get or free the node"]
    pub fn alloc_typed<T: Object>(&mut self, node: T) -> Handle<T> {
        Handle::new(self.alloc(Box::new(node)))
    }

    /// Removes one live node and disposes its properties, attached values and handlers. Its
    /// links are left to [`free`](UiTree::free), which only calls this once no surviving node names
    /// it, and to dropping the tree, which frees every node. A property is disposed only if this
    /// node lists it: where a field replaced through `get_mut` goes unreported, in release builds
    /// or when the tree is dropped, one swapped in from another node stays that node's, and a new
    /// one is left.
    fn free_node(&mut self, node_id: NodeId) -> Box<dyn Object> {
        let object = self
            .objects
            .free(node_id)
            .expect("free passes only live nodes");
        let listed = self.listed.remove(node_id.0).unwrap_or_default();
        for_each_property(object.as_ref(), |property| {
            if listed.contains(&property.id()) {
                property.dispose();
            }
        });
        self.attached_values
            .of(node_id)
            .for_each(|property| property.dispose());
        self.attached_values.remove(node_id);
        self.handlers.remove(node_id);
        self.dirty_flags.remove(node_id);
        for relinked in &mut self.relinked {
            relinked.remove(node_id);
        }
        self.logical.remove(node_id);
        self.visual.remove(node_id);
        if self.adopted_builds > 0
            && let Some(build) = self.adopted.remove(node_id.0)
        {
            self.adopted_builds -= 1;
            self.released.push(build.scope);
        }
        self.structure_generation += 1;
        object
    }

    /// Returns a reference to the node referred to by `id`, or `None` if `id` is stale.
    ///
    /// Use [`get_as`](UiTree::get_as) to get the node as its concrete type.
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&dyn Object> {
        self.objects.get(id)
    }

    /// Returns a reference to the node referred to by `id` as a `T`.
    ///
    /// Returns `None` if `id` is stale or if the node isn't a `T`.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::{Object};
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::UiTree;
    ///
    /// #[derive(Debug)]
    /// struct Label(&'static str);
    /// impl Object for Label {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// #[derive(Debug)]
    /// struct Button;
    /// impl Object for Button {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let id = tree.alloc(Box::new(Label("hello")));
    ///
    /// assert_eq!(tree.get_as::<Label>(id).map(|label| label.0), Some("hello"));
    /// assert!(tree.get_as::<Button>(id).is_none()); // wrong type
    /// ```
    #[must_use]
    pub fn get_as<T>(&self, id: NodeId) -> Option<&T>
    where
        T: Object,
    {
        self.get(id)?.downcast_ref()
    }

    /// Returns a handle to the node referred to by `id`, as [`alloc_typed`](UiTree::alloc_typed)
    /// returns one.
    ///
    /// Returns `None` if `id` is stale or if the node isn't a `T`.
    #[must_use]
    pub fn handle<T>(&self, id: NodeId) -> Option<Handle<T>>
    where
        T: Object,
    {
        self.get_as::<T>(id).map(|_| Handle::new(id))
    }

    /// Records the node's id and type so [`TypedNode::handle`] can check a type without the tree.
    ///
    /// Returns `None` if `id` is stale.
    #[must_use]
    pub fn typed(&self, id: NodeId) -> Option<TypedNode> {
        let object = self.get(id)?;
        Some(TypedNode::new(id, object.concrete_type_id()))
    }

    /// Returns a mutable reference to the node referred to by `id`, or `None` if `id` is stale.
    ///
    /// Use [`get_as_mut`](UiTree::get_as_mut) to get the node as its concrete type. Write a
    /// property with `set` rather than replacing its field; in debug builds a replaced property
    /// field panics at the next [`take_pending`](UiTree::take_pending) or [`free`](UiTree::free).
    #[must_use]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut dyn Object> {
        let object = self.objects.get_mut(id)?;
        #[cfg(debug_assertions)]
        {
            self.touched
                .get_mut()
                .entry(id)
                .or_insert_with(|| property_ids(object));
        }
        Some(object)
    }

    /// Returns a mutable reference to the node referred to by `id` as a `T`.
    ///
    /// Returns `None` if `id` is stale or if the node isn't a `T`.
    ///
    /// Write a property through the property itself, with `set`, rather than replacing the field:
    /// the tree connected the property the node had when it was added, and a replacement isn't the
    /// node's. In debug builds, a replaced property field panics at the next
    /// [`take_pending`](UiTree::take_pending) or [`free`](UiTree::free).
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::{Object};
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::UiTree;
    ///
    /// #[derive(Debug)]
    /// struct Counter(u32);
    /// impl Object for Counter {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let id = tree.alloc(Box::new(Counter(0)));
    ///
    /// if let Some(counter) = tree.get_as_mut::<Counter>(id) {
    ///     counter.0 += 1;
    /// }
    /// assert_eq!(tree.get_as::<Counter>(id).map(|counter| counter.0), Some(1));
    /// ```
    #[must_use]
    pub fn get_as_mut<T>(&mut self, id: NodeId) -> Option<&mut T>
    where
        T: Object,
    {
        self.get_mut(id)?.downcast_mut()
    }

    /// Returns the number of live nodes in the tree.
    ///
    /// Freed slots waiting to be reused aren't counted.
    #[must_use]
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Returns `true` if the tree holds no live nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// A number that changes whenever a node is allocated or freed or a link is made or cut in
    /// either tree, and at no other time, so comparing it with an earlier read tells whether the
    /// structure may have changed without walking the tree. Linking a child where it already is
    /// counts, since the link is cut and made again.
    #[must_use]
    pub fn structure_generation(&self) -> u64 {
        self.structure_generation
    }

    /// A number that changes with every nonempty dirty mark, even on an already dirty node.
    /// Clearing flags and taking queued work leave it unchanged.
    #[must_use]
    pub fn dirty_generation(&self) -> u64 {
        self.dirty_flags.generation()
    }

    /// Whether a link was made or cut in `tree` under `root`, or at `root` itself, since a call for
    /// a root above it last took it; takes those links, and leaves the ones under other roots for
    /// theirs. A node allocated or freed with no link counts for nothing, and neither does the
    /// other tree. Layout asks it to know when a surface's subtree may have changed shape.
    pub fn take_relinked(&mut self, tree: TreeKind, root: NodeId) -> bool {
        let links = match tree {
            TreeKind::Logical => &self.logical,
            TreeKind::Visual => &self.visual,
        };
        let key = (tree, tree, root);
        if self.relinked[tree as usize].is_empty()
            && self.relinked_outside.idle(self.structure_generation, key)
        {
            return false;
        }
        let (requeue, mut take) = self.relinked_outside.begin(self.structure_generation, key);
        let relinked = &mut self.relinked[tree as usize];
        for parent in requeue
            .into_iter()
            .filter(|&parent| self.objects.contains(parent))
        {
            relinked.insert(parent, ());
        }
        let mut found = false;
        relinked.retain(|parent, ()| {
            let place = self
                .relinked_outside
                .place(&mut take, parent, || links.is_within(parent, root));
            found |= place == Place::Within;
            place == Place::Queued
        });
        self.relinked_outside.end(take);
        found
    }

    /// Takes the live nodes whose visual parent changed, by a link or a cut, since the last call,
    /// each once however often it changed, in no order that says anything: a subtree built apart
    /// and linked at its root lists its descendants first. A node freed since is left out. A pass
    /// that reports what joined or left a tree compares each node's place now with what it last
    /// reported.
    ///
    /// The log has one reader, the lifecycle pass of the tree's runner: a second caller takes
    /// links the pass never sees, and the pass then reports a tree that differs from the real one.
    pub fn take_visual_links(&mut self) -> Vec<NodeId> {
        let objects = &self.objects;
        self.visual_links.take(|node| objects.contains(node))
    }

    /// Returns `true` if `id` refers to a live node.
    ///
    /// This is `false` once the node has been freed, even if its slot has since been reused by
    /// another node. The answer is only meaningful for ids returned by this tree: an id from
    /// another tree can match a live node here by chance.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::{Object};
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::UiTree;
    ///
    /// #[derive(Debug)]
    /// struct Label;
    /// impl Object for Label {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let id = tree.alloc(Box::new(Label));
    /// assert!(tree.contains(id));
    ///
    /// tree.free(id);
    /// let reused = tree.alloc(Box::new(Label)); // takes the freed slot
    /// assert!(!tree.contains(id));
    /// assert!(tree.contains(reused));
    /// ```
    #[must_use]
    pub fn contains(&self, id: NodeId) -> bool {
        self.objects.contains(id)
    }

    /// Adds a handler for `event` on `node`. Freeing the node or disposing the scope active
    /// here drops the tree's reference to the handler.
    ///
    /// # Panics
    ///
    /// If `node` is stale.
    #[track_caller]
    pub fn add_handler<H: 'static>(&mut self, node: NodeId, event: EventKey, handler: H) {
        self.check(node);
        self.handlers.insert(node, event, handler);
    }

    /// Returns the live handlers for `event` on `node` in subscription order, or none for a
    /// stale node. Collect the references before calling handlers that may change the tree.
    pub fn handlers<H: 'static>(
        &self,
        node: NodeId,
        event: EventKey,
    ) -> impl Iterator<Item = HandlerRef<H>> {
        self.handlers.of(node, event)
    }

    /// Returns the parent of `id` in `tree`, or `None` if it has none or `id` is stale.
    #[must_use]
    pub fn parent(&self, tree: TreeKind, id: NodeId) -> Option<NodeId> {
        self.tree(tree).parent(id)
    }

    /// Returns the node `id` takes inherited values from, or `None` if it takes none, or `id` is
    /// stale.
    ///
    /// This is its logical parent. When it has none, it is its visual parent if that is the node
    /// recorded as `id`'s [`owner`](UiTree::owner); otherwise it has none. So a node built with
    /// [`build_owned`](UiTree::build_owned) for a node `X` and linked only visually under `X`
    /// inherits from `X`, and a node linked visually under any other node inherits nothing.
    ///
    /// Every walk that finds an inheritable property above a node, field or attached value,
    /// follows this function. Resource lookup does not exist yet; when it lands it is to use this
    /// function too. A visual link alone is never followed.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::{TreeKind, UiTree};
    ///
    /// #[derive(Debug)]
    /// struct Control;
    /// impl Object for Control {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let host = tree.alloc(Box::new(Control));
    /// let control = tree.alloc(Box::new(Control));
    /// tree.add_child(TreeKind::Logical, host, control);
    /// let (root, _) = tree.build_owned(Some(control), |tree| tree.alloc(Box::new(Control)));
    /// let root = root.unwrap();
    /// let stranger = tree.alloc(Box::new(Control));
    ///
    /// tree.add_child(TreeKind::Visual, control, root);
    /// tree.add_child(TreeKind::Visual, control, stranger);
    ///
    /// assert_eq!(tree.inheritance_parent(control), Some(host));
    /// assert_eq!(tree.inheritance_parent(root), Some(control));
    /// assert_eq!(tree.inheritance_parent(stranger), None);
    /// ```
    #[must_use]
    pub fn inheritance_parent(&self, id: NodeId) -> Option<NodeId> {
        self.walk().parent(id)
    }

    /// Makes `child` the last child of `parent` in `tree`.
    ///
    /// If `child` already has a parent in `tree`, it leaves that parent first, so a node is never
    /// in two child lists of the same tree. Its links in the other tree don't change.
    ///
    /// # Panics
    ///
    /// Panics if either node is stale or if the link would close a cycle through any mix of
    /// logical and visual links, including a link from a node to itself. Also panics when a
    /// [`build_owned`](UiTree::build_owned) scope is open and either node is one it did not
    /// create.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::{TreeKind, UiTree};
    ///
    /// #[derive(Debug)]
    /// struct Stack;
    /// impl Object for Stack {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let panel = tree.alloc(Box::new(Stack));
    /// let first = tree.alloc(Box::new(Stack));
    /// let second = tree.alloc(Box::new(Stack));
    ///
    /// tree.add_child(TreeKind::Logical, panel, first);
    /// tree.add_child(TreeKind::Logical, panel, second);
    /// assert_eq!(tree.children(TreeKind::Logical, panel).collect::<Vec<_>>(), [first, second]);
    /// assert_eq!(tree.parent(TreeKind::Logical, first), Some(panel));
    /// assert_eq!(tree.parent(TreeKind::Visual, first), None);
    /// ```
    #[track_caller]
    pub fn add_child(&mut self, tree: TreeKind, parent: NodeId, child: NodeId) {
        self.check_attach(tree, parent, None, child);
        self.place(tree, parent, None, child, Sides::One, Sides::One);
    }

    /// Makes `child` the child of `parent` at `index` in `tree`, shifting later children right.
    ///
    /// Like [`add_child`](UiTree::add_child), `child` first leaves its current parent in `tree`.
    /// `index` counts the children after that, so moving a node within one parent's list works the
    /// same as inserting a new one.
    ///
    /// # Panics
    ///
    /// Panics on a stale node, a cycle through either or both trees, or a node an open
    /// [`build_owned`](UiTree::build_owned) scope did not create, as
    /// [`add_child`](UiTree::add_child) does, and if `index` exceeds the number of children.
    #[track_caller]
    pub fn insert_child(&mut self, tree: TreeKind, parent: NodeId, index: usize, child: NodeId) {
        self.check_attach(tree, parent, Some(index), child);
        self.place(tree, parent, Some(index), child, Sides::One, Sides::One);
    }

    /// Makes `child` the child of `parent` in both trees, at `index` or at the end, moving it from
    /// any parent it had.
    ///
    /// Both trees are checked before either changes, so a link one of them refuses leaves both as
    /// they were.
    ///
    /// # Errors
    ///
    /// [`LinkError::ChildrenDiffer`] when `parent`'s logical and visual children differ, and every
    /// case [`insert_child`](UiTree::insert_child) panics on, in either tree. A cycle through
    /// either or both trees returns [`LinkError::Cycle`] with [`TreeKind::Logical`], the first
    /// tree checked.
    ///
    /// # Panics
    ///
    /// When a [`build_owned`](UiTree::build_owned) scope is open and the link is valid but names a
    /// node the scope did not create. A link refused with an error panics in no case.
    #[track_caller]
    pub fn link_both(
        &mut self,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
    ) -> Result<(), LinkError> {
        self.check_pair(parent)?;
        self.check_link(TreeKind::Logical, parent, index, child)?;
        self.check_index(TreeKind::Visual, parent, index, child)?;
        let leaving = self.mirrored(child);
        for tree in TreeKind::ALL {
            self.place(tree, parent, index, child, leaving, Sides::Both);
        }
        Ok(())
    }

    /// Makes `child` the child of `parent` in `tree`, at `index` or at the end, moving it from any
    /// parent it had there; its links in the other tree don't change. Like
    /// [`insert_child`](UiTree::insert_child), but a link it refuses is an error rather than a
    /// panic.
    ///
    /// # Errors
    ///
    /// Every case [`insert_child`](UiTree::insert_child) panics on. A cycle through any mix of
    /// logical and visual links returns [`LinkError::Cycle`] naming `tree`. Nothing changes then.
    ///
    /// # Panics
    ///
    /// When a [`build_owned`](UiTree::build_owned) scope is open and the link is valid but names a
    /// node the scope did not create. A link refused with an error panics in no case.
    #[track_caller]
    pub fn link(
        &mut self,
        tree: TreeKind,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
    ) -> Result<(), LinkError> {
        self.check_link(tree, parent, index, child)?;
        self.place(tree, parent, index, child, Sides::One, Sides::One);
        Ok(())
    }

    /// Detaches `child` from `parent` in both trees; the node stays in the tree.
    ///
    /// # Errors
    ///
    /// [`LinkError::ChildrenDiffer`] when `parent`'s logical and visual children differ, and
    /// [`LinkError::NotAChild`] when `child` isn't `parent`'s child. Nothing changes then.
    ///
    /// # Panics
    ///
    /// When a [`build_owned`](UiTree::build_owned) scope is open and `child` is a child of
    /// `parent` that the scope did not create.
    #[track_caller]
    pub fn unlink_both(&mut self, parent: NodeId, child: NodeId) -> Result<(), LinkError> {
        self.check_pair(parent)?;
        if !self.logical.children(parent).contains(&child) {
            return Err(LinkError::NotAChild { parent, child });
        }
        for tree in TreeKind::ALL {
            self.detach_with(tree, child, Sides::Both);
        }
        Ok(())
    }

    /// Returns the children of `parent`, which its logical and visual trees hold alike.
    ///
    /// # Errors
    ///
    /// [`LinkError::ChildrenDiffer`] when the two trees hold different children, or the same in a
    /// different order.
    pub fn shared_children(&self, parent: NodeId) -> Result<Vec<NodeId>, LinkError> {
        self.shared(parent).map(<[NodeId]>::to_vec)
    }

    /// Removes `node` from its parent's children in `tree` and returns that parent.
    ///
    /// Returns `None`, and changes nothing, if `node` has no parent in `tree`. The node stays in
    /// the tree with its own children; only the link to its parent is cut. In the logical tree, the
    /// node and its descendants then inherit only from what is left above them.
    ///
    /// # Panics
    ///
    /// Panics if `node` is stale, or if a [`build_owned`](UiTree::build_owned) scope is open and
    /// `node` is one it did not create.
    #[track_caller]
    pub fn detach(&mut self, tree: TreeKind, node: NodeId) -> Option<NodeId> {
        self.detach_with(tree, node, Sides::One)
    }

    /// Cuts `node` from its parent in `tree` as `detach` does, for an edit that says whether the
    /// other tree gets the same one.
    #[track_caller]
    fn detach_with(&mut self, tree: TreeKind, node: NodeId, sides: Sides) -> Option<NodeId> {
        let bridged = tree == TreeKind::Visual && self.walk().bridge(node).is_some();
        let parent = self.unlink(tree, node, sides)?;
        if tree == TreeKind::Logical || bridged {
            self.walk().relink(node);
        }
        Some(parent)
    }

    /// Returns the children of `id` in `tree`, in order.
    ///
    /// A stale `id` has no children.
    pub fn children(&self, tree: TreeKind, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.tree(tree).children(id).iter().copied()
    }

    /// Returns the ancestors of `id` in `tree`: its parent, then that node's parent, up to the
    /// root.
    ///
    /// `id` itself isn't included, and a stale `id` has no ancestors.
    pub fn ancestors(&self, tree: TreeKind, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.tree(tree).ancestors(id)
    }

    /// Returns whether `id` is `root` or one of its descendants in `tree`. A stale `id` has no
    /// ancestors, so it's within only itself.
    #[must_use]
    pub fn is_within(&self, tree: TreeKind, id: NodeId, root: NodeId) -> bool {
        self.tree(tree).is_within(id, root)
    }

    /// Returns every descendant of `id` in `tree`, depth-first in pre-order: a node, then its first
    /// child's whole subtree, then its next child's.
    ///
    /// `id` itself isn't included, and a stale `id` has no descendants.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::{TreeKind, UiTree};
    ///
    /// #[derive(Debug)]
    /// struct Stack;
    /// impl Object for Stack {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let [root, a, a1, b] = [(); 4].map(|_| tree.alloc(Box::new(Stack)));
    /// tree.add_child(TreeKind::Visual, root, a);
    /// tree.add_child(TreeKind::Visual, a, a1);
    /// tree.add_child(TreeKind::Visual, root, b);
    ///
    /// assert_eq!(tree.descendants(TreeKind::Visual, root).collect::<Vec<_>>(), [a, a1, b]);
    /// ```
    pub fn descendants(&self, tree: TreeKind, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.tree(tree).descendants(id)
    }

    /// Returns the nodes [`free`](UiTree::free) frees for `id`: `id` and every node reachable from
    /// it through child links of either tree, in any mix, each once.
    ///
    /// The two trees together have no cycle, though several paths may reach the same descendant.
    /// A stale `id` has an empty subtree.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::{TreeKind, UiTree};
    /// use std::collections::HashSet;
    ///
    /// #[derive(Debug)]
    /// struct Stack;
    /// impl Object for Stack {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let [root, content, part] = [(); 3].map(|_| tree.alloc(Box::new(Stack)));
    /// tree.add_child(TreeKind::Logical, root, content);
    /// tree.add_child(TreeKind::Visual, content, part);
    ///
    /// assert_eq!(tree.subtree(root), HashSet::from([root, content, part]));
    /// ```
    #[must_use]
    pub fn subtree(&self, id: NodeId) -> HashSet<NodeId> {
        if !self.contains(id) {
            return HashSet::new();
        }
        let mut subtree = HashSet::from([id]);
        let mut pending = vec![id];
        while let Some(node) = pending.pop() {
            for tree in TreeKind::ALL {
                for child in self.tree(tree).children(node) {
                    if subtree.insert(*child) {
                        pending.push(*child);
                    }
                }
            }
        }
        subtree
    }

    /// Frees `id` and everything below it in either tree.
    ///
    /// The subtree is every node reachable from `id` through child links of either tree
    /// ([`subtree`](UiTree::subtree)), so template parts that only exist in the visual tree go
    /// too. Any freed node whose parent survives is detached from that parent first, so no live
    /// node keeps the id of a freed child, and every child of a freed node is freed with it.
    /// The two trees together have no cycle, so the subtree cannot reach an ancestor of `id`.
    ///
    /// It also frees every live node a freed node owns (see [`build_owned`](UiTree::build_owned)),
    /// with its subtree, wherever it is linked, and repeats for the nodes that adds. An owned node
    /// whose parent survives is detached from it first, like any other freed node.
    ///
    /// Each freed node's properties and attached values are disposed with it: a copy of one kept
    /// outside the tree panics when used. An effect or memo that read one stops depending on it,
    /// and panics if it runs again for another reason and reads it; give such observers a
    /// [`Scope`] disposed with the nodes they read. A property its scope already disposed is
    /// skipped, so freeing a node after disposing that scope is fine.
    ///
    /// Freeing also removes the node's event handlers. Saved [`HandlerRef`]s then return `None`.
    ///
    /// When the call, outside any build scope, frees a node an [adopted build](UiTree::adopt_build)
    /// created, without freeing that build's owner, the call also removes the whole build before it
    /// returns and marks the owner for [`Affects::TEMPLATE`]: a free it makes in turn can damage
    /// another build, which goes the same way. A node the app linked under what the removal frees
    /// stays alive, detached. Freeing the owner too disposes the build's scope with it.
    ///
    /// Freeing bumps each slot's generation, which invalidates the freed ids and every copy of
    /// them. The generation wraps around after `u32::MAX` reuses of the same slot, so an id kept
    /// across that many reuses could in principle match a newer node.
    ///
    /// # Panics
    ///
    /// Panics if `id` is stale: it was already freed, or never returned by this tree. In debug
    /// builds it also panics, before freeing anything, if a node handed out by
    /// [`get_mut`](UiTree::get_mut) since the last check had a property field replaced. Also
    /// panics, before freeing anything, when a [`build_owned`](UiTree::build_owned) scope is open
    /// and `id` is a node it did not create.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::{TreeKind, UiTree};
    ///
    /// #[derive(Debug)]
    /// struct Panel;
    /// impl Object for Panel {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let [root, panel, label] = [(); 3].map(|_| tree.alloc(Box::new(Panel)));
    /// tree.add_child(TreeKind::Logical, root, panel);
    /// tree.add_child(TreeKind::Logical, panel, label);
    ///
    /// tree.free(panel);
    /// assert!(!tree.contains(label));
    /// assert_eq!(tree.children(TreeKind::Logical, root).count(), 0);
    /// ```
    #[track_caller]
    pub fn free(&mut self, id: NodeId) {
        drop(self.free_subtree(id));
        self.drain_damaged();
    }

    /// Frees `id` as [`free`](UiTree::free) does, and returns its object instead of dropping it.
    ///
    /// Its properties and attached values are disposed with it, as `free` disposes them, so the
    /// object comes back holding its plain fields only: take a node whose state is plain data, such
    /// as a value a UI language staged in the tree before moving it into a property.
    ///
    /// # Panics
    ///
    /// As [`free`](UiTree::free) does, the build scope's panic included.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::PropertyVisitor;
    /// use artic_core::tree::UiTree;
    ///
    /// #[derive(Debug)]
    /// struct Stop {
    ///     offset: f32,
    /// }
    /// impl Object for Stop {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let staged = tree.alloc(Box::new(Stop { offset: 0.5 }));
    ///
    /// let object = tree.take(staged);
    /// assert_eq!(object.downcast::<Stop>().map(|stop| stop.offset).ok(), Some(0.5));
    /// assert!(!tree.contains(staged));
    /// ```
    #[track_caller]
    #[must_use = "the object is dropped if unused; free the node instead"]
    pub fn take(&mut self, id: NodeId) -> Box<dyn Object> {
        let object = self.free_subtree(id);
        self.drain_damaged();
        object
    }

    /// Adds to `set` every live node a node in it owns, with its subtree, and repeats for the
    /// nodes it added, so a node an owner owns goes with it wherever the app linked it. An entry
    /// already in `set` needs no walk, since `set` holds every child of its members.
    fn add_owned(&mut self, set: &mut HashSet<NodeId>) {
        if self.owners_with_roots == 0 {
            return;
        }
        let mut pending: Vec<NodeId> = set
            .iter()
            .copied()
            .filter(|node| self.owned_roots.get(node.0).is_some())
            .collect();
        while let Some(owner) = pending.pop() {
            let Some(roots) = self.owned_roots.remove(owner.0) else {
                continue;
            };
            self.owners_with_roots -= 1;
            for root in roots.list {
                let owned = self.objects.get(root).is_some()
                    && self.build_slots[root.0.index()].owner == Some(owner);
                if !owned || set.contains(&root) {
                    continue;
                }
                for member in self.subtree(root) {
                    if set.insert(member) && self.owned_roots.get(member.0).is_some() {
                        pending.push(member);
                    }
                }
            }
        }
    }

    /// Frees `id` and its subtree, and the nodes they own, and returns `id`'s object.
    #[track_caller]
    fn free_subtree(&mut self, id: NodeId) -> Box<dyn Object> {
        self.check_touched();
        self.check(id);
        self.guard(&[id]);
        let mut subtree = self.subtree(id);
        self.add_owned(&mut subtree);
        if self.adopted_builds > 0 && !self.is_building() {
            self.find_damaged(&subtree);
        }
        for node in &subtree {
            let sides = self.mirrored(*node);
            for tree in TreeKind::ALL {
                if self
                    .parent(tree, *node)
                    .is_some_and(|parent| !subtree.contains(&parent))
                {
                    self.unlink_unchecked(tree, *node, sides);
                }
            }
        }
        subtree.remove(&id);
        for node in subtree {
            drop(self.free_node(node));
        }
        let object = self.free_node(id);
        self.dispose_released();
        object
    }

    /// Returns the frame stages `id` needs redone, or none if `id` is stale.
    ///
    /// A new node needs layout and rendering, plus template application if a listed property
    /// affects [`Affects::TEMPLATE`]. A change to a property's effective value adds the stages
    /// its key [`affects`](crate::property::PropertyKey::affects).
    #[must_use]
    pub fn dirty(&self, id: NodeId) -> Affects {
        self.dirty_flags.get(id)
    }

    /// Adds `stages` to the frame stages `id` needs redone.
    ///
    /// # Panics
    ///
    /// Panics if `id` is stale.
    #[track_caller]
    pub fn mark_dirty(&mut self, id: NodeId, stages: Affects) {
        self.check(id);
        self.dirty_flags.mark(id, stages);
    }

    /// Says whether `id` is drawn by its logical parent rather than on its own, as an inline run is
    /// drawn by the text block that holds it.
    ///
    /// While it is and has a logical parent, `id` keeps no dirty flags: every stage marked on it,
    /// by a property change or [`mark_dirty`](Self::mark_dirty), is marked on its logical parent
    /// instead, and on up while that parent is drawn by its own. Without a parent it keeps its
    /// marks, and they move up when it joins one. Joining or leaving a parent marks the parent for
    /// layout and rendering, since what it draws changed, and so does turning this on or off; a
    /// node that draws on its own again is marked too.
    ///
    /// # Panics
    ///
    /// Panics if `id` is stale.
    #[track_caller]
    pub fn set_drawn_by_parent(&mut self, id: NodeId, drawn: bool) {
        self.check(id);
        if self.dirty_flags.is_drawn_by_parent(id) == drawn {
            return;
        }
        self.dirty_flags.set_drawn_by_parent(id, drawn);
        let parent = self.parent(TreeKind::Logical, id);
        self.dirty_flags
            .redirect(id, if drawn { parent } else { None });
        if !drawn {
            self.mark_dirty(id, Affects::LAYOUT | Affects::RENDER);
        }
        if let Some(parent) = parent {
            self.mark_dirty(parent, Affects::LAYOUT | Affects::RENDER);
        }
    }

    /// Removes `stages` from the frame stages `id` needs redone, once they have been redone.
    ///
    /// # Panics
    ///
    /// Panics if `id` is stale.
    #[track_caller]
    pub fn clear_dirty(&mut self, id: NodeId, stages: Affects) {
        self.check(id);
        self.dirty_flags.clear(id, stages);
    }

    /// Hands over the nodes marked `stage` that are `root` or under it in `tree`, each once and in
    /// no particular order, and clears `stage` from them. Nodes marked `stage` elsewhere stay for
    /// the stage's other roots, such as another surface's.
    ///
    /// The tree queues a node when a mark adds `stage` to it, so this costs what was marked, not
    /// the size of the tree. A queued node every root asking for `stage` has found outside it
    /// leaves the queue, and comes back when the structure of a tree changes or a root asks for the
    /// first time since it did. [`Affects::LAYOUT`], [`Affects::PARENT_LAYOUT`],
    /// [`Affects::PARENT_ARRANGE`] and [`Affects::TEMPLATE`] each have their own queue.
    ///
    /// # Panics
    ///
    /// Panics if `root` is stale, or if `stage` isn't queued.
    #[track_caller]
    pub fn take_dirty(&mut self, stage: Affects, tree: TreeKind, root: NodeId) -> Vec<NodeId> {
        self.check(root);
        let key = (stage, tree, root);
        if self.dirty_flags.is_queue_empty(stage)
            && self.outside.idle(self.structure_generation, key)
        {
            return Vec::new();
        }
        let (requeue, mut take) = self.outside.begin(self.structure_generation, key);
        self.dirty_flags.requeue(stage, requeue);
        let mut taken = Vec::new();
        self.dirty_flags.retain_queued(stage, |node| {
            if !self.dirty_flags.get(node).contains(stage) {
                return false;
            }
            match self
                .outside
                .place(&mut take, node, || self.is_within(tree, node, root))
            {
                Place::Within => {
                    self.dirty_flags.clear(node, stage);
                    taken.push(node);
                    false
                }
                Place::Queued => true,
                Place::Parked => false,
            }
        });
        self.outside.end(take);
        taken
    }

    /// Returns whether any node was marked dirty since the last call, and clears that.
    ///
    /// Every path that marks a node dirty sets it: a property change,
    /// [`mark_dirty`](Self::mark_dirty), a new node and a change to a node's visual children.
    /// Clearing flags doesn't. The frame pipeline asks after each change it handles, so it needn't
    /// walk the tree to know a frame is needed.
    ///
    /// # Panics
    ///
    /// In debug builds, if a node handed out by [`get_mut`](UiTree::get_mut) since the last check
    /// had a property field replaced: write a property with `set` instead.
    #[must_use = "the flag is cleared, so a caller that ignores it loses the request for a frame"]
    pub fn take_pending(&self) -> bool {
        self.check_touched();
        self.dirty_flags.take_pending()
    }

    /// Returns `node`'s value of the attached property `key`: the value it holds, or for an
    /// inheriting key the value of its nearest ancestor along
    /// [`inheritance_parent`](UiTree::inheritance_parent) that holds one, as an attached
    /// value or a field sharing the key, or the key's default. Reading never stores anything on the
    /// node.
    ///
    /// # Panics
    ///
    /// Panics if `node` is stale.
    #[track_caller]
    #[must_use]
    pub fn attached<T>(&self, node: NodeId, key: &'static AttachedKey<T>) -> T
    where
        T: PartialEq + Clone + 'static,
    {
        if let Some(property) = self.held(node, key) {
            return property.get();
        }
        let inheritance = key.key().inheritance();
        let source = key
            .key()
            .inherits()
            .then(|| {
                self.walk()
                    .ancestors(node)
                    .find_map(|ancestor| self.held(ancestor, key))
            })
            .flatten();
        match source {
            Some(source) => source.with(|inherited| {
                inheritance.resolve(None, || key.default_value(), Some(inherited), T::clone)
            }),
            None => key.default_value(),
        }
    }

    /// Returns `node`'s property for the attached property `key`: a field that shares the key, or
    /// its attached value, created at the key's default the first time. A new property is connected
    /// to the node's dirty flags like any of its fields, and its levels let a style value and a
    /// local value compete as usual. An inheriting property follows its nearest ancestor along
    /// [`inheritance_parent`](UiTree::inheritance_parent) that holds the key, and the node's
    /// descendants that hold it follow the new one. The value implements [`Debug`] so a property
    /// visitor can inspect it without knowing its type.
    ///
    /// # Panics
    ///
    /// Panics if `node` is stale.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::{Affects, PropertyVisitor, AttachedKey, Inheritance, Precedence};
    /// use artic_core::tree::UiTree;
    ///
    /// static ROW: AttachedKey<usize> =
    ///     AttachedKey::new("Row", Affects::LAYOUT, Inheritance::None, || 0);
    ///
    /// #[derive(Debug)]
    /// struct Button;
    /// impl Object for Button {
    ///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let button = tree.alloc(Box::new(Button));
    /// assert_eq!(tree.attached(button, &ROW), 0);
    ///
    /// tree.attached_property(button, &ROW).set_at(Precedence::StyleSetter, 2);
    /// tree.attached_property(button, &ROW).set(1);
    /// assert_eq!(tree.attached(button, &ROW), 1, "a local value overrides a style value");
    /// ```
    #[track_caller]
    pub fn attached_property<T>(
        &mut self,
        node: NodeId,
        key: &'static AttachedKey<T>,
    ) -> Property<T>
    where
        T: PartialEq + Debug + 'static,
    {
        if let Some(property) = self.held(node, key) {
            return property;
        }
        let property = Property::new_unowned(key.key(), key.default_value());
        marking(AnyProperty::new(&property), &self.dirty_flags.shared(node));
        self.attached_values.insert(node, Box::new(property));
        if key.key().inherits() {
            self.walk().relink(node);
        }
        property
    }

    /// Visits the node's fields in the order its [`Object`] lists them, then its attached values
    /// in insertion order. Reading a view leaves the running observer unsubscribed.
    ///
    /// # Panics
    ///
    /// Panics if `node` is stale.
    #[track_caller]
    pub fn visit_properties(&self, node: NodeId, mut visit: impl FnMut(PropertyView<'_>)) {
        for_each_property(self.objects.object(node), |property| {
            visit(PropertyView::new(property, false))
        });
        for property in self.attached_values.of(node) {
            visit(PropertyView::new(property, true));
        }
    }

    /// Returns `node`'s property of the kind `key`: its field of that kind, else its attached
    /// value, or `None` when it has neither. Reading never stores anything on the node.
    ///
    /// It reaches a property without knowing the node's type, so code that has only a key, such as
    /// a UI language's runtime loader, writes the same property whichever type declared it.
    ///
    /// # Panics
    ///
    /// Panics if `node` is stale.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::Object;
    /// use artic_core::property::{
    ///     Affects, Inheritance, Precedence, Property, PropertyKey, PropertyVisitor,
    /// };
    /// use artic_core::tree::UiTree;
    ///
    /// static WIDTH: PropertyKey<f32> =
    ///     PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
    /// static HEIGHT: PropertyKey<f32> =
    ///     PropertyKey::new("Height", Affects::LAYOUT, Inheritance::None);
    ///
    /// #[derive(Debug)]
    /// struct Panel {
    ///     width: Property<f32>,
    /// }
    /// impl Object for Panel {
    ///     fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
    ///         visitor.visit(&self.width);
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let panel = tree.alloc(Box::new(Panel { width: Property::new(&WIDTH, 0.0) }));
    ///
    /// tree.property(panel, &WIDTH)
    ///     .expect("a field of that kind")
    ///     .set_at(Precedence::Local, 120.0);
    /// assert_eq!(tree.get_as::<Panel>(panel).map(|panel| panel.width.get()), Some(120.0));
    /// assert!(tree.property(panel, &HEIGHT).is_none());
    /// ```
    #[track_caller]
    #[must_use]
    pub fn property<T>(&self, node: NodeId, key: &'static PropertyKey<T>) -> Option<Property<T>>
    where
        T: PartialEq + 'static,
    {
        inheritance::with_property(
            &self.objects,
            &self.attached_values,
            node,
            KeyId::of(key),
            |property| {
                *property
                    .downcast::<T>()
                    .expect("a key's property has the key's value type")
            },
        )
    }

    /// Panics if `id` is stale: every edit checks its nodes before it reaches their parts.
    #[track_caller]
    fn check(&self, id: NodeId) {
        self.objects.object(id);
    }

    fn tree(&self, tree: TreeKind) -> &Tree {
        match tree {
            TreeKind::Logical => &self.logical,
            TreeKind::Visual => &self.visual,
        }
    }

    fn tree_mut(&mut self, tree: TreeKind) -> &mut Tree {
        match tree {
            TreeKind::Logical => &mut self.logical,
            TreeKind::Visual => &mut self.visual,
        }
    }

    #[track_caller]
    fn check_attach(
        &mut self,
        tree: TreeKind,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
    ) {
        if let Err(error) = self.check_link(tree, parent, index, child) {
            panic!("{error}");
        }
    }

    /// Whether linking `child` under `parent` in `tree` would succeed, at `index` or at the end:
    /// both nodes in the tree, `index` in range once `child` has left its current parent, and no
    /// cycle. Changes no link.
    fn check_link(
        &mut self,
        tree: TreeKind,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
    ) -> Result<(), LinkError> {
        for node in [parent, child] {
            if !self.contains(node) {
                return Err(LinkError::NotInTree(node));
            }
        }
        if self.reaches_up(parent, child) {
            return Err(LinkError::Cycle {
                tree,
                parent,
                child,
            });
        }
        self.check_index(tree, parent, index, child)
    }

    /// Whether `target` is `node` or one of its ancestors through any mix of parent links.
    /// Follows a single chain, then marks from the first node whose parents differ.
    fn reaches_up(&mut self, mut node: NodeId, target: NodeId) -> bool {
        loop {
            if node == target {
                return true;
            }
            match (self.logical.parent(node), self.visual.parent(node)) {
                (Some(left), Some(right)) if left != right => break,
                (Some(parent), _) | (_, Some(parent)) => node = parent,
                (None, None) => return false,
            }
        }
        let slots = self.objects.slot_count();
        self.walk_marks.resize(slots, 0);
        self.walk_epoch = self.walk_epoch.wrapping_add(1);
        if self.walk_epoch == 0 {
            self.walk_marks.fill(0);
            self.walk_epoch = 1;
        }
        self.walk_stack.clear();
        loop {
            if node == target {
                return true;
            }
            let mark = &mut self.walk_marks[node.0.index()];
            if *mark != self.walk_epoch {
                *mark = self.walk_epoch;
                match (self.logical.parent(node), self.visual.parent(node)) {
                    (Some(logical), Some(visual)) if logical != visual => {
                        self.walk_stack.push(visual);
                        node = logical;
                        continue;
                    }
                    (Some(parent), _) | (_, Some(parent)) => {
                        node = parent;
                        continue;
                    }
                    (None, None) => {}
                }
            }
            let Some(next) = self.walk_stack.pop() else {
                return false;
            };
            node = next;
        }
    }

    /// Checks the insertion index after the child leaves its old parent.
    fn check_index(
        &self,
        tree: TreeKind,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
    ) -> Result<(), LinkError> {
        if let Some(index) = index {
            let mut len = self.tree(tree).children(parent).len();
            if self.tree(tree).parent(child) == Some(parent) {
                len -= 1;
            }
            if index > len {
                return Err(LinkError::IndexOutOfRange { index, len });
            }
        }
        Ok(())
    }

    /// Refuses a parent whose two child lists differ, as `shared` does, without comparing them in
    /// full unless an edit to one tree alone came since the last comparison that found them equal
    /// (and a length difference is refused first, in constant time).
    fn check_pair(&mut self, parent: NodeId) -> Result<(), LinkError> {
        let [logical, visual] = TreeKind::ALL.map(|tree| self.tree(tree).children(parent).len());
        if logical != visual {
            return Err(LinkError::ChildrenDiffer { parent });
        }
        if self.paired != Some((parent, self.one_sided)) {
            self.shared(parent)?;
            self.paired = Some((parent, self.one_sided));
        }
        Ok(())
    }

    /// Says that both trees give `node` up together: it has the same parent in each.
    fn mirrored(&self, node: NodeId) -> Sides {
        let [logical, visual] = TreeKind::ALL.map(|tree| self.parent(tree, node));
        if logical.is_some() && logical == visual {
            Sides::Both
        } else {
            Sides::One
        }
    }

    fn shared(&self, parent: NodeId) -> Result<&[NodeId], LinkError> {
        let [logical, visual] = TreeKind::ALL.map(|tree| self.tree(tree).children(parent));
        if logical == visual {
            Ok(logical)
        } else {
            Err(LinkError::ChildrenDiffer { parent })
        }
    }

    /// Moves `child` under `parent` in `tree`. `leaving` and `joining` say whether the other tree
    /// gets the same edit at the child's old parent and at `parent`.
    #[track_caller]
    fn place(
        &mut self,
        tree: TreeKind,
        parent: NodeId,
        index: Option<usize>,
        child: NodeId,
        leaving: Sides,
        joining: Sides,
    ) {
        self.guard(&[parent, child]);
        let bridged = tree == TreeKind::Visual && self.walk().bridge(child).is_some();
        if self.unlink_unchecked(tree, child, leaving).is_some() {
            self.record_cut(child);
        }
        let index = index.unwrap_or_else(|| self.tree(tree).children(parent).len());
        self.attach(tree, parent, index, child, joining);
        if bridged && self.walk().bridge(child).is_none() {
            self.walk().relink(child);
        }
    }

    fn attach(
        &mut self,
        tree: TreeKind,
        parent: NodeId,
        index: usize,
        child: NodeId,
        sides: Sides,
    ) {
        self.tree_mut(tree).link(parent, index, child);
        self.structure_generation += 1;
        self.children_changed(tree, parent, sides);
        if tree == TreeKind::Visual {
            self.visual_links.record(child);
        }
        if tree == TreeKind::Logical {
            self.walk().relink(child);
            self.redraw_parent(child, Some(parent), parent);
        } else if self.walk().bridge(child) == Some(parent) {
            self.walk().relink(child);
        }
    }

    /// The links and values an inheritance walk reads.
    fn walk(&self) -> inheritance::Walk<'_> {
        inheritance::Walk {
            objects: &self.objects,
            attached: &self.attached_values,
            logical: &self.logical,
            visual: &self.visual,
            slots: &self.build_slots,
        }
    }

    #[track_caller]
    fn unlink(&mut self, tree: TreeKind, node: NodeId, sides: Sides) -> Option<NodeId> {
        self.guard(&[node]);
        let parent = self.unlink_unchecked(tree, node, sides)?;
        self.record_cut(node);
        Some(parent)
    }

    /// Cuts `node` from its parent in `tree` with no guard and no record, as freeing does.
    fn unlink_unchecked(&mut self, tree: TreeKind, node: NodeId, sides: Sides) -> Option<NodeId> {
        let parent = self.tree_mut(tree).unlink(node)?;
        self.structure_generation += 1;
        self.children_changed(tree, parent, sides);
        if tree == TreeKind::Visual {
            self.visual_links.record(node);
        }
        if tree == TreeKind::Logical {
            self.redraw_parent(node, None, parent);
        }
        Some(parent)
    }

    /// When `node` is drawn by its logical parent, points its marks at `into` and marks `parent`,
    /// the parent it joined or left, since what that parent draws changed.
    fn redraw_parent(&mut self, node: NodeId, into: Option<NodeId>, parent: NodeId) {
        if self.dirty_flags.is_drawn_by_parent(node) {
            self.dirty_flags.redirect(node, into);
            self.mark_dirty(parent, Affects::LAYOUT | Affects::RENDER);
        }
    }

    /// A node's visual children size and place it, so changing them means laying it out again.
    fn children_changed(&mut self, tree: TreeKind, parent: NodeId, sides: Sides) {
        self.relinked[tree as usize].insert(parent, ());
        if sides == Sides::One {
            self.one_sided += 1;
        }
        if tree == TreeKind::Visual {
            self.mark_dirty(parent, Affects::LAYOUT);
        }
    }

    /// Panics, in debug builds, if a node `get_mut` handed out lists other properties than it did
    /// then.
    fn check_touched(&self) {
        #[cfg(debug_assertions)]
        {
            for (node, listed) in self.touched.borrow().iter() {
                assert!(
                    property_ids(self.objects.object(*node)) == *listed,
                    "node {node:?}: a property field was replaced through get_mut or get_as_mut; write it with set instead"
                );
            }
            self.touched.borrow_mut().clear();
        }
    }

    #[track_caller]
    fn held<T>(&self, node: NodeId, key: &'static AttachedKey<T>) -> Option<Property<T>>
    where
        T: PartialEq + 'static,
    {
        self.property(node, key.key())
    }
}

/// Gives `property` a sink that adds its stages to the node's flags in `dirty` when its effective
/// value changes. Returns the stages the sink marks.
fn marking(property: AnyProperty<'_>, dirty: &DirtyHandle) -> Affects {
    let (dirty, affects) = (dirty.clone(), property.affects());
    property.sink(move || dirty.mark(affects));
    affects
}

#[cfg(debug_assertions)]
fn property_ids(object: &dyn Object) -> Vec<SignalId> {
    let mut ids = Vec::new();
    for_each_property(object, |property| ids.push(property.id()));
    ids
}

#[cfg(test)]
mod tests;
