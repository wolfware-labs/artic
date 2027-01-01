// How a property change reaches the nodes that inherit it: a write to a root's property that a
// whole tree of followers inherits, and building such a tree. Also the checked typed handle a
// loaded view takes to each named node, and freeing a whole subtree in one call, whose walk
// (`UiTree::subtree`) follows child links of both trees, as a hot reload's swap frees a view's
// content.
//
// Compare against main as the reactive benches do:
//
//   cargo bench -p artic-core --bench tree -- --save-baseline main
//   cargo bench -p artic-core --bench tree -- --baseline main
//
// The write bench checks, inside its closure, that its writes reached every node: a run filtered
// to other benches never runs the writes, so a check after `bench_function` would fail it. The
// free bench checks once, before it's timed, that one free empties the tree. The property visit
// bench lists every field and attached value in a tree of inheriting nodes, reading and formatting
// each value untracked, and checks the count once before timing.
// The attached benches create, write and read an attached value held by the node, inherited from
// 1, 8 or 32 levels up, or supplied by default. Each checks what it reads or writes before timing.
// The scaling groups, `link_both_children`, `free_children` and `link_templated_alternating`, run
// 1,024, 4,096 and 16,384 nodes and show whether a cost grows with the count it is paid on: work
// linear in the count takes about four times the instructions at each step. Each checks before
// timing that the work did what its name says.
// Before timing, the handler benches check that tree/add_handler/{1,32,256} grows a live list
// by one, tree/add_handler/pruning/{1,32,256} replaces disposed cells with one live handler,
// tree/handlers/32 reads all 32 saved handlers, and tree/free_with_handlers/8 empties the tree
// and invalidates all eight saved handlers.
// tree/handle and tree/typed check each handle's id before timing lookup directly and through a
// typed node, respectively.
// The template benches allocate and free nodes whose enabled flag selects a template, then time
// marking and taking the template queue separately. Both check the nodes before timing.
// tree/build_owned checks the number of ids the scope lists before timing each batch.
// tree/alloc_owned allocates nodes owned by a live node, and tree/free_owner frees an owner whose
// owned nodes are linked nowhere; both check the node count before timing.
// The adopted benches free nodes while owners hold adopted builds. tree/free_instance_node frees a
// part of an adopted build, which removes the build and marks its owner. tree/free_subtree_adopted
// and tree/free_owner_adopted run tree/free_subtree's and tree/free_owner's frees with an adopted
// build in the tree, so each freed node pays its owner chain. tree/free_later_built frees a node
// built later for a part, whose chain passes two adopted owners; tree/free_later_built/unadopted
// is the same shape with no build adopted. Each checks, before timing, what the free left.
// tree/adopt_chain/{100,1000,10000} adopts a build of that many nodes, each in a nested scope the
// node before it owns, and checks once that the build was adopted: the check of each node reads
// its owner and two stamps, so the count should grow in step with the length.
// The visual link log keeps the children whose visual parent changed, for the lifecycle pass.
// tree/visual_log/insert/{1,32,256} links that many fresh children, which logs each once;
// tree/visual_log/relink/{1,32,256} moves children that are already logged to another parent,
// which finds each entry again; tree/visual_log/take/{1,32,256} takes a log of that many live
// nodes. Each checks before timing that the log lists every child once.

#[path = "common/mod.rs"]
mod common;

use artic_core::Object;
use artic_core::event::EventKey;
use artic_core::property::{
    Affects, AttachedKey, Inheritance, Property, PropertyKey, PropertyVisitor, inherit,
};
use artic_core::reactive::Scope;
use artic_core::tree::{Handle, NodeId, Owned, TreeKind, UiTree};
use common::SCALES;
use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::sync::atomic::AtomicBool;

static ENABLED: PropertyKey<bool> = PropertyKey::new(
    "Enabled",
    Affects::RENDER,
    Inheritance::Combine(inherit::and),
);

static ROW: AttachedKey<usize> = AttachedKey::new("Row", Affects::LAYOUT, Inheritance::None, || 0);
static SIZE: AttachedKey<usize> =
    AttachedKey::new("Size", Affects::LAYOUT, Inheritance::Replace, || 14);

static TEMPLATE_ENABLED: PropertyKey<bool> =
    PropertyKey::new("Enabled", Affects::TEMPLATE, Inheritance::None);

/// A node with an enabled flag that either inherits or selects a template.
#[derive(Debug)]
struct Toggle {
    enabled: Property<bool>,
}

impl Object for Toggle {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.enabled);
    }
}

/// A node whose enabled flag starts true, with no parent yet.
fn toggle(tree: &mut UiTree) -> NodeId {
    tree.alloc(Box::new(Toggle {
        enabled: Property::new(&ENABLED, true),
    }))
}

