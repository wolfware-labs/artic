use artic_controls::{Border, StackPanel, TextBlock, TextElement, TextFormatMethods};
use artic_core::tree::{NodeId, UiTree};
use artic_element::LayoutMethods;
use artic_layout::geometry::Thickness;
use artic_test::serialize_tree;
use pretty_assertions::assert_eq;

fn build_card(tree: &mut UiTree) -> (NodeId, [(&'static str, NodeId); 2]) {
    let title = TextBlock::new().text("Welcome").font_size(18.0).build(tree);
    let body = TextBlock::new().text("Hello").build(tree);
    let list = StackPanel::new()
        .spacing(6.0)
        .children([title, body])
        .build(tree);
    TextElement::set_font_size(tree, list, 20.0);
    let root = Border::new()
        .padding(Thickness::uniform(8.0))
        .margin(Thickness::uniform(4.0))
        .child(list)
        .build(tree);
    (root.id(), [("list", list.id()), ("title", title.id())])
}

fn card(tree: &mut UiTree) -> String {
    let (root, names) = build_card(tree);
    serialize_tree(tree, root, names)
}

// A real control tree prints local fields, the attached font size and the body that inherits it.
#[test]
fn serialized_control_tree() {
    insta::assert_snapshot!(card(&mut UiTree::new()));
}

// Reading the same control tree twice preserves its serialized text.
#[test]
fn serializing_the_same_control_tree_twice_matches() {
    let mut tree = UiTree::new();
    let (root, names) = build_card(&mut tree);
    let first = serialize_tree(&tree, root, names);
    assert_eq!(serialize_tree(&tree, root, names), first);
}

// Allocating and freeing unrelated controls cannot change the tree's text.
#[test]
fn serialized_controls_do_not_expose_arena_ids() {
    let expected = card(&mut UiTree::new());
    let mut tree = UiTree::new();
    let unrelated = [(); 4].map(|_| Border::new().build(&mut tree));
    for node in unrelated {
        tree.free(node.id());
    }
    let text = card(&mut tree);
    assert_eq!(text, expected);
    assert!(!text.contains("NodeId"));
}
