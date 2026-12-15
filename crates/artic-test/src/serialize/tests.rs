use super::serialize_with;
use artic_core::Object;
use artic_core::property::{
    Affects, AttachedKey, Inheritance, Property, PropertyKey, PropertyVisitor, inherit,
};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_registry::{TypeInfo, is_a};
use pretty_assertions::assert_eq;

#[derive(Debug)]
struct TestNode<const N: usize>;

impl<const N: usize> Object for TestNode<N> {
    fn visit_properties(&self, _: &mut PropertyVisitor<'_>) {}
}

static A: TypeInfo = TypeInfo::node("A", "widgets::A", is_a::<TestNode<0>>);
static B: TypeInfo = TypeInfo::node("B", "widgets::B", is_a::<TestNode<1>>);
static C: TypeInfo = TypeInfo::node("C", "widgets::C", is_a::<TestNode<2>>);

// Headers follow logical child order and names sort at each node, independent of slot reuse.
#[test]
fn prints_headers_and_names_in_tree_order() {
    for churn in [0, 4] {
        let mut tree = UiTree::new();
        for _ in 0..churn {
            let unused = tree.alloc(Box::new(TestNode::<0>));
            tree.free(unused);
        }
        let root = tree.alloc(Box::new(TestNode::<0>));
        let left = tree.alloc(Box::new(TestNode::<1>));
        let right = tree.alloc(Box::new(TestNode::<2>));
        tree.link_both(root, None, left).unwrap();
        tree.link_both(root, None, right).unwrap();
        let stale = tree.alloc(Box::new(TestNode::<0>));
        tree.free(stale);
        let names = [
            ("z", left),
            ("same", right),
            ("y\n", stale),
            ("a", stale),
            ("same", left),
        ];
        assert_eq!(
            serialize_with(&[&A, &B, &C], &tree, root, names),
            concat!(
                "A widgets::A\n",
                "  B widgets::B #same #z\n",
                "  C widgets::C #same\n",
                "names outside the tree: a, y\\n\n",
            )
        );
    }
}

// Unclaimed types use question marks and overlapping entries sort regardless of link order.
#[test]
fn prints_unclaimed_and_ambiguous_types() {
    static OTHER: TypeInfo = TypeInfo::node("Z", "another::Z", is_a::<TestNode<0>>);
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(TestNode::<0>));
    assert_eq!(crate::serialize_tree(&tree, root, []), "? ?\n");
    for types in [[&A, &OTHER], [&OTHER, &A]] {
        assert_eq!(
            serialize_with(&types, &tree, root, []),
            "A|Z widgets::A|another::Z\n"
        );
    }
}

// Visual order includes links outside the subtree while each walked node has one header.
#[test]
fn prints_visual_order_and_separate_visual_children() {
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(TestNode::<0>));
    let left = tree.alloc(Box::new(TestNode::<1>));
    let right = tree.alloc(Box::new(TestNode::<1>));
    let visual = tree.alloc(Box::new(TestNode::<2>));
    let outside_parent = tree.alloc(Box::new(TestNode::<1>));
    let outside_child = tree.alloc(Box::new(TestNode::<2>));
    tree.add_child(TreeKind::Logical, outside_parent, root);
    tree.add_child(TreeKind::Logical, outside_parent, outside_child);
    tree.add_child(TreeKind::Logical, root, left);
    tree.add_child(TreeKind::Logical, root, right);
    assert_eq!(
        serialize_with(&[&A, &B], &tree, root, []),
        "A widgets::A\n  visual:\n  B widgets::B\n  B widgets::B\n"
    );
    tree.add_child(TreeKind::Visual, root, visual);
    tree.add_child(TreeKind::Visual, root, right);
    tree.add_child(TreeKind::Visual, root, outside_child);
    assert_eq!(
        serialize_with(&[&A, &B, &C], &tree, root, [("line\nbreak", left)]),
        concat!(
            "A widgets::A\n",
            "  visual: /A/~C[0], /A/B[1], outside\n",
            "  B widgets::B #line\\nbreak\n",
            "  B widgets::B\n",
            "  ~C widgets::C\n",
        )
    );
}

// A stale root cannot be serialized even when there are no names or children.
#[test]
#[should_panic(expected = "stale node")]
fn rejects_stale_root() {
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(TestNode::<0>));
    tree.free(root);
    let _ = crate::serialize_tree(&tree, root, []);
}

static ZOOM: AttachedKey<f32> =
    AttachedKey::new("Zoom", Affects::LAYOUT, Inheritance::Replace, || 1.0);
static TITLE: PropertyKey<String> = PropertyKey::new("Title", Affects::LAYOUT, Inheritance::None);
static ROW: AttachedKey<i32> = AttachedKey::new("Row", Affects::LAYOUT, Inheritance::None, || 0);

