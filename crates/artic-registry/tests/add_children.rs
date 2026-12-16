use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_macros::UiType;
use artic_registry::{ContentInfo, UiCollection, UiType, ValueError};
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    static CLONES: Cell<usize> = const { Cell::new(0) };
}

#[derive(Debug, Default, PartialEq, UiType)]
#[ui(value)]
struct Item {
    #[ui]
    number: usize,
}

impl Clone for Item {
    fn clone(&self) -> Self {
        CLONES.set(CLONES.get() + 1);
        Item {
            number: self.number,
        }
    }
}

#[derive(Debug, Clone, Default, UiType)]
#[ui(value)]
struct Shared {
    #[ui(content)]
    items: Arc<[Item]>,
}

#[derive(Debug, Clone, Default, UiType)]
#[ui(value)]
struct Owned {
    #[ui(content)]
    items: Vec<Item>,
}

/// Stages one item per number, in written order.
fn stage(tree: &mut UiTree, numbers: impl Iterator<Item = usize>) -> Vec<NodeId> {
    numbers
        .map(|number| tree.alloc(Box::new(Item { number })))
        .collect()
}

/// Fills a collection through its registered operation.
fn fill<T: UiType>(
    tree: &mut UiTree,
    owner: NodeId,
    children: &[NodeId],
) -> Result<(), ValueError> {
    let Some(ContentInfo::Collection { add_children, .. }) = T::TYPE_INFO.content else {
        panic!("expected a collection");
    };
    add_children(tree, owner, children)
}

// The existing values may be copied once. No staged item needs a clone.
#[test]
fn shared_slice_appends_a_thousand_staged_items_in_order() {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Shared {
        items: [Item { number: 0 }, Item { number: 1 }].into(),
    }));
    let children = stage(&mut tree, 2..1002);
    CLONES.set(0);

    fill::<Shared>(&mut tree, owner, &children).unwrap();

    assert!(CLONES.get() <= 2);
    assert_eq!(tree.len(), 1);
    let items = &tree.get_as::<Shared>(owner).unwrap().items;
    assert!(items.iter().map(|item| item.number).eq(0..1002));
}

// The default operation adds one child at a time in the same order.
#[test]
fn vector_uses_the_default_batch_operation() {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Owned::default()));
    let children = stage(&mut tree, 0..1000);

    fill::<Owned>(&mut tree, owner, &children).unwrap();

    assert_eq!(tree.len(), 1);
    let items = &tree.get_as::<Owned>(owner).unwrap().items;
    assert!(items.iter().map(|item| item.number).eq(0..1000));
}

// A linked or repeated id refuses the entire batch before the first item leaves the tree.
#[test]
fn shared_slice_needs_distinct_staged_items() {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Shared::default()));
    let children = stage(&mut tree, 0..2);
    tree.add_child(TreeKind::Visual, owner, children[1]);

    for batch in [&children[..], &[children[0], children[0]]] {
        assert_eq!(
            fill::<Shared>(&mut tree, owner, batch),
            Err(ValueError::NotStaged(batch[1]))
        );
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.parent(TreeKind::Visual, children[1]), Some(owner));
        assert!(tree.get_as::<Shared>(owner).unwrap().items.is_empty());
    }
}

// A failed conversion drains the remaining staged values without changing the slice.
#[test]
fn shared_slice_takes_every_staged_item_on_error() {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Shared::default()));
    let mut children = stage(&mut tree, 0..2);
    children.insert(1, tree.alloc(Box::new(Owned::default())));

    assert!(matches!(
        fill::<Shared>(&mut tree, owner, &children),
        Err(ValueError::WrongType {
            expected: "Item",
            ..
        })
    ));
    assert_eq!(tree.len(), 1);
    assert!(tree.get_as::<Shared>(owner).unwrap().items.is_empty());
}

// A wrong owner leaves no staged values behind either.
#[test]
fn shared_slice_takes_every_staged_item_on_a_wrong_owner() {
    let mut tree = UiTree::new();
    let owner = tree.alloc(Box::new(Owned::default()));
    let children = stage(&mut tree, 0..2);

    assert_eq!(
        fill::<Shared>(&mut tree, owner, &children),
        Err(ValueError::WrongNode)
    );
    assert_eq!(tree.len(), 1);
}

// The checker can reject a wrong item before either collection tries to take it.
#[test]
fn value_collections_list_their_item_type() {
    for takes in [Vec::<Item>::takes(), Arc::<[Item]>::takes()] {
        let Some([item]) = takes else {
            panic!("expected one type of item");
        };
        assert!(std::ptr::eq(*item, Item::TYPE_INFO));
    }
}

// An empty batch leaves the original shared slice in place.
#[test]
fn empty_batch_keeps_the_existing_slice() {
    let mut tree = UiTree::new();
    let items: Arc<[Item]> = [Item { number: 1 }].into();
    let owner = tree.alloc(Box::new(Shared {
        items: Arc::clone(&items),
    }));

    fill::<Shared>(&mut tree, owner, &[]).unwrap();

    assert!(Arc::ptr_eq(
        &items,
        &tree.get_as::<Shared>(owner).unwrap().items
    ));
}