/// A root and `count` nodes under it, in rows of ten, each row under the one before, so the tree
/// is both wide and deep. Returns the root's flag and every node.
fn build(tree: &mut UiTree, count: usize) -> (Property<bool>, Vec<NodeId>) {
    let enabled = Property::new(&ENABLED, true);
    let mut nodes = vec![tree.alloc(Box::new(Toggle { enabled }))];
    for index in 0..count {
        let node = toggle(tree);
        let parent = nodes[index / 10];
        tree.add_child(TreeKind::Logical, parent, node);
        nodes.push(node);
    }
    (enabled, nodes)
}

// Mark every child and drain the given stage's queue under a single root.
fn stage_queue(c: &mut Criterion, name: &str, stage: Affects) {
    let mut group = c.benchmark_group(name);
    for count in [100, 1000] {
        let mut tree = UiTree::new();
        let (_, nodes) = build(&mut tree, count);
        let root = nodes[0];
        let children = &nodes[1..];
        for &child in children {
            tree.add_child(TreeKind::Visual, root, child);
        }
        let mut pass = || {
            for &child in children {
                tree.mark_dirty(child, stage);
            }
            tree.take_dirty(stage, TreeKind::Visual, root)
        };
        let taken = pass();
        assert_eq!(taken.len(), count);
        assert!(children.iter().all(|child| taken.contains(child)));
        group.bench_function(BenchmarkId::from_parameter(count), |b| b.iter(&mut pass));
    }
    group.finish();
}

// Compare three stage queues on the same tree shape.
fn stage_queues(c: &mut Criterion) {
    stage_queue(c, "tree/parent_layout_queue", Affects::PARENT_LAYOUT);
    stage_queue(c, "tree/parent_arrange_queue", Affects::PARENT_ARRANGE);
    stage_queue(c, "tree/template_queue", Affects::TEMPLATE);
}

// Allocate and free nodes whose enabled flag selects their template.
fn alloc_templated(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/alloc_templated");
    for count in [100, 1000] {
        let allocate = || {
            let mut tree = UiTree::new();
            let nodes: Vec<_> = (0..count)
                .map(|_| {
                    tree.alloc(Box::new(Toggle {
                        enabled: Property::new(&TEMPLATE_ENABLED, true),
                    }))
                })
                .collect();
            (tree, nodes)
        };
        let (tree, nodes) = allocate();
        assert_eq!(tree.len(), count);
        assert!(
            nodes
                .iter()
                .all(|&node| tree.dirty(node).contains(Affects::TEMPLATE))
        );
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                let (mut tree, nodes) = allocate();
                for node in nodes {
                    tree.free(node);
                }
            });
        });
    }
    group.finish();
}

// Open an owned build scope around the allocations of one factory call.
fn build_owned(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/build_owned");
    for count in [100, 1000] {
        let allocate = || {
            let mut tree = UiTree::new();
            let (result, owned) = tree.build_owned(None, |tree| {
                for _ in 0..count {
                    let _ = tree.alloc(Box::new(Part));
                }
            });
            result.unwrap();
            owned
        };
        assert_eq!(allocate().len(), count);
        group.bench_function(BenchmarkId::from_parameter(count), |b| b.iter(allocate));
    }
    group.finish();
}

/// A tree with one owner and `count` nodes it owns, none of them linked to it.
fn owner_with(count: usize) -> (UiTree, NodeId) {
    owner_built(count, false)
}

/// [`owner_with`], where the owner also adopts the build of its `count` nodes when `adopt` is set.
fn owner_built(count: usize, adopt: bool) -> (UiTree, NodeId) {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Part));
    let (result, owned) = tree.build_owned(Some(owner), |tree| {
        for _ in 0..count {
            let _ = tree.alloc(Box::new(Part));
        }
    });
    result.unwrap();
    if adopt {
        tree.adopt_build(owner, owned, Scope::new_root());
    }
    (tree, owner)
}

// Allocate nodes owned by a live node, each of which joins its owner's list.
fn alloc_owned(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/alloc_owned");
    for count in SCALES {
        assert_eq!(owner_with(count).0.len(), count + 1);
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| owner_with(count))
        });
    }
    group.finish();
}

// Free an owner, which finds the nodes it owns through its list although none is linked to it.
fn free_owner(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/free_owner");
    for count in [100, 1000] {
        let free = |(mut tree, owner): (UiTree, NodeId)| {
            tree.free(black_box(owner));
            tree
        };
        assert!(free(owner_with(count)).is_empty());
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(|| owner_with(count), free, BatchSize::LargeInput)
        });
    }
    group.finish();
}

