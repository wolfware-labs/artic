//! The fields that receive an element's child elements.
//!
//! A type's content field that isn't a `Property` is a collection: when a UI language gives the
//! type child elements, each child is added to it, in order, through [`UiCollection`].

use crate::{TypeInfo, ValueError};
use artic_core::Object;
use artic_core::tree::{NodeId, UiTree};

/// A field that receives the child elements written inside an element, in order.
///
/// A panel's children are the usual example: `<StackPanel><A/><B/></StackPanel>` adds `A`, then
/// `B`. A collection may keep what it receives in the tree, as a panel's children are, or in its
/// field, as a brush keeps its gradient stops; `field` reaches the field inside the owner node.
///
/// A child may arrive with or without its own content linked. The tree below it may change after
/// the call. Read and change only the child itself, never its descendants.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't hold child elements",
    label = "a content field that isn't a `Property` is a collection of children",
    note = "to make this field a property, declare it as `Property<{Self}>`"
)]
pub trait UiCollection: Sized {
    /// Whether a compiled view must convert each value object into the collection's item type.
    /// Collections of nodes and collections of a concrete value use their items directly.
    const CONVERT_ITEMS: bool = false;

    /// The types of child the collection takes, or `None` for any. A UI language reports a child of
    /// another type where it's written. A collection of nodes rejects it with
    /// [`ValueError::UnexpectedChild`] before changing anything. A value collection takes the
    /// staged object and reports [`ValueError::WrongType`]. The function lets a type list itself,
    /// as an inline that holds inlines does.
    #[must_use]
    fn takes() -> Option<&'static [&'static TypeInfo]> {
        None
    }

    /// The type that text written directly inside the collection becomes, or `None` when the
    /// collection takes no text. A UI language wraps each piece of text in an element of that type,
    /// with its content property set to the text, as `Hello <Bold>world</Bold>` gives a `Run` and a
    /// `Bold`. The type's content must be a property, it must be creatable from markup (its `new`
    /// is set), and [`takes`](UiCollection::takes) must accept it; a UI language reports the text
    /// as one the collection can't take otherwise. Generated code names it at its crate's root, so
    /// the crate must export it there.
    #[must_use]
    fn text_wrapper() -> Option<&'static TypeInfo> {
        None
    }

    /// Adds `child` as content of `owner`. An implementation calls `field` first and returns
    /// [`ValueError::WrongNode`] when it gives `None`, before changing anything. A collection of
    /// values is the exception: a child it is given is a staged object, which it takes out of the
    /// tree on every outcome, so it refuses a wrong owner after that.
    ///
    /// Beyond the owner, [`takes`](UiCollection::takes) and the tree's own link checks, it refuses
    /// a child only when the field holds as many as it takes, as `Child` refuses a second one, or,
    /// for a collection of values, when the child's object isn't one it takes.
    /// `WithChildren::build` relies on this: it checks the rest before it allocates the node, so a
    /// refusal after that leaves part of a build in the tree, and it panics on one as a bug in the
    /// collection.
    ///
    /// # Errors
    ///
    /// When `owner` isn't the field's owner type, the tree refuses the link, the field is full, or
    /// a collection of values refuses the child's object.
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError>;

    /// Adds `child` as content of `owner` after the checks that change nothing: a wrong owner is
    /// reported before a child of a type [`takes`](UiCollection::takes) doesn't list. What a
    /// derived `ContentInfo` calls. A collection of values goes straight to
    /// [`push_child`](UiCollection::push_child), which takes the staged child out first.
    ///
    /// # Errors
    ///
    /// As [`push_child`](UiCollection::push_child), and [`ValueError::UnexpectedChild`] for a child
    /// of a type `takes` doesn't list.
    fn add_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        field(tree, owner).ok_or(ValueError::WrongNode)?;
        check_child(Self::takes(), tree, child)?;
        Self::push_child(tree, owner, child, field)
    }

    /// Adds `children` in order. By default this calls [`add_child`](Self::add_child) until the
    /// first error. A shared slice checks every id first, then takes all the staged values and
    /// builds one new slice.
    ///
    /// # Errors
    ///
    /// As [`add_child`](Self::add_child). On error the caller must free any remaining staged
    /// values.
    fn add_children(
        tree: &mut UiTree,
        owner: NodeId,
        children: &[NodeId],
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        for &child in children {
            Self::add_child(tree, owner, child, field)?;
        }
        Ok(())
    }
}

