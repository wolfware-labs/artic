use crate::Object;
use crate::property::PropertyVisitor;
use crate::tree::{Handle, NodeId, UiTree};
use pretty_assertions::assert_eq;
use static_assertions::{assert_eq_size, assert_impl_all};
use std::any::TypeId;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, PartialEq, Eq)]
struct Label(&'static str);

impl Object for Label {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

assert_eq_size!(Handle<Label>, NodeId);
assert_impl_all!(Handle<Label>: Copy, Eq, std::hash::Hash, std::fmt::Debug, Send, Sync);

// A handle from `alloc_typed` reads and writes its node as its own type.
#[test]
fn handle_reads_and_writes_its_node() {
    let mut tree = UiTree::new();

    let label = tree.alloc_typed(Label("hi"));
    label.get_mut(&mut tree).0 = "bye";

    assert_eq!(label.get(&tree), &Label("bye"));
    assert_eq!(tree.get_as::<Label>(label.id()), Some(&Label("bye")));
}

// A handle converts to the id of the node it names.
#[test]
fn handle_converts_to_its_id() {
    let mut tree = UiTree::new();

    let label = tree.alloc_typed(Label("hi"));
    let id: NodeId = label.into();

    assert_eq!(id, label.id());
}

/// The slot part of an id's debug text, which a reused slot shares with the id it replaced.
fn slot(id: NodeId) -> String {
    let text = format!("{id:?}");
    text.split("generation")
        .next()
        .expect("split yields one part")
        .to_owned()
}

// After its node is freed, a handle finds nothing, even once its slot holds another node of the
// same type.
#[test]
fn handle_to_a_freed_node_is_none() {
    let mut tree = UiTree::new();
    let label = tree.alloc_typed(Label("old"));

    tree.free(label.id());
    let reused = tree.alloc_typed(Label("new"));

    assert_eq!(slot(reused.id()), slot(label.id()));
    assert_eq!(label.try_get(&tree), None);
}

// Reading through a handle whose node was freed is a bug, and panics.
#[test]
#[should_panic(expected = "freed")]
fn get_on_a_freed_node_panics() {
    let mut tree = UiTree::new();
    let label = tree.alloc_typed(Label("old"));
    tree.free(label.id());

    let _ = label.get(&tree);
}

// Handles compare by the node they name.
#[test]
fn handles_compare_by_node() {
    let mut tree = UiTree::new();

    let first = tree.alloc_typed(Label("a"));
    let second = tree.alloc_typed(Label("a"));
    let copy = first;

    assert_eq!(first, copy);
    assert!(first != second);
}

// A handle hashes as the id of its node does, so its hash agrees with its equality.
#[test]
fn handle_hashes_as_its_node_id() {
    let mut tree = UiTree::new();
    let label = tree.alloc_typed(Label("a"));
    fn hash(value: impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    assert_eq!(hash(label), hash(label.id()));
}

// Writing through a handle whose node was freed is a bug, and panics.
#[test]
#[should_panic(expected = "freed")]
fn get_mut_on_a_freed_node_panics() {
    let mut tree = UiTree::new();
    let label = tree.alloc_typed(Label("old"));
    tree.free(label.id());

    let _ = label.get_mut(&mut tree);
}

#[derive(Debug)]
struct Button;

impl Object for Button {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

// The tree hands out a handle to a live node of the asked type.
#[test]
fn tree_hands_out_a_handle_to_a_node_of_its_type() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label("hi")));

    let label = tree.handle::<Label>(id).expect("a live label");

    assert_eq!(label.id(), id);
    assert_eq!(label.get(&tree), &Label("hi"));
}

// The tree hands out no handle when the node is of another type.
#[test]
fn tree_hands_out_no_handle_for_another_type() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label("hi")));

    assert_eq!(tree.handle::<Button>(id), None);
}

// The tree hands out no handle for a freed node.
#[test]
fn tree_hands_out_no_handle_for_a_freed_node() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label("hi")));
    tree.free(id);

    assert_eq!(tree.handle::<Label>(id), None);
}

// A typed node hands out a handle only for the type the tree found.
#[test]
fn a_typed_node_hands_a_handle_only_of_its_type() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label("hi")));

    let node = tree.typed(id).expect("a live node");

    assert_eq!(node.id(), id);
    assert_eq!(node.type_id(), TypeId::of::<Label>());
    let label = node.handle::<Label>().expect("a label");
    assert_eq!(label.id(), id);
    assert_eq!(label.get(&tree), &Label("hi"));
    assert_eq!(node.handle::<Button>(), None);
}

// A freed node has no type to look up.
#[test]
fn a_freed_node_is_not_typed() {
    let mut tree = UiTree::new();
    let id = tree.alloc(Box::new(Label("hi")));
    tree.free(id);

    assert_eq!(tree.typed(id), None);
}