// A write to the root's flag, which every node inherits: each is marked render-dirty.
fn root_write(c: &mut Criterion) {
    let mut group = c.benchmark_group("inherit/root_write");
    for count in [100, 1000] {
        let mut tree = UiTree::new();
        let (enabled, nodes) = build(&mut tree, count);
        for node in &nodes {
            tree.clear_dirty(*node, Affects::LAYOUT | Affects::RENDER);
        }
        let mut value = true;
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                value = !value;
                enabled.set(value);
            });
            assert!(
                nodes
                    .iter()
                    .all(|node| tree.dirty(*node).contains(Affects::RENDER)),
                "a node missed the change"
            );
        });
    }
    group.finish();
}

// Building a tree of `count` inheriting nodes under a root.
fn build_tree(c: &mut Criterion) {
    let mut group = c.benchmark_group("inherit/build");
    for count in [100, 1000] {
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                let mut tree = UiTree::new();
                let (_, nodes) = build(&mut tree, count);
                for node in nodes.into_iter().rev() {
                    tree.free(node);
                }
            });
        });
    }
    group.finish();
}

// Link an instance root, built for a control, under it and cut it again: each change relinks the
// instance's inheriting nodes to the control, or away from it.
fn template_root(c: &mut Criterion) {
    let mut group = c.benchmark_group("inherit/template_root");
    for count in [100, 1000] {
        let mut tree = UiTree::new();
        let enabled = Property::new(&ENABLED, true);
        let control = tree.alloc(Box::new(Toggle { enabled }));
        enabled.set(false);
        let (built, _) = tree.build_owned(Some(control), |tree| build(tree, count));
        let (_, nodes) = built.unwrap();
        let (root, deepest) = (nodes[0], nodes[count]);
        tree.add_child(TreeKind::Visual, control, root);
        assert!(!tree.get_as::<Toggle>(deepest).unwrap().enabled.get());
        tree.detach(TreeKind::Visual, root);
        assert!(tree.get_as::<Toggle>(deepest).unwrap().enabled.get());
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                tree.add_child(TreeKind::Visual, control, root);
                tree.detach(TreeKind::Visual, root);
            });
        });
    }
    group.finish();
}

// Read and format every field and attached value in a tree of inheriting nodes.
fn visit_properties(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/visit_properties");
    for count in [100, 1000] {
        let mut tree = UiTree::new();
        let (_, nodes) = build(&mut tree, count - 1);
        for (index, &node) in nodes.iter().enumerate() {
            tree.attached_property(node, &ROW).set(index);
        }
        let visit = || {
            let mut seen = 0;
            for &node in &nodes {
                tree.visit_properties(node, |view| {
                    black_box((
                        view.name(),
                        view.source(),
                        view.is_attached(),
                        view.value::<bool>(),
                    ));
                    view.with_value(|value| {
                        black_box(format!("{value:?}"));
                    });
                    seen += 1;
                });
            }
            seen
        };
        assert_eq!(visit(), count * 2);
        group.bench_function(BenchmarkId::from_parameter(count), |b| b.iter(visit));
    }
    group.finish();
}

// Check each lookup against the node it started from before timing the same walk.
fn handle_lookup(
    c: &mut Criterion,
    name: &str,
    lookup: impl Fn(&UiTree, NodeId) -> Option<Handle<Toggle>>,
) {
    let mut group = c.benchmark_group(name);
    for count in [100, 1000] {
        let mut tree = UiTree::new();
        let (_, nodes) = build(&mut tree, count);
        for &node in &nodes {
            assert_eq!(lookup(&tree, node).map(Handle::id), Some(node));
        }
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                for &node in &nodes {
                    black_box(lookup(&tree, black_box(node)));
                }
            });
        });
    }
    group.finish();
}

fn handle(c: &mut Criterion) {
    handle_lookup(c, "tree/handle", UiTree::handle::<Toggle>);
}

fn typed(c: &mut Criterion) {
    handle_lookup(c, "tree/typed", |tree, id| {
        tree.typed(id)?.handle::<Toggle>()
    });
}

/// The tree [`build`] makes, with parts linked under three of its nodes in the visual tree only,
/// one of which has a logical child of its own, so a walk of both trees, in a mix, reaches every
/// node. Returns the tree and its root.
fn mixed(count: usize) -> (UiTree, NodeId) {
    let mut tree = UiTree::new();
    let (_, nodes) = build(&mut tree, count);
    let mut part = || toggle(&mut tree);
    let parts = [part(), part(), part(), part()];
    tree.add_child(TreeKind::Visual, nodes[1], parts[0]);
    tree.add_child(TreeKind::Visual, nodes[count / 2], parts[1]);
    tree.add_child(TreeKind::Visual, nodes[count], parts[2]);
    tree.add_child(TreeKind::Logical, parts[2], parts[3]);
    (tree, nodes[0])
}