/// Whether `object` is a `T`: what a derived [`TypeInfo::is`] calls.
#[must_use]
pub fn is_a<T: Object>(object: &dyn Object) -> bool {
    object.is::<T>()
}

/// Checks that `child` is of a type `takes` lists, when it lists any. A node that isn't in the
/// tree passes, for the link to report.
///
/// # Errors
///
/// [`ValueError::UnexpectedChild`], naming the types, when `child` is of none of them.
pub fn check_child(
    takes: Option<&[&TypeInfo]>,
    tree: &UiTree,
    child: NodeId,
) -> Result<(), ValueError> {
    match (takes, tree.get(child)) {
        (Some(takes), Some(object)) if !takes.iter().any(|info| (info.is)(object)) => {
            Err(ValueError::UnexpectedChild {
                expected: type_names(takes),
            })
        }
        _ => Ok(()),
    }
}

/// The names of `types` as a list in prose: "`Run`", "`Run` or `Bold`", "`Run`, `Bold` or
/// `Italic`".
#[must_use]
pub fn type_names(types: &[&TypeInfo]) -> String {
    let names: Vec<String> = types
        .iter()
        .map(|info| format!("`{}`", info.name))
        .collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use artic_core::property::PropertyVisitor;
    use pretty_assertions::assert_eq;

    /// A node with no properties, for the crate's tests that need any node.
    #[derive(Debug)]
    pub(crate) struct Leaf;

    impl Object for Leaf {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }

    /// A descriptor named `name` that recognizes nodes with `is`, kept for the whole test run.
    fn info(name: &'static str, is: fn(&dyn Object) -> bool) -> &'static TypeInfo {
        Box::leak(Box::new(TypeInfo::node(name, name, is)))
    }

    /// The descriptors of `Leaf` and of two types no node here has, `Other` and `Third`.
    fn infos() -> [&'static TypeInfo; 3] {
        [
            info("Leaf", is_a::<Leaf>),
            info("Other", |_| false),
            info("Third", |_| false),
        ]
    }

    // One name stands alone, two take "or", and more take commas before the "or".
    #[test]
    fn type_names_read_as_a_list() {
        let [leaf, other, third] = infos();
        assert_eq!(type_names(&[]), "");
        assert_eq!(type_names(&[leaf]), "`Leaf`");
        assert_eq!(type_names(&[leaf, other]), "`Leaf` or `Other`");
        assert_eq!(
            type_names(&[leaf, other, third]),
            "`Leaf`, `Other` or `Third`"
        );
    }

    // A child of a listed type passes, one of another type is refused with the list, and any child
    // passes a collection that lists none, as does a node not in the tree.
    #[test]
    fn check_child_follows_the_list() {
        let [leaf_info, other, third] = infos();
        let mut tree = UiTree::new();
        let leaf = tree.alloc(Box::new(Leaf));
        let stale = tree.alloc(Box::new(Leaf));
        tree.free(stale);

        assert_eq!(check_child(Some(&[leaf_info]), &tree, leaf), Ok(()));
        assert_eq!(
            check_child(Some(&[other, third]), &tree, leaf),
            Err(ValueError::UnexpectedChild {
                expected: "`Other` or `Third`".to_owned()
            })
        );
        assert_eq!(check_child(None, &tree, leaf), Ok(()));
        assert_eq!(check_child(Some(&[other]), &tree, stale), Ok(()));
    }
}
