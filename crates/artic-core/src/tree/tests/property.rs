use crate::Object;
use crate::property::{
    Affects, AttachedKey, Inheritance, Precedence, Property, PropertyKey, PropertyVisitor,
};
use crate::tree::UiTree;
use pretty_assertions::assert_eq;

static WIDTH: PropertyKey<f32> = PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
static HEIGHT: PropertyKey<f32> = PropertyKey::new("Height", Affects::LAYOUT, Inheritance::None);
static ROW: AttachedKey<usize> = AttachedKey::new("Row", Affects::LAYOUT, Inheritance::None, || 0);

#[derive(Debug)]
struct Panel {
    width: Property<f32>,
}

impl Object for Panel {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.width);
    }
}

/// A different type holding the same key, as two types holding one property group do.
#[derive(Debug)]
struct Canvas {
    width: Property<f32>,
}

impl Object for Canvas {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.width);
    }
}

// A field is found by its key and written through the handle the lookup returns.
#[test]
fn finds_a_field_by_its_key() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(Panel {
        width: Property::new(&WIDTH, 0.0),
    }));

    tree.property(panel, &WIDTH)
        .expect("the field's key")
        .set_at(Precedence::StyleSetter, 80.0);

    assert_eq!(
        tree.get_as::<Panel>(panel).map(|panel| panel.width.get()),
        Some(80.0)
    );
}

// One key reaches its property on any type that holds it, without knowing the type.
#[test]
fn one_key_reaches_every_type_that_holds_it() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(Panel {
        width: Property::new(&WIDTH, 0.0),
    }));
    let canvas = tree.alloc(Box::new(Canvas {
        width: Property::new(&WIDTH, 0.0),
    }));

    for (node, width) in [(panel, 10.0), (canvas, 20.0)] {
        tree.property(node, &WIDTH)
            .expect("the field's key")
            .set(width);
    }

    assert_eq!(
        tree.get_as::<Panel>(panel).map(|panel| panel.width.get()),
        Some(10.0)
    );
    assert_eq!(
        tree.get_as::<Canvas>(canvas)
            .map(|canvas| canvas.width.get()),
        Some(20.0)
    );
}

// A key the node holds as neither a field nor an attached value finds nothing, and stores nothing.
#[test]
fn a_key_the_node_lacks_finds_nothing() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(Panel {
        width: Property::new(&WIDTH, 0.0),
    }));

    assert!(tree.property(panel, &HEIGHT).is_none());
    assert!(tree.property(panel, ROW.key()).is_none());
    assert_eq!(tree.attached_values.count(panel), 0);
}

// An attached value the node holds is found by its key too, as the same property.
#[test]
fn finds_an_attached_value_by_its_key() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(Panel {
        width: Property::new(&WIDTH, 0.0),
    }));
    tree.attached_property(panel, &ROW).set(2);

    tree.property(panel, ROW.key())
        .expect("the attached value")
        .set(5);

    assert_eq!(tree.attached(panel, &ROW), 5);
}

// A stale node is a caller's error, as for every other lookup by node.
#[test]
#[should_panic(expected = "is not in the arena")]
fn a_stale_node_panics() {
    let mut tree = UiTree::new();
    let panel = tree.alloc(Box::new(Panel {
        width: Property::new(&WIDTH, 0.0),
    }));
    tree.free(panel);

    let _ = tree.property(panel, &WIDTH);
}

static SIZE: AttachedKey<f32> =
    AttachedKey::new("Size", Affects::LAYOUT, Inheritance::Replace, || 12.0);

#[derive(Debug)]
struct SizedPanel {
    width: Property<f32>,
    height: Property<f32>,
    size: Property<f32>,
}

impl Object for SizedPanel {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.width);
        visitor.visit(&self.height);
        visitor.visit(&self.size);
    }
}

fn sized_panel(tree: &mut UiTree) -> crate::tree::NodeId {
    tree.alloc(Box::new(SizedPanel {
        width: Property::new(&WIDTH, 0.0),
        height: Property::new(&HEIGHT, 5.0),
        size: Property::new(SIZE.key(), 12.0),
    }))
}

// Fields keep their order, followed by attached values, and each view exposes its effective value.
#[test]
fn visit_properties_lists_fields_then_attached_values() {
    let mut tree = UiTree::new();
    let [parent] = super::nodes(&mut tree);
    let child = sized_panel(&mut tree);
    tree.add_child(crate::tree::TreeKind::Logical, parent, child);
    tree.attached_property(parent, &SIZE).set(16.0);
    tree.property(child, &WIDTH).unwrap().set(40.0);
    tree.attached_property(child, &ROW).set(3);

    let mut seen = Vec::new();
    tree.visit_properties(child, |view| {
        assert_eq!(view.value::<bool>(), None);
        view.with_value(|value| {
            seen.push((
                view.name(),
                view.source(),
                view.is_attached(),
                format!("{value:?}"),
                view.value::<f32>(),
            ));
        });
    });
    assert_eq!(
        seen,
        [
            ("Width", Precedence::Local, false, "40.0".into(), Some(40.0)),
            (
                "Height",
                Precedence::Default,
                false,
                "5.0".into(),
                Some(5.0)
            ),
            (
                "Size",
                Precedence::Inherited,
                false,
                "16.0".into(),
                Some(16.0)
            ),
            ("Row", Precedence::Local, true, "3".into(), None),
        ]
    );
}

// Inspecting an inherited value leaves the effect unsubscribed all the way to its source.
#[test]
fn visit_properties_reads_the_whole_chain_untracked() {
    use crate::reactive::{Scope, effect, flush_effects};
    use std::{cell::Cell, rc::Rc};

    let mut tree = UiTree::new();
    let [root, middle] = super::nodes(&mut tree);
    let leaf = sized_panel(&mut tree);
    tree.add_child(crate::tree::TreeKind::Logical, root, middle);
    tree.add_child(crate::tree::TreeKind::Logical, middle, leaf);
    let size = tree.attached_property(root, &SIZE);
    let _ = tree.attached_property(middle, &SIZE);
    let leaf_size = tree.property(leaf, SIZE.key()).expect("the leaf's Size");
    let source = Rc::new(Cell::new(None));
    let seen_source = Rc::clone(&source);
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    let scope = Scope::new_root();
    scope.run(|| {
        effect(move || {
            tree.visit_properties(leaf, |view| {
                if view.name() == "Size" {
                    seen_source.set(Some(view.source()));
                    assert!(view.value::<f32>().is_some());
                    view.with_value(|value| {
                        let _ = format!("{value:?}");
                    });
                    count.set(count.get() + 1);
                }
            });
        })
    });
    flush_effects();
    size.set(20.0);
    flush_effects();
    leaf_size.set(30.0);
    flush_effects();
    scope.dispose();
    assert_eq!(runs.get(), 1);
    assert_eq!(source.get(), Some(Precedence::Inherited));
}

// Listing the properties of a freed node rejects its stale id.
#[test]
#[should_panic(expected = "is not in the arena")]
fn visit_properties_rejects_a_stale_node() {
    let mut tree = UiTree::new();
    let [node] = super::nodes(&mut tree);
    tree.free(node);
    tree.visit_properties(node, |_| {});
}