// Freeing the root of a tree of `count` nodes, some linked in the visual tree only: one walk of
// both trees, then each node unlinked and freed.
fn free_subtree(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/free_subtree");
    for count in [100, 1000] {
        let (mut tree, root) = mixed(count);
        assert_eq!(tree.subtree(root).len(), tree.len());
        tree.free(root);
        assert!(tree.is_empty(), "the free left {} nodes", tree.len());
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(
                || mixed(count),
                |(mut tree, root)| {
                    tree.free(black_box(root));
                    tree
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// A tree of a root, a second parent and `count` children linked to the root in the visual tree,
/// with the log holding all of them.
fn logged(count: usize) -> (UiTree, [NodeId; 2], Vec<NodeId>) {
    let mut tree = UiTree::new();
    let parents = [toggle(&mut tree), toggle(&mut tree)];
    let children: Vec<NodeId> = (0..count).map(|_| toggle(&mut tree)).collect();
    for child in &children {
        tree.add_child(TreeKind::Visual, parents[0], *child);
    }
    (tree, parents, children)
}

// Links, relinks and takes the visual link log: one entry for each child however often it moved.
fn visual_log(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/visual_log");
    for count in [1, 32, 256] {
        let (mut tree, parents, children) = logged(count);
        assert_eq!(tree.take_visual_links().len(), count);
        for child in &children {
            tree.add_child(TreeKind::Visual, parents[1], *child);
            tree.add_child(TreeKind::Visual, parents[0], *child);
        }
        assert_eq!(
            tree.take_visual_links().len(),
            count,
            "a child moved twice is logged once"
        );
        group.bench_function(BenchmarkId::new("insert", count), |b| {
            b.iter_batched(
                || {
                    let mut tree = UiTree::new();
                    let parent = toggle(&mut tree);
                    let children: Vec<NodeId> = (0..count).map(|_| toggle(&mut tree)).collect();
                    (tree, parent, children)
                },
                |(mut tree, parent, children)| {
                    for child in &children {
                        tree.add_child(TreeKind::Visual, parent, black_box(*child));
                    }
                    tree
                },
                BatchSize::SmallInput,
            );
        });
        group.bench_function(BenchmarkId::new("relink", count), |b| {
            b.iter_batched(
                || logged(count),
                |(mut tree, parents, children)| {
                    for child in &children {
                        tree.add_child(TreeKind::Visual, parents[1], black_box(*child));
                    }
                    tree
                },
                BatchSize::SmallInput,
            );
        });
        group.bench_function(BenchmarkId::new("take", count), |b| {
            b.iter_batched(
                || logged(count).0,
                |mut tree| tree.take_visual_links(),
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// Adds to `tree` an owner that adopted the build of two nodes it made, linked nowhere, and returns
/// the owner.
fn adopt_pair(tree: &mut UiTree) -> NodeId {
    let owner = tree.alloc(Box::new(Part));
    let (result, owned) = tree.build_owned(Some(owner), |tree| {
        for _ in 0..2 {
            let _ = tree.alloc(Box::new(Part));
        }
    });
    result.unwrap();
    tree.adopt_build(owner, owned, Scope::new_root());
    owner
}

/// [`mixed`] beside one owner that adopted a build of two nodes. Returns the tree, the root of the
/// mixed tree and the owner.
fn mixed_adopted(count: usize) -> (UiTree, NodeId, NodeId) {
    let (mut tree, root) = mixed(count);
    let owner = adopt_pair(&mut tree);
    (tree, root, owner)
}

// Freeing the root of the mixed tree while an unrelated build is adopted: each freed node reads its
// owner, finds none, and the build stays.
fn free_subtree_adopted(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/free_subtree_adopted");
    for count in [100, 1000] {
        let free = |(mut tree, root, owner): (UiTree, NodeId, NodeId)| {
            tree.free(black_box(root));
            (tree, owner)
        };
        let (tree, owner) = free(mixed_adopted(count));
        assert!(tree.has_build(owner));
        assert!(!tree.dirty(owner).contains(Affects::TEMPLATE));
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(|| mixed_adopted(count), free, BatchSize::SmallInput);
        });
    }
    group.finish();
}

// Freeing an owner that also adopted the build of the nodes it owns: each node's walk stops at the
// owner, which goes in the same call, and the build's scope is disposed once everything is freed.
fn free_owner_adopted(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/free_owner_adopted");
    for count in [100, 1000] {
        let free = |(mut tree, owner): (UiTree, NodeId)| {
            tree.free(black_box(owner));
            tree
        };
        assert!(free(owner_built(count, true)).is_empty());
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(|| owner_built(count, true), free, BatchSize::LargeInput)
        });
    }
    group.finish();
}

/// An outer owner whose build holds an inner owner, whose build holds a part, with a node built
/// later for the part and linked under it. Returns the tree, both owners and the later node. With
/// `adopt` unset the builds are not adopted and their scopes are disposed at once, so both shapes
/// create and dispose the same scopes.
fn later_built(adopt: bool) -> (UiTree, [NodeId; 2], NodeId) {
    let settle = |tree: &mut UiTree, owner: NodeId, owned: Owned| {
        let scope = Scope::new_root();
        if adopt {
            tree.adopt_build(owner, owned, scope);
        } else {
            scope.dispose();
        }
    };
    let mut tree = UiTree::new();
    let outer = tree.alloc(Box::new(Part));
    let (inner, owned) = tree.build_owned(Some(outer), |tree| tree.alloc(Box::new(Part)));
    let inner = inner.unwrap();
    settle(&mut tree, outer, owned);
    let (part, owned) = tree.build_owned(Some(inner), |tree| tree.alloc(Box::new(Part)));
    let part = part.unwrap();
    settle(&mut tree, inner, owned);
    let (later, _) = tree.build_owned(Some(part), |tree| tree.alloc(Box::new(Part)));
    let later = later.unwrap();
    tree.add_child(TreeKind::Visual, outer, inner);
    tree.add_child(TreeKind::Visual, inner, part);
    tree.add_child(TreeKind::Visual, part, later);
    (tree, [outer, inner], later)
}

// Freeing a node built later for a part of an adopted build, inside another adopted build: its
// owner chain passes the part and both owners, none of whose builds made it, so nothing goes. The
// second id is the same free with no build adopted.
fn free_later_built(c: &mut Criterion) {
    let free = |(mut tree, owners, later): (UiTree, [NodeId; 2], NodeId)| {
        tree.free(black_box(later));
        (tree, owners)
    };
    let (tree, owners) = free(later_built(true));
    assert!(owners.iter().all(|&owner| tree.has_build(owner)));
    assert!(
        !owners
            .iter()
            .any(|&owner| tree.dirty(owner).contains(Affects::TEMPLATE))
    );
    let (tree, owners) = free(later_built(false));
    assert!(owners.iter().all(|&owner| !tree.has_build(owner)));
    assert!(
        !owners
            .iter()
            .any(|&owner| tree.dirty(owner).contains(Affects::TEMPLATE))
    );
    c.bench_function("tree/free_later_built", |b| {
        b.iter_batched(|| later_built(true), free, BatchSize::SmallInput);
    });
    c.bench_function("tree/free_later_built/unadopted", |b| {
        b.iter_batched(|| later_built(false), free, BatchSize::SmallInput);
    });
}

/// A control with an adopted build of a root over one part, linked under the control. Returns the
/// tree, the control and the part.
fn adopted_two_level() -> (UiTree, NodeId, NodeId) {
    let mut tree = UiTree::new();
    let control = tree.alloc(Box::new(Part));
    let (result, owned) = tree.build_owned(Some(control), |tree| {
        let root = tree.alloc(Box::new(Part));
        let part = tree.alloc(Box::new(Part));
        (root, part)
    });
    let (root, part) = result.unwrap();
    tree.adopt_build(control, owned, Scope::new_root());
    tree.add_child(TreeKind::Visual, control, root);
    tree.add_child(TreeKind::Visual, root, part);
    (tree, control, part)
}

// Freeing a part of an adopted build, which removes the whole build in the same call and marks its
// control.
fn free_instance_node(c: &mut Criterion) {
    let free = |(mut tree, control, part): (UiTree, NodeId, NodeId)| {
        tree.free(black_box(part));
        (tree, control)
    };
    let (tree, control) = free(adopted_two_level());
    assert!(!tree.has_build(control));
    assert!(tree.dirty(control).contains(Affects::TEMPLATE));
    c.bench_function("tree/free_instance_node", |b| {
        b.iter_batched(adopted_two_level, free, BatchSize::SmallInput);
    });
}

/// A tree whose owner has an unadopted build of `length` nodes, each made in a scope the node
/// before it owns, opened one after another from the outer scope. Returns the tree, the owner and
/// the build.
fn chain_build(length: usize) -> (UiTree, NodeId, Owned) {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Part));
    let (result, owned) = tree.build_owned(Some(owner), |tree| {
        let mut last = tree.alloc(Box::new(Part));
        for _ in 1..length {
            let (next, _) = tree.build_owned(Some(last), |tree| tree.alloc(Box::new(Part)));
            last = next.unwrap();
        }
    });
    result.unwrap();
    (tree, owner, owned)
}

// Adopting a build whose nodes each own the nested scope of the next.
fn adopt_chain(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/adopt_chain");
    for length in [100, 1000, 10_000] {
        let adopt = |(mut tree, owner, owned): (UiTree, NodeId, Owned)| {
            tree.adopt_build(black_box(owner), owned, Scope::new_root());
            (tree, owner)
        };
        let (tree, owner) = adopt(chain_build(length));
        assert!(tree.has_build(owner));
        group.bench_function(BenchmarkId::from_parameter(length), |b| {
            b.iter_batched(|| chain_build(length), adopt, BatchSize::LargeInput);
        });
    }
    group.finish();
}

static EVENT: AtomicBool = AtomicBool::new(false);

/// One node with `count` subscriptions, all live or all disposed together.
fn with_handlers(count: usize, dispose: bool) -> (UiTree, NodeId) {
    let (mut tree, node) = single();
    let key = EventKey::of(&EVENT);
    let mut subscribe = || {
        for index in 0..count {
            tree.add_handler(node, key, index);
        }
    };
    if dispose {
        let scope = Scope::new_root();
        scope.run(subscribe);
        scope.dispose();
    } else {
        subscribe();
    }
    (tree, node)
}

// Add one handler to a live list or prune a list of disposed cells before adding it.
fn add_handler(c: &mut Criterion) {
    let key = EventKey::of(&EVENT);
    for (name, dispose) in [
        ("tree/add_handler", false),
        ("tree/add_handler/pruning", true),
    ] {
        let mut group = c.benchmark_group(name);
        for count in [1, 32, 256] {
            let setup = || with_handlers(count, dispose);
            let add = |(mut tree, node): (UiTree, NodeId)| {
                tree.add_handler(node, key, count);
                tree
            };
            let (tree, node) = setup();
            let live = if dispose { 0 } else { count };
            assert_eq!(tree.handlers::<usize>(node, key).count(), live);
            let tree = add((tree, node));
            assert_eq!(tree.handlers::<usize>(node, key).count(), live + 1);
            group.bench_function(BenchmarkId::from_parameter(count), |b| {
                b.iter_batched(setup, add, BatchSize::LargeInput);
            });
        }
        group.finish();
    }
}

// Collect the subscriptions before reading each one, as a routed event does.
fn handlers(c: &mut Criterion) {
    let (tree, node) = with_handlers(32, false);
    let key = EventKey::of(&EVENT);
    let read = || {
        let saved: Vec<_> = tree.handlers::<usize>(node, key).collect();
        saved.into_iter().filter_map(|entry| entry.get()).count()
    };
    assert_eq!(read(), 32);
    c.bench_function("tree/handlers/32", |b| b.iter(read));
}

// Free a subscribed node and check that none of its saved handlers survive.
fn free_with_handlers(c: &mut Criterion) {
    let setup = || with_handlers(8, false);
    let free = |(mut tree, node): (UiTree, NodeId)| {
        tree.free(black_box(node));
        tree
    };
    let (tree, node) = setup();
    let saved: Vec<_> = tree.handlers::<usize>(node, EventKey::of(&EVENT)).collect();
    assert_eq!(saved.len(), 8);
    assert!(free((tree, node)).is_empty());
    assert!(saved.iter().all(|entry| entry.get().is_none()));
    c.bench_function("tree/free_with_handlers/8", |b| {
        b.iter_batched(setup, free, BatchSize::LargeInput);
    });
}

/// A node without properties, so a link measures tree bookkeeping alone.
#[derive(Debug)]
struct Part;

impl Object for Part {
    fn visit_properties(&self, _: &mut PropertyVisitor<'_>) {}
}

/// A chain ending in content whose visual parent is a presenter below its logical parent.
fn templated(tree: &mut UiTree, depth: usize) -> NodeId {
    let mut control = tree.alloc(Box::new(Part));
    for _ in 2..depth {
        let next = tree.alloc(Box::new(Part));
        tree.link_both(control, None, next).unwrap();
        control = next;
    }
    let presenter = tree.alloc(Box::new(Part));
    let content = tree.alloc(Box::new(Part));
    tree.add_child(TreeKind::Visual, control, presenter);
    tree.add_child(TreeKind::Logical, control, content);
    tree.add_child(TreeKind::Visual, presenter, content);
    content
}

/// At every rung the two parents differ and their paths rejoin two links above the rung.
fn ladder(tree: &mut UiTree, depth: usize) -> NodeId {
    let mut joint = tree.alloc(Box::new(Part));
    for _ in 0..depth / 2 {
        let next = tree.alloc(Box::new(Part));
        for kind in TreeKind::ALL {
            let side = tree.alloc(Box::new(Part));
            tree.add_child(kind, joint, side);
            tree.add_child(kind, side, next);
        }
        joint = next;
    }
    joint
}

// Moving a built subtree under each of two siblings exercises a link on an already built shape.
fn link(c: &mut Criterion) {
    let mut group = c.benchmark_group("tree/link");
    for (name, shape) in [
        ("templated", templated as fn(&mut UiTree, usize) -> NodeId),
        ("ladder", ladder),
    ] {
        for depth in [100, 1000] {
            let mut tree = UiTree::new();
            let root = shape(&mut tree, depth);
            let parents = [(); 2].map(|_| {
                let parent = tree.alloc(Box::new(Part));
                tree.link_both(root, None, parent).unwrap();
                parent
            });
            let child = tree.alloc(Box::new(Part));
            let leaf = tree.alloc(Box::new(Part));
            tree.link_both(child, None, leaf).unwrap();
            for parent in parents {
                tree.link(TreeKind::Visual, parent, None, child).unwrap();
                assert_eq!(tree.parent(TreeKind::Visual, child), Some(parent));
            }
            let mut destinations = parents.into_iter().cycle();
            group.bench_function(BenchmarkId::new(name, depth), |b| {
                b.iter_batched(
                    || destinations.next().unwrap(),
                    |parent| {
                        tree.link(TreeKind::Visual, black_box(parent), None, child)
                            .unwrap()
                    },
                    BatchSize::SmallInput,
                );
            });
        }
    }
    group.finish();
}

/// A parent and `count` children, none yet linked, all without properties.
fn unlinked_parts(count: usize) -> (UiTree, NodeId, Vec<NodeId>) {
    let mut tree = UiTree::new();
    let parent = tree.alloc(Box::new(Part));
    let children: Vec<NodeId> = (0..count).map(|_| tree.alloc(Box::new(Part))).collect();
    (tree, parent, children)
}

// Linking `count` children to one parent through `link_both`, which checks that the parent's two
// child lists match before each link.
fn link_both_children(c: &mut Criterion) {
    let mut group = c.benchmark_group("link_both_children");
    group.sample_size(10);
    for count in SCALES {
        let link = |(mut tree, parent, children): (UiTree, NodeId, Vec<NodeId>)| {
            for child in children {
                tree.link_both(parent, None, black_box(child)).unwrap();
            }
            (tree, parent)
        };
        let (tree, parent) = link(unlinked_parts(count));
        for kind in TreeKind::ALL {
            assert_eq!(tree.children(kind, parent).count(), count);
        }
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(|| unlinked_parts(count), link, BatchSize::PerIteration);
        });
    }
    group.finish();
}

/// A toggle with `count` toggle children in both trees, each inheriting its flag from the parent.
fn toggles(count: usize) -> (UiTree, NodeId, Vec<NodeId>) {
    let mut tree = UiTree::new();
    let parent = toggle(&mut tree);
    let children: Vec<NodeId> = (0..count).map(|_| toggle(&mut tree)).collect();
    for &child in &children {
        for kind in TreeKind::ALL {
            tree.add_child(kind, parent, child);
        }
    }
    (tree, parent, children)
}

// Freeing a parent of `count` children that each inherit a flag from it, so each child's flag
// leaves the list of nodes that read the parent's.
fn free_children(c: &mut Criterion) {
    let mut group = c.benchmark_group("free_children");
    group.sample_size(10);
    for count in SCALES {
        let free = |(mut tree, parent, _): (UiTree, NodeId, Vec<NodeId>)| {
            tree.free(black_box(parent));
            tree
        };
        let (tree, parent, children) = toggles(count);
        tree.get_as::<Toggle>(parent).unwrap().enabled.set(false);
        assert!(
            children
                .iter()
                .all(|child| !tree.get_as::<Toggle>(*child).unwrap().enabled.get()),
            "a child didn't inherit the parent's flag"
        );
        assert!(free((tree, parent, children)).is_empty());
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(|| toggles(count), free, BatchSize::PerIteration);
        });
    }
    group.finish();
}

