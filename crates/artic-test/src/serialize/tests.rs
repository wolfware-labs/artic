use super::serialize_with;
use artic_core::Object;
use artic_core::property::PropertyVisitor;
use artic_core::tree::{TreeKind, UiTree};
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
            "A|Z another::Z|widgets::A\n"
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