#[derive(Debug)]
struct Panel {
    zoom: Property<f32>,
    title: Property<String>,
}

impl Object for Panel {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.zoom);
        visitor.visit(&self.title);
    }
}

// Fields print above Default in declaration order, even when their values equal the default.
#[test]
fn prints_field_sources_and_sorts_attached_values() {
    for reverse in [false, true] {
        let mut tree = UiTree::new();
        let root = tree.alloc(Box::new(TestNode::<0>));
        let title = Property::new(&TITLE, String::new());
        let leaf = tree.alloc(Box::new(Panel {
            zoom: Property::new(ZOOM.key(), 1.0),
            title,
        }));
        tree.link_both(root, None, leaf).unwrap();
        let render = |tree: &UiTree| serialize_with(&[&A], tree, root, []);
        assert_eq!(render(&tree), "A widgets::A\n  ? ?\n");
        if reverse {
            tree.attached_property(root, &ROW).set(4);
            let _ = tree.attached_property(root, &ZOOM);
        } else {
            let _ = tree.attached_property(root, &ZOOM);
            tree.attached_property(root, &ROW).set(4);
        }
        title.set(String::new());
        assert_eq!(
            render(&tree),
            concat!(
                "A widgets::A\n",
                "  Row = 4 (Local, attached)\n",
                "  Zoom = 1.0 (Default, attached)\n",
                "  ? ?\n",
                "    Zoom = 1.0 (Inherited)\n",
                "    Title = \"\" (Local)\n",
            )
        );
        tree.attached_property(root, &ZOOM).set(2.5);
        assert!(render(&tree).contains("    Zoom = 2.5 (Inherited)\n"));
    }
}

#[derive(Debug)]
struct Toggle(Property<bool>);

impl Object for Toggle {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.0);
    }
}

// A combining field prints the combined value only when the node supplies a level of its own.
#[test]
fn prints_combining_fields_with_their_own_source() {
    static ENABLED: PropertyKey<bool> = PropertyKey::new(
        "Enabled",
        Affects::RENDER,
        Inheritance::Combine(inherit::and),
    );
    let mut tree = UiTree::new();
    let parent = Property::new(&ENABLED, true);
    let child = Property::new(&ENABLED, true);
    let root = tree.alloc(Box::new(Toggle(parent)));
    let leaf = tree.alloc(Box::new(Toggle(child)));
    tree.link_both(root, None, leaf).unwrap();
    parent.set(false);
    assert_eq!(
        serialize_with(&[], &tree, root, []),
        "? ?\n  Enabled = false (Local)\n  ? ?\n"
    );
    child.set(true);
    assert_eq!(
        serialize_with(&[], &tree, root, []),
        "? ?\n  Enabled = false (Local)\n  ? ?\n    Enabled = false (Local)\n"
    );
}

static TARGET: PropertyKey<NodeId> = PropertyKey::new("Target", Affects::LAYOUT, Inheritance::None);
static OPTIONAL: PropertyKey<Option<NodeId>> =
    PropertyKey::new("Optional", Affects::LAYOUT, Inheritance::None);

#[derive(Debug)]
struct Reference {
    target: Property<NodeId>,
    optional: Property<Option<NodeId>>,
}

impl Object for Reference {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.target);
        visitor.visit(&self.optional);
    }
}

// Node references distinguish paths inside the subtree, outside targets, and absent values.
#[test]
fn prints_node_references_by_label() {
    let mut tree = UiTree::new();
    let outside = tree.alloc(Box::new(TestNode::<0>));
    let target = Property::new(&TARGET, outside);
    let optional = Property::new(&OPTIONAL, None);
    let root = tree.alloc(Box::new(Reference { target, optional }));
    let visual = tree.alloc(Box::new(TestNode::<2>));
    tree.add_child(TreeKind::Visual, root, visual);
    let grandchild = tree.alloc(Box::new(TestNode::<1>));
    tree.link_both(visual, None, grandchild).unwrap();
    for (node, expected) in [
        (root, "/?"),
        (visual, "/?/~C[0]"),
        (grandchild, "/?/~C[0]/B[0]"),
        (outside, "outside"),
    ] {
        target.set(node);
        optional.set(Some(node));
        let text = serialize_with(&[&B, &C], &tree, root, []);
        assert_eq!(
            text,
            format!(
                concat!(
                    "? ?\n",
                    "  Target = {0} (Local)\n",
                    "  Optional = Some({0}) (Local)\n",
                    "  visual: /?/~C[0]\n",
                    "  ~C widgets::C\n",
                    "    B widgets::B\n"
                ),
                expected
            )
        );
    }
    optional.set(None);
    assert!(serialize_with(&[&C], &tree, root, []).contains("  Optional = None (Local)\n"));
}