// A parent that gets a child in each tree on its own, as a template pass does, then a child
// through `link_both`, `count` times: each one-sided pair evens the two child lists, which the next
// `link_both` has to find equal.
fn link_templated_alternating(c: &mut Criterion) {
    let mut group = c.benchmark_group("link_templated_alternating");
    group.sample_size(10);
    for count in SCALES {
        let alternate = |(mut tree, parent, children): (UiTree, NodeId, Vec<NodeId>)| {
            for &[one_sided, both] in children.as_chunks::<2>().0 {
                tree.add_child(TreeKind::Logical, parent, one_sided);
                tree.add_child(TreeKind::Visual, parent, one_sided);
                tree.link_both(parent, None, black_box(both)).unwrap();
            }
            (tree, parent)
        };
        let (tree, parent) = alternate(unlinked_parts(2 * count));
        assert_eq!(tree.children(TreeKind::Logical, parent).count(), 2 * count);
        assert!(
            tree.children(TreeKind::Logical, parent)
                .eq(tree.children(TreeKind::Visual, parent)),
            "the two child lists differ"
        );
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(
                || unlinked_parts(2 * count),
                alternate,
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// A tree with one toggle and no attached values.
fn single() -> (UiTree, NodeId) {
    let mut tree = UiTree::new();
    let node = toggle(&mut tree);
    (tree, node)
}

/// A chain of `depth + 1` toggles, each the logical child of the one before it, root first.
fn chain(tree: &mut UiTree, depth: usize) -> Vec<NodeId> {
    let mut nodes = vec![toggle(tree)];
    for index in 0..depth {
        let child = toggle(tree);
        tree.add_child(TreeKind::Logical, nodes[index], child);
        nodes.push(child);
    }
    nodes
}

/// Two toggles, the second holding a row so the attached store is allocated. Returns the first.
fn with_row_store() -> (UiTree, NodeId) {
    let (mut tree, first) = single();
    let second = toggle(&mut tree);
    tree.attached_property(second, &ROW).set(1);
    (tree, first)
}

// Create the row property on a fresh node with the attached store already allocated.
fn first_write(c: &mut Criterion) {
    let create = |(mut tree, node): (UiTree, NodeId)| {
        let row = tree.attached_property(node, &ROW);
        (tree, row)
    };
    let (tree, node) = with_row_store();
    assert!(
        tree.property(node, ROW.key()).is_none(),
        "the first node already holds a row"
    );
    let (tree, _) = create((tree, node));
    assert!(
        tree.property(node, ROW.key()).is_some(),
        "the first write left the node without a row"
    );
    c.bench_function("attached/first_write", |b| {
        b.iter_batched(with_row_store, create, BatchSize::SmallInput);
    });
}

// Each write changes the row while the node stays dirty for layout.
fn write(c: &mut Criterion) {
    let (mut tree, node) = single();
    let mut value = 2;
    let mut write = |tree: &mut UiTree| {
        value = 3 - value;
        tree.attached_property(node, &ROW).set(value);
    };
    for expected in [1, 2] {
        write(&mut tree);
        assert_eq!(tree.attached(node, &ROW), expected);
    }
    c.bench_function("attached/write", |b| b.iter(|| write(&mut tree)));
}

// Read a row the node holds.
fn read_own(c: &mut Criterion) {
    let (mut tree, node) = single();
    tree.attached_property(node, &ROW).set(3);
    assert_eq!(tree.attached(node, &ROW), 3);
    assert_eq!(ROW.default_value(), 0);
    c.bench_function("attached/read_own", |b| {
        b.iter(|| black_box(tree.attached(black_box(node), &ROW)));
    });
}

// Read a size inherited from the root at each depth.
fn read_inherited(c: &mut Criterion) {
    let mut group = c.benchmark_group("attached/read_inherited");
    for depth in [1, 8, 32] {
        let mut tree = UiTree::new();
        let nodes = chain(&mut tree, depth);
        let leaf = nodes[depth];
        tree.attached_property(nodes[0], &SIZE).set(20);
        assert_eq!(tree.attached(leaf, &SIZE), 20);
        assert_ne!(SIZE.default_value(), 20);
        assert!(
            nodes[1..]
                .iter()
                .all(|node| tree.property(*node, SIZE.key()).is_none()),
            "a node below the root holds the size"
        );
        assert_eq!(
            std::iter::successors(Some(leaf), |n| tree.parent(TreeKind::Logical, *n)).count(),
            depth + 1
        );
        group.bench_function(BenchmarkId::from_parameter(depth), |b| {
            b.iter(|| black_box(tree.attached(black_box(leaf), &SIZE)));
        });
    }
    group.finish();
}

// Read a default with and without a walk up the logical tree.
fn read_default(c: &mut Criterion) {
    let mut group = c.benchmark_group("attached/read_default");
    let mut tree = UiTree::new();
    let nodes = chain(&mut tree, 32);
    let leaf = *nodes.last().expect("a leaf");
    for (name, key) in [("not_inheriting", &ROW), ("inheriting", &SIZE)] {
        assert_eq!(tree.attached(leaf, key), key.default_value());
        assert!(
            nodes
                .iter()
                .all(|node| tree.property(*node, key.key()).is_none()),
            "a node holds the value for the {name} default"
        );
        group.bench_function(name, |b| {
            b.iter(|| black_box(tree.attached(black_box(leaf), key)));
        });
    }
    group.finish();
}

criterion_group!(
    tree,
    root_write,
    stage_queues,
    alloc_templated,
    build_owned,
    alloc_owned,
    free_owner,
    build_tree,
    template_root,
    handle,
    typed,
    visit_properties,
    free_subtree,
    free_subtree_adopted,
    free_owner_adopted,
    free_later_built,
    free_instance_node,
    adopt_chain,
    add_handler,
    handlers,
    free_with_handlers,
    link,
    visual_log,
    link_both_children,
    free_children,
    link_templated_alternating,
    first_write,
    write,
    read_own,
    read_inherited,
    read_default
);
criterion_main!(tree);
