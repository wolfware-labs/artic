// Loading a view of a hand-built language into a tree: the nodes and values it builds, the
// diagnostics it reports, and the tree it leaves when it fails.

use artic_core::property::{Precedence, Property};
use artic_core::reactive::{LiveCounts, live_counts};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_diagnostics::{Diagnostics, Severity, SourceId, SourceMap};
use artic_macros::{UiProperties, UiType};
use artic_registry::__private::StaticValue;
use artic_registry::{
    PropertyInfo, Registry, StaticInfo, TypeInfo, TypeKind, UiCollection, UiType as _, ValueError,
    ViewError, is_a,
};
use artic_view::Language;
use artic_view::document::{Content, Document, Member};
use artic_view::testing::{
    Built, Faulty, Silent, Ticket, Unreadable, at, attached, children, code_type, content, element,
    name, null, property, property_elements, reported, static_item, text, unknown,
};
use artic_view_loader::{Checked, LoadedView, UnknownCodeType, check, load};
use pretty_assertions::assert_eq;
use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

/// Links `child` under `owner` in both trees, as a panel's children are, once `field` finds the
/// collection on `owner`.
fn link<C>(
    tree: &mut UiTree,
    owner: NodeId,
    child: NodeId,
    field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut C>,
) -> Result<(), ValueError> {
    field(tree, owner).ok_or(ValueError::WrongNode)?;
    tree.link_both(owner, None, child)
        .map_err(ValueError::InvalidChild)
}

/// Children linked in both trees.
#[derive(Debug, Default)]
struct Children;

impl UiCollection for Children {
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        link(tree, owner, child, field)
    }
}

/// Children linked in both trees, with text written as `Label`s.
#[derive(Debug, Default)]
struct Words {
    /// Whether a child already had descendants when this collection received it.
    received_subtree: bool,
}

impl UiCollection for Words {
    fn text_wrapper() -> Option<&'static TypeInfo> {
        Some(Label::TYPE_INFO)
    }

    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        let has_children = tree.children(TreeKind::Logical, child).next().is_some();
        link(tree, owner, child, field)?;
        field(tree, owner)
            .expect("link checked the owner")
            .received_subtree |= has_children;
        Ok(())
    }
}

/// One child, linked in both trees; a second one is refused.
#[derive(Debug, Default)]
struct Child;

impl UiCollection for Child {
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        if tree.children(TreeKind::Logical, owner).next().is_some() {
            return Err(ValueError::OneChildOnly);
        }
        link(tree, owner, child, field)
    }
}

/// Refuses every child, against `UiCollection::push_child`'s contract.
#[derive(Debug, Default)]
struct Jammed;

impl UiCollection for Jammed {
    fn push_child(
        _tree: &mut UiTree,
        _owner: NodeId,
        _child: NodeId,
        _field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        Err(ValueError::OneChildOnly)
    }
}

/// Takes any number of children, and owns `Stack.Row`, set on its children.
#[derive(Debug, UiType)]
#[ui(attached(name = "Row", ty = usize, target = children))]
struct Stack {
    #[ui]
    width: Property<f32>,
    #[ui(content)]
    items: Children,
}

/// Owns `Slot.Order`, set on any element.
#[derive(Debug, UiType)]
#[ui(attached(name = "Order", ty = usize, target = any))]
struct Slot;

/// Takes one child.
#[derive(Debug, UiType)]
struct Holder {
    #[ui(content)]
    child: Child,
}

/// Its content sets `Text`.
#[derive(Debug, UiType)]
struct Label {
    #[ui(content)]
    text: Property<String>,
    #[ui]
    size: Property<f32>,
    #[ui]
    ticket: Property<Ticket>,
}

/// Takes any number of children, and text as `Label`s.
#[derive(Debug, UiType)]
#[ui(attached(name = "Tag", ty = Mark, target = any))]
struct Paragraph {
    #[ui]
    mark: Property<Mark>,
    #[ui(content)]
    words: Words,
}

thread_local! {
    static SET_ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records when a local or attached value goes through its setter.
#[derive(Debug, Clone, Default, PartialEq)]
struct Mark(String);

impl std::str::FromStr for Mark {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        SET_ORDER.with_borrow_mut(|order| order.push(text.to_owned()));
        Ok(Self(text.to_owned()))
    }
}

impl artic_core::ToRust for Mark {
    fn to_rust(&self, out: &mut artic_core::RustExpr) {
        out.call(env!("CARGO_CRATE_NAME"), "Mark", &[&self.0]);
    }
}

artic_core::text_value!(Mark);

/// Its property holds an element, which text can't set.
#[derive(Debug, UiType)]
struct Frame {
    #[ui]
    target: Property<Option<NodeId>>,
}

/// Its collection refuses every child it's given.
#[derive(Debug, UiType)]
struct Jam {
    #[ui(content)]
    items: Jammed,
}

/// Properties a view's root and its code type share, as a code type flattens its root's groups.
#[derive(Debug, UiProperties)]
struct Spacing {
    #[ui]
    gap: Property<f32>,
    #[ui]
    marks: Property<Marks>,
}

/// The root a code type was compiled with: it takes one child.
#[derive(Debug, UiType)]
#[ui(code_type_root)]
struct Card {
    #[ui(flatten)]
    spacing: Spacing,
    #[ui(content)]
    child: Child,
}

/// Another root a code type can take the place of: it takes any number of children.
#[derive(Debug, UiType)]
#[ui(code_type_root)]
struct Page {
    #[ui(flatten)]
    spacing: Spacing,
    #[ui(content)]
    items: Children,
}

thread_local! {
    static FROM_NODES_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// What a back end writes for the login view: the nodes its names find.
mod login_view {
    use super::Label;
    use artic_core::tree::{Handle, NodeId, UiTree};
    use artic_registry::ViewError;

    /// The login view's named nodes, one per field.
    #[derive(Debug, Clone, Copy)]
    pub struct View {
        pub title: Handle<Label>,
        pub r#type: Handle<Label>,
    }

    impl View {
        /// The view whose fields `lookup` finds in `tree` by raw field name, or every field it
        /// can't fill.
        pub fn from_nodes(
            tree: &UiTree,
            lookup: &dyn Fn(&str) -> Option<NodeId>,
        ) -> Result<View, Vec<ViewError>> {
            super::FROM_NODES_CALLS.update(|calls| calls + 1);
            match (label(tree, lookup, "title"), label(tree, lookup, "r#type")) {
                (Ok(title), Ok(r#type)) => Ok(View { title, r#type }),
                (title, r#type) => Err([title.err(), r#type.err()].into_iter().flatten().collect()),
            }
        }
    }

    /// The `Label` `lookup` finds for `field`, or why it found none.
    fn label(
        tree: &UiTree,
        lookup: &dyn Fn(&str) -> Option<NodeId>,
        field: &'static str,
    ) -> Result<Handle<Label>, ViewError> {
        let node = lookup(field).ok_or(ViewError::Missing { field })?;
        tree.handle::<Label>(node).ok_or(ViewError::WrongType {
            field,
            expected: "Label",
        })
    }
}

/// The code type of the login view, compiled with a `Card` root.
#[derive(Debug, UiType)]
#[ui(view = login_view)]
struct Login {
    #[ui(flatten)]
    spacing: Spacing,
    #[ui(required)]
    ui: login_view::View,
    #[ui(content)]
    child: Child,
}

/// A code type of the login view without content, written by hand.
#[derive(Debug, UiType)]
#[ui(view = login_view)]
struct Badge {
    #[ui(flatten)]
    spacing: Spacing,
    #[ui(required)]
    ui: login_view::View,
}

/// What a back end writes for a view that names no node.
mod bare_view {
    use artic_core::tree::{NodeId, UiTree};
    use artic_registry::ViewError;

    /// The named nodes of a view that names none.
    #[derive(Debug, Clone, Copy)]
    pub struct View;

    impl View {
        /// The view, which needs no node.
        pub fn from_nodes(
            _tree: &UiTree,
            _lookup: &dyn Fn(&str) -> Option<NodeId>,
        ) -> Result<View, Vec<ViewError>> {
            Ok(View)
        }
    }
}

/// A code type whose view names no node and which takes no content, as one compiled with a `Card`
/// root that holds nothing.
#[derive(Debug, UiType)]
#[ui(view = bare_view)]
struct Bare {
    #[ui(flatten)]
    spacing: Spacing,
    #[ui(required)]
    ui: bare_view::View,
}

static PLAIN_TEXT: [PropertyInfo; 1] = [PropertyInfo::new("Text", "text", "String")];

/// A `Label` whose `Text` has no access, as a registry without the `access` feature gives.
static PLAIN: TypeInfo = TypeInfo::node("Plain", "test_ui::Plain", is_a::<Label>)
    .with_new(|tree| tree.alloc(Box::new(Label::default())))
    .with_properties(&PLAIN_TEXT);

/// A descriptor the test registry does not include.
static MISSING: TypeInfo = TypeInfo::node("Missing", "app::views::Missing", is_a::<Login>);

/// Starts with non-null values for an ordinary property and an attached one.
#[derive(Debug, UiType)]
#[ui(attached(name = "Width", ty = Option<f32>, default = Some(8.0), target = any))]
struct Optional {
    #[ui(default = Some(1.0))]
    height: Property<Option<f32>>,
}

// Ordinary and attached properties read the item's value at local precedence.
#[test]
fn static_items_set_local_values() {
    static GET: fn() -> f32 = || 36.0;
    static ITEM: StaticInfo =
        StaticInfo::new("a::B", "f32", TypeId::of::<f32>).with_value(StaticValue::new(&GET));
    let mut tree = UiTree::new();
    let loaded = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Optional::TYPE_INFO,
            0,
            vec![
                static_item(file, None, "Height", 10, &ITEM),
                static_item(file, Some(Optional::TYPE_INFO), "Width", 20, &ITEM),
            ],
        ),
    })
    .expect("a matching item");

    let node = tree.get_as::<Optional>(loaded.root).expect("the root");
    assert_eq!(node.height.get(), Some(GET()));
    assert_eq!(node.height.effective_source(), Precedence::Local);
    assert_eq!(Optional::width(&tree, loaded.root), Some(GET()));
    assert_eq!(
        tree.attached_property(loaded.root, Optional::WIDTH)
            .effective_source(),
        Precedence::Local
    );
}

// A matching item with no getter reaches the setter and reports its refusal at the item.
#[test]
fn static_item_refused_by_the_setter_keeps_its_span_and_label() {
    static ITEM: StaticInfo = StaticInfo::new("a::B", "f32", TypeId::of::<f32>);
    let diagnostics = load_with(&mut UiTree::new(), |file| Document {
        root: element(
            file,
            Stack::TYPE_INFO,
            0,
            vec![static_item(file, None, "Width", 10, &ITEM)],
        ),
    })
    .expect_err("the setter requires a getter");
    let errors: Vec<_> = diagnostics.iter().collect();
    let [error] = &errors[..] else {
        panic!("expected one error: {diagnostics}")
    };
    assert_eq!((error.span.start, error.span.end), (11, 12));
    assert_eq!(
        error.message,
        ValueError::WrongType {
            expected: "f32",
            found: "a::B",
        }
        .to_string()
    );
    assert_eq!(error.label.as_deref(), Some("for `Width`"));
}

// A null replaces both ordinary and attached defaults with a local None.
#[test]
fn null_replaces_non_null_defaults_at_local_precedence() {
    assert_eq!(Optional::default().height.get(), Some(1.0));
    assert_eq!(Optional::WIDTH.default_value(), Some(8.0));
    let mut tree = UiTree::new();
    let loaded = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Optional::TYPE_INFO,
            0,
            vec![
                null(file, None, "Height", 10),
                null(file, Some(Optional::TYPE_INFO), "Width", 20),
            ],
        ),
    })
    .expect("nullable properties");

    let node = tree.get_as::<Optional>(loaded.root).expect("the root");
    assert_eq!(node.height.get(), None);
    assert_eq!(node.height.effective_source(), Precedence::Local);
    assert_eq!(Optional::width(&tree, loaded.root), None);
    assert_eq!(
        tree.attached_property(loaded.root, Optional::WIDTH)
            .effective_source(),
        Precedence::Local
    );
}

// A descriptor that advertises null but delegates to a nonoptional setter returns its refusal.
#[test]
fn a_null_refused_by_the_setter_keeps_its_span_and_label() {
    static WIDTH: [PropertyInfo; 1] = [PropertyInfo::new("Width", "width", "f32")
        .with_nullable()
        .with_access(
            Stack::TYPE_INFO.properties[0]
                .access
                .expect("Stack.Width access"),
        )];
    static MISDECLARED: TypeInfo =
        TypeInfo::node("Misdeclared", "test_ui::Misdeclared", is_a::<Stack>)
            .with_new(|tree| tree.alloc(Box::new(Stack::default())))
            .with_properties(&WIDTH);
    let diagnostics = load_with(&mut UiTree::new(), |file| Document {
        root: element(file, &MISDECLARED, 0, vec![null(file, None, "Width", 10)]),
    })
    .expect_err("the setter refuses null");
    let errors: Vec<_> = diagnostics.iter().collect();
    let [error] = &errors[..] else {
        panic!("expected one error: {diagnostics}")
    };
    assert_eq!((error.span.start, error.span.end), (11, 12));
    assert_eq!(
        error.message,
        ValueError::NotNullable { property: "Width" }.to_string()
    );
    assert_eq!(error.label.as_deref(), Some("for `Width`"));
    assert_eq!(
        error.help.as_deref(),
        Some("only a property whose type is an `Option` takes null")
    );
}

/// A value collection shared by a root and its code type.
#[derive(Debug, Default, Clone, PartialEq, UiType)]
#[ui(value)]
struct Marks {
    #[ui(content)]
    items: Vec<NumberedMark>,
}

/// One numbered item in a collection of marks.
#[derive(Debug, Default, Clone, PartialEq, UiType)]
#[ui(value)]
struct NumberedMark {
    #[ui]
    number: usize,
}

/// Two items with a written field on each.
fn two_marks(file: SourceId) -> Member {
    property_elements(
        file,
        "Marks",
        10,
        ["7", "2"]
            .into_iter()
            .enumerate()
            .map(|(i, number)| {
                let at = 20 + i * 10;
                element(
                    file,
                    NumberedMark::TYPE_INFO,
                    at,
                    vec![property(file, "Number", at + 2, number)],
                )
            })
            .collect(),
    )
}

/// The implicit collection kept its items in order at local precedence.
fn assert_marks(spacing: &Spacing) {
    assert_eq!(spacing.marks.effective_source(), Precedence::Local);
    assert_eq!(
        spacing.marks.get().items,
        [NumberedMark { number: 7 }, NumberedMark { number: 2 }]
    );
}

// The implicit collection and its items are taken out of the tree after the write.
#[test]
fn implicit_value_collection_sets_its_owner() {
    let mut tree = UiTree::new();
    let loaded = load_with(&mut tree, |file| Document {
        root: element(file, Card::TYPE_INFO, 0, vec![two_marks(file)]),
    })
    .unwrap();
    assert_eq!(tree.len(), 1);
    assert_marks(&tree.get_as::<Card>(loaded.root).unwrap().spacing);
}

// A kept root must receive its own staged value after the fresh root took the first one.
#[test]
fn rebuilding_a_root_restages_its_value_collection() {
    let mut tree = UiTree::new();
    let target = load_as(&mut tree, Login::TYPE_INFO, login).unwrap().root;
    let before = tree.len();
    let language = Built(|file| {
        let mut view = login(file);
        view.root.members.push(two_marks(file));
        view
    });

    build_into(&mut tree, target, Login::TYPE_INFO, &language).unwrap();

    assert_eq!(tree.len(), before);
    assert_marks(&tree.get_as::<Login>(target).unwrap().spacing);
}

// A bad value fails on the fresh root, before any child or property of the kept node changes.
#[test]
fn refused_value_collection_leaves_the_kept_root_unchanged() {
    let language = Built(|file| {
        let mut view = login_with(file, "12", "New", "3");
        let invalid = element(
            file,
            NumberedMark::TYPE_INFO,
            60,
            vec![property(file, "Number", 62, "bad")],
        );
        view.root
            .members
            .push(property_elements(file, "Marks", 10, vec![invalid]));
        view
    });
    let expected = "bad".parse::<usize>().unwrap_err().to_string();
    assert_eq!(refused_into_login(&language), [at(&expected, 63)]);
}

// A constructor returning the wrong object makes the vector refuse the middle item. The
// loader must free the untouched third item as well as its owner.
#[test]
fn refused_value_collection_frees_the_remaining_staged_items() {
    static BAD: TypeInfo = TypeInfo::node(
        "NumberedMark",
        NumberedMark::TYPE_INFO.rust_path,
        is_a::<Label>,
    )
    .with_kind(TypeKind::Value)
    .with_new(|tree| tree.alloc(Box::new(Label::default())));
    let mut tree = UiTree::new();
    let kept = tree.alloc(Box::new(Label::default()));
    let before = tree.len();

    let diagnostics = load_with(&mut tree, |file| {
        let items = vec![
            element(file, NumberedMark::TYPE_INFO, 20, vec![]),
            element(file, &BAD, 30, vec![]),
            element(file, NumberedMark::TYPE_INFO, 40, vec![]),
        ];
        Document {
            root: element(
                file,
                Card::TYPE_INFO,
                0,
                vec![property_elements(file, "Marks", 10, items)],
            ),
        }
    })
    .expect_err("the vector rejects the wrong object");

    assert!(
        diagnostics.to_string().contains("expected NumberedMark"),
        "{diagnostics}"
    );
    assert_eq!(tree.len(), before);
    assert!(tree.contains(kept));
}

// Without a setter, the loader reports the value and keeps no staged nodes.
#[test]
fn value_collection_without_access_is_reported() {
    static PLAIN: TypeInfo = TypeInfo::node("Frame", "test_ui::Frame", is_a::<Card>)
        .with_new(|tree| tree.alloc(Box::new(Card::default())))
        .with_properties(&[PropertyInfo::new("Marks", "marks", "Marks")
            .with_objects(<Marks as artic_registry::FromUiObject>::objects)]);
    let mut tree = UiTree::new();
    let diagnostics = load_with(&mut tree, |file| Document {
        root: element(file, &PLAIN, 0, vec![two_marks(file)]),
    })
    .unwrap_err();
    assert_eq!(
        reported(&diagnostics),
        [at("`Marks` can't be set at run time", 11)]
    );
    assert!(tree.is_empty());
}

// A setter that expects another value reports the mismatch and consumes its object.
#[test]
fn value_collection_refused_by_the_setter_is_freed() {
    static PROPERTIES: [PropertyInfo; 1] = [PropertyInfo::new("Marks", "marks", "Marks")
        .with_objects(<Marks as artic_registry::FromUiObject>::objects)
        .with_access(Stack::TYPE_INFO.properties[0].access.unwrap())];
    static MISMATCH: TypeInfo = TypeInfo::node("Frame", "test_ui::Frame", is_a::<Stack>)
        .with_new(|tree| tree.alloc(Box::new(Stack::default())))
        .with_properties(&PROPERTIES);
    let mut tree = UiTree::new();
    let diagnostics = load_with(&mut tree, |file| Document {
        root: element(file, &MISMATCH, 0, vec![two_marks(file)]),
    })
    .unwrap_err();
    let error = diagnostics.iter().next().unwrap();
    assert_eq!(error.span.start, 11);
    assert!(error.message.contains("expected f32"), "{diagnostics}");
    assert!(tree.is_empty());
}

/// A type markup can't create.
static LOGIN: TypeInfo = TypeInfo::node("Login", "test_ui::Login", is_a::<Label>);

/// Loads one file of `language` into `tree`: the loaded view, or every diagnostic.
fn load_file(
    tree: &mut UiTree,
    expected: Option<&'static TypeInfo>,
    language: &dyn Language,
) -> Result<LoadedView, Diagnostics> {
    load_capped(tree, expected, language, usize::MAX)
}

/// Loads a file with a limit on the number of problems shown before the summary.
fn load_capped(
    tree: &mut UiTree,
    expected: Option<&'static TypeInfo>,
    language: &dyn Language,
    max_errors: usize,
) -> Result<LoadedView, Diagnostics> {
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");
    let registry = Registry::from_types(&[Login::TYPE_INFO, Badge::TYPE_INFO, Label::TYPE_INFO])
        .expect("no duplicates");
    load(
        tree, &sources, file, language, &registry, expected, max_errors,
    )
}

/// Loads the document `build` makes into `tree`: the loaded view, or every diagnostic.
fn load_with(
    tree: &mut UiTree,
    build: impl Fn(SourceId) -> Document,
) -> Result<LoadedView, Diagnostics> {
    load_file(tree, None, &Built(build))
}

/// Loads the document from `build` into `tree` with the code type the caller expects.
fn load_as(
    tree: &mut UiTree,
    expected: &'static TypeInfo,
    build: impl Fn(SourceId) -> Document,
) -> Result<LoadedView, Diagnostics> {
    load_file(tree, Some(expected), &Built(build))
}

/// Loads the document `build` makes into a tree of its own, expecting it to fail: each
/// diagnostic's message and where it starts.
fn refused(build: impl Fn(SourceId) -> Document) -> Vec<(String, usize)> {
    let diagnostics = load_with(&mut UiTree::new(), build).expect_err("the view has errors");
    reported(&diagnostics)
}

/// A stack of `labels`, its `Width` set to `width`.
fn stack(file: SourceId, width: &str, labels: Vec<artic_view::document::Element>) -> Document {
    Document {
        root: element(
            file,
            Stack::TYPE_INFO,
            0,
            vec![
                property(file, "Width", 1, width),
                children(file, 10, labels),
            ],
        ),
    }
}

// A property set to text is parsed and set on the node the root's type creates.
#[test]
fn text_property_is_set_on_the_root() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| stack(file, "120", Vec::new()))
        .expect("a valid view")
        .root;

    assert_eq!(
        tree.get_as::<Stack>(root).map(|stack| stack.width.get()),
        Some(120.0)
    );
    assert_eq!(
        tree.get_as::<Stack>(root)
            .map(|stack| stack.width.effective_source()),
        Some(Precedence::Local)
    );
    assert_eq!(tree.len(), 1);
}

// Text written inside an element whose content is a property sets that property.
#[test]
fn content_property_takes_the_text_inside() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Label::TYPE_INFO,
            0,
            vec![content(file, 2, vec![text(file, "Hi", 3)])],
        ),
    })
    .expect("a valid view")
    .root;

    assert_eq!(
        tree.get_as::<Label>(root).map(|label| label.text.get()),
        Some("Hi".to_owned())
    );
}

// A collection's children are added in document order, each linked under the root in both trees,
// and each gets its own properties.
#[test]
fn collection_children_are_linked_in_order_in_both_trees() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| {
        stack(
            file,
            "1",
            vec![
                element(
                    file,
                    Label::TYPE_INFO,
                    20,
                    vec![property(file, "Size", 21, "12")],
                ),
                element(
                    file,
                    Label::TYPE_INFO,
                    30,
                    vec![property(file, "Size", 31, "16")],
                ),
            ],
        )
    })
    .expect("a valid view")
    .root;

    let logical: Vec<NodeId> = tree.children(TreeKind::Logical, root).collect();
    let visual: Vec<NodeId> = tree.children(TreeKind::Visual, root).collect();
    assert_eq!(logical, visual);
    let sizes: Vec<Option<f32>> = logical
        .iter()
        .map(|child| tree.get_as::<Label>(*child).map(|label| label.size.get()))
        .collect();
    assert_eq!(sizes, [Some(12.0), Some(16.0)]);
}

// The one child of an element that takes one is linked under it in both trees.
#[test]
fn single_child_is_linked_under_its_parent() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Holder::TYPE_INFO,
            0,
            vec![children(
                file,
                10,
                vec![element(file, Label::TYPE_INFO, 20, Vec::new())],
            )],
        ),
    })
    .expect("a valid view")
    .root;

    let logical: Vec<NodeId> = tree.children(TreeKind::Logical, root).collect();
    let visual: Vec<NodeId> = tree.children(TreeKind::Visual, root).collect();
    assert_eq!(logical, visual);
    assert!(matches!(logical.as_slice(), [label] if tree.get_as::<Label>(*label).is_some()));
}

// An attached property is set as a local value on the element it's written on, before its parent
// adds it.
#[test]
fn attached_property_is_set_on_its_element() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| {
        stack(
            file,
            "1",
            vec![element(
                file,
                Label::TYPE_INFO,
                20,
                vec![attached(file, Stack::TYPE_INFO, "Row", 21, "2")],
            )],
        )
    })
    .expect("a valid view")
    .root;

    let label = tree
        .children(TreeKind::Logical, root)
        .next()
        .expect("a child");
    assert_eq!(Stack::row(&tree, label), 2);
    assert_eq!(
        tree.attached_property(label, Stack::ROW).effective_source(),
        Precedence::Local
    );
}

// Text inside a collection that wraps text becomes an element of the wrapper's type, its content
// property set to the text, linked under the collection's owner.
#[test]
fn text_in_a_collection_is_wrapped() {
    let mut tree = UiTree::new();

    let root = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Paragraph::TYPE_INFO,
            0,
            vec![content(file, 2, vec![text(file, "Hi", 3)])],
        ),
    })
    .expect("a valid view")
    .root;

    let word = tree
        .children(TreeKind::Logical, root)
        .next()
        .expect("a wrapped word");
    assert_eq!(
        tree.get_as::<Label>(word).map(|label| label.text.get()),
        Some("Hi".to_owned())
    );
}

/// A nested collection with text on each side of an explicit child.
fn mixed_view(tree: &mut UiTree) -> NodeId {
    SET_ORDER.with_borrow_mut(Vec::clear);
    load_with(tree, |file| {
        let label = element(
            file,
            Label::TYPE_INFO,
            10,
            vec![
                property(file, "Text", 11, "middle"),
                attached(file, Paragraph::TYPE_INFO, "Tag", 13, "leaf tag"),
            ],
        );
        let inner = element(
            file,
            Paragraph::TYPE_INFO,
            4,
            vec![
                property(file, "Mark", 5, "inner"),
                attached(file, Paragraph::TYPE_INFO, "Tag", 7, "inner tag"),
                content(
                    file,
                    9,
                    vec![
                        text(file, "first", 9),
                        Content::Element(label),
                        text(file, "last", 16),
                    ],
                ),
            ],
        );
        Document {
            root: element(
                file,
                Paragraph::TYPE_INFO,
                0,
                vec![
                    property(file, "Mark", 1, "root"),
                    attached(file, Paragraph::TYPE_INFO, "Tag", 3, "root tag"),
                    children(file, 4, vec![inner]),
                ],
            ),
        }
    })
    .unwrap()
    .root
}

// Setters keep their children-first order and both trees keep the written order.
#[test]
fn mixed_content_preserves_set_order_and_both_trees() {
    let mut tree = UiTree::new();
    let root = mixed_view(&mut tree);
    assert_eq!(
        SET_ORDER.take(),
        ["leaf tag", "inner", "inner tag", "root", "root tag"]
    );
    for kind in TreeKind::ALL {
        let [inner] = tree.children(kind, root).collect::<Vec<_>>()[..] else {
            panic!("one nested collection")
        };
        assert_eq!(Paragraph::tag(&tree, inner).0, "inner tag");
        let labels: Vec<_> = tree
            .children(kind, inner)
            .map(|id| tree.get_as::<Label>(id).unwrap().text.get())
            .collect();
        assert_eq!(labels, ["first", "middle", "last"]);
    }
}

// A collection receives each child before the loader links that child's descendants.
#[test]
fn the_loader_links_parents_before_children() {
    let mut tree = UiTree::new();
    let root = mixed_view(&mut tree);
    let parent = tree.get_as::<Paragraph>(root).unwrap();
    assert!(!parent.words.received_subtree);
}

// Each name finds its element's node, in build order, past the label the checker adds for text
// written before the named element; a name the view doesn't write, in another case or cut short
// included, finds nothing.
#[test]
fn names_find_their_nodes_in_build_order() {
    let mut tree = UiTree::new();

    let loaded = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Paragraph::TYPE_INFO,
            0,
            vec![
                name(file, "page", 1),
                content(
                    file,
                    2,
                    vec![
                        text(file, "Hi", 3),
                        Content::Element(element(
                            file,
                            Label::TYPE_INFO,
                            10,
                            vec![name(file, "title", 12)],
                        )),
                    ],
                ),
            ],
        ),
    })
    .expect("a valid view");

    let names: Vec<&str> = loaded.names.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["title", "page"]);
    assert_eq!(loaded.names.get("page"), Some(loaded.root));
    assert!(tree.get_as::<Paragraph>(loaded.root).is_some());
    let [_, title] = tree
        .children(TreeKind::Logical, loaded.root)
        .collect::<Vec<_>>()[..]
    else {
        panic!("the wrapped word and the title")
    };
    assert_eq!(loaded.names.get("title"), Some(title));
    assert!(tree.get_as::<Label>(title).is_some());
    assert_eq!(loaded.names.get("missing"), None);
    assert_eq!(loaded.names.get("Title"), None);
    assert_eq!(loaded.names.get("titl"), None);
}

// A view that names no element loads with no names.
#[test]
fn view_without_names_has_none() {
    let mut tree = UiTree::new();

    let loaded = load_with(&mut tree, |file| stack(file, "120", Vec::new())).expect("a valid view");

    assert_eq!(loaded.names.iter().count(), 0);
}

// Without a document the language has already ordered its problems, including any summary.
#[test]
fn a_document_less_read_keeps_the_language_order() {
    let diagnostics = load_file(&mut UiTree::new(), None, &Unreadable).expect_err("no document");

    assert_eq!(
        reported(&diagnostics),
        [at("expected `>`", 4), at("expected an element", 0)]
    );
}

// A language's error fails the load even when it also returns a document, sorted with the check's
// errors, and nothing reaches the tree.
#[test]
fn front_end_errors_fail_a_view_that_comes_with_them() {
    let mut tree = UiTree::new();

    let diagnostics = load_file(
        &mut tree,
        None,
        &Faulty(|file| {
            stack(
                file,
                "1",
                vec![element(
                    file,
                    Label::TYPE_INFO,
                    20,
                    vec![property(file, "Hue", 21, "red")],
                )],
            )
        }),
    )
    .expect_err("the language reported an error");

    assert_eq!(
        reported(&diagnostics),
        [
            at("expected an element", 0),
            at("`Label` has no property `Hue`", 21)
        ]
    );
    assert!(tree.is_empty());
}

// A language that reads no document and reports nothing, against `Language::read`'s contract,
// still fails the load, and nothing reaches the tree.
#[test]
fn no_document_without_an_error_still_fails() {
    let mut tree = UiTree::new();

    let loaded = load_file(&mut tree, None, &Silent);

    assert!(loaded.is_err(), "{loaded:?}");
    assert!(tree.is_empty());
}

// A value its type refuses is reported at the value with the parser's message, labelled with the
// property, as the compiler reports it; an attached property is labelled with its owner.
#[test]
fn refused_values_are_reported_as_the_compiler_reports_them() {
    let diagnostics = load_with(&mut UiTree::new(), |file| {
        stack(
            file,
            "wide",
            vec![element(
                file,
                Label::TYPE_INFO,
                20,
                vec![attached(file, Stack::TYPE_INFO, "Row", 21, "first")],
            )],
        )
    })
    .expect_err("two refused values");

    let labelled: Vec<(&str, usize, Option<&str>)> = diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.message.as_str(),
                diagnostic.span.start,
                diagnostic.label.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        labelled,
        [
            ("invalid float literal", 2, Some("for `Width`")),
            ("invalid digit found in string", 22, Some("for `Stack.Row`")),
        ]
    );
}

// Text set on a property whose value is an element is refused in the compiler's words.
#[test]
fn text_for_an_element_property_is_refused() {
    let reported = refused(|file| Document {
        root: element(
            file,
            Frame::TYPE_INFO,
            0,
            vec![property(file, "Target", 1, "label")],
        ),
    });

    assert_eq!(
        reported,
        [at("this property takes an element, not text", 2)]
    );
}

// Every refused value of one view is reported in one call.
#[test]
fn every_refused_value_is_reported_at_once() {
    let reported = refused(|file| {
        stack(
            file,
            "wide",
            vec![element(
                file,
                Label::TYPE_INFO,
                20,
                vec![property(file, "Size", 21, "big")],
            )],
        )
    });

    assert_eq!(
        reported,
        [
            at("invalid float literal", 2),
            at("invalid float literal", 22)
        ]
    );
}

// The checker's problems and the refused values come back together, sorted by where they start.
#[test]
fn check_and_value_errors_are_sorted_together() {
    let reported = refused(|file| Document {
        root: element(
            file,
            Stack::TYPE_INFO,
            0,
            vec![
                property(file, "Height", 5, "1"),
                property(file, "Width", 1, "wide"),
            ],
        ),
    });

    assert_eq!(
        reported,
        [
            at("invalid float literal", 2),
            at("`Stack` has no property `Height`", 5)
        ]
    );
}

// A failed load frees every node it created, so the tree holds what it held before.
#[test]
fn failed_load_frees_every_node_it_created() {
    let mut tree = UiTree::new();
    let before = tree.alloc(Box::new(Label::default()));

    let loaded = load_with(&mut tree, |file| {
        stack(
            file,
            "1",
            vec![
                element(file, Label::TYPE_INFO, 20, Vec::new()),
                element(
                    file,
                    Label::TYPE_INFO,
                    30,
                    vec![property(file, "Size", 31, "big")],
                ),
            ],
        )
    });

    assert!(loaded.is_err());
    assert_eq!(tree.len(), 1);
    assert!(tree.contains(before));
}

// A property without an access, as a registry without the `access` feature gives, is reported at
// its value instead of set.
#[test]
fn property_without_access_is_reported() {
    let diagnostics = load_with(&mut UiTree::new(), |file| Document {
        root: element(file, &PLAIN, 0, vec![property(file, "Text", 1, "Hi")]),
    })
    .expect_err("no access");

    let diagnostic = diagnostics.iter().next().expect("a diagnostic");
    assert_eq!(
        (
            diagnostic.message.as_str(),
            diagnostic.span.start,
            diagnostic.help.as_deref()
        ),
        (
            "`Text` can't be set at run time",
            2,
            Some("its type was registered without property access")
        )
    );
}

// An element markup can't create is reported by the checker and skipped, its parent loading
// without it, and nothing stays in the tree.
#[test]
fn element_markup_cant_create_is_skipped() {
    let mut tree = UiTree::new();

    let diagnostics = load_with(&mut tree, |file| {
        stack(file, "1", vec![element(file, &LOGIN, 20, Vec::new())])
    })
    .expect_err("an element markup can't create");

    assert_eq!(
        reported(&diagnostics),
        [at("`Login` can't be created from markup", 20)]
    );
    assert!(tree.is_empty());
}

// A collection that refuses a child the check accepted breaks its contract: the child is reported
// where it's written, and nothing stays in the tree.
#[test]
fn child_refused_after_a_clean_check_is_reported() {
    let mut tree = UiTree::new();

    let diagnostics = load_with(&mut tree, |file| Document {
        root: element(
            file,
            Jam::TYPE_INFO,
            0,
            vec![children(
                file,
                10,
                vec![element(file, Label::TYPE_INFO, 20, Vec::new())],
            )],
        ),
    })
    .expect_err("a refused child");

    let diagnostic = diagnostics.iter().next().expect("a diagnostic");
    assert_eq!(
        (
            diagnostic.message.as_str(),
            diagnostic.span.start,
            diagnostic.label.as_deref(),
            diagnostic.help.as_deref()
        ),
        (
            "`Jam` refused this child",
            21,
            Some("this element takes a single child"),
            Some(
                "its collection refused a child the check accepted, which `UiCollection::push_child` doesn't allow"
            )
        )
    );
    assert_eq!(diagnostics.len(), 1);
    assert!(tree.is_empty());
}

/// A collection with an unknown property and a child it refuses.
fn jam_with_unknown_property(file: SourceId) -> Document {
    Document {
        root: element(
            file,
            Jam::TYPE_INFO,
            0,
            vec![
                property(file, "Height", 5, "1"),
                children(
                    file,
                    10,
                    vec![element(file, Label::TYPE_INFO, 20, Vec::new())],
                ),
            ],
        ),
    }
}

// A child refused after the check already failed adds nothing: the check's problem is the one
// to fix.
#[test]
fn child_refused_after_a_failed_check_adds_nothing() {
    let reported = refused(jam_with_unknown_property);

    assert_eq!(reported, [at("`Jam` has no property `Height`", 5)]);
}

/// Checks the single error summary and the full byte range of the omitted problem.
fn assert_one_omitted_error(errors: &Diagnostics, start: usize) {
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.severity, Severity::Error);
    assert_eq!(error.message, "1 more problem not shown");
    assert_eq!(error.span.start..error.span.end, start..start + 1);
}

// A refused width still fails the load when only its summary can be shown.
#[test]
fn a_zero_cap_still_refuses_a_bad_value() {
    let mut tree = UiTree::new();
    let view = Built(|file| stack(file, "wide", Vec::new()));

    let errors = load_capped(&mut tree, None, &view, 0).expect_err("a refused width");

    assert_one_omitted_error(&errors, 2);
    assert!(tree.is_empty());
}

// The failed check still suppresses the collection's refusal of its child.
#[test]
fn a_zero_cap_still_suppresses_a_refused_child_after_a_failed_check() {
    let mut tree = UiTree::new();
    let view = Built(jam_with_unknown_property);

    let errors = load_capped(&mut tree, None, &view, 0).expect_err("an unknown property");

    assert_one_omitted_error(&errors, 5);
    assert!(tree.is_empty());
}

// A checker error still prevents the code type from being built from the named nodes.
#[test]
fn a_zero_cap_still_skips_the_code_type_after_a_failed_check() {
    let mut tree = UiTree::new();
    let view = Built(|file| {
        let mut view = login(file);
        view.root.members.push(property(file, "Height", 60, "1"));
        view
    });
    FROM_NODES_CALLS.set(0);

    let errors =
        load_capped(&mut tree, Some(Login::TYPE_INFO), &view, 0).expect_err("an unknown property");

    assert_eq!(FROM_NODES_CALLS.get(), 0);
    assert_one_omitted_error(&errors, 60);
    assert!(tree.is_empty());
}

/// A view of `root` with the code type `path`, its `Gap` set to `gap`, and `elements` as its
/// children.
fn coded(
    file: SourceId,
    root: &'static TypeInfo,
    path: &str,
    gap: &str,
    elements: Vec<artic_view::document::Element>,
) -> Document {
    Document {
        root: element(
            file,
            root,
            0,
            vec![
                code_type(file, path, 1),
                property(file, "Gap", 3, gap),
                children(file, 10, elements),
            ],
        ),
    }
}

/// A `Label` written at `at`, named `named` at `at + 2`.
fn named_label(file: SourceId, named: &str, at: usize) -> artic_view::document::Element {
    element(file, Label::TYPE_INFO, at, vec![name(file, named, at + 2)])
}

/// The login view as compiled: a `Card` holding a stack of the two named labels.
fn login(file: SourceId) -> Document {
    login_of(file, Login::TYPE_INFO)
}

/// The login view with the code type `code_type`.
fn login_of(file: SourceId, code_type: &'static TypeInfo) -> Document {
    coded(
        file,
        Card::TYPE_INFO,
        code_type.rust_path,
        "8",
        vec![element(
            file,
            Stack::TYPE_INFO,
            20,
            vec![children(
                file,
                30,
                vec![
                    named_label(file, "title", 40),
                    named_label(file, "type", 50),
                ],
            )],
        )],
    )
}

// Only a matching request constructs the code type named in the document.
#[test]
fn the_caller_selects_the_code_type_before_building() {
    let other = Badge::TYPE_INFO;
    let named = Login::TYPE_INFO.rust_path;
    let mut tree = UiTree::new();
    for (expected, message) in [
        (
            None,
            format!("this view names the code type `{named}`, which this load doesn't build"),
        ),
        (
            Some(other),
            format!(
                "this view names the code type `{named}`, not `{}`",
                other.rust_path
            ),
        ),
    ] {
        FROM_NODES_CALLS.set(0);
        let errors =
            checked_with(&Built(login), |checked| checked.build(&mut tree, expected)).unwrap_err();
        assert_eq!(reported(&errors), [at(&message, 1)]);
        assert_eq!(FROM_NODES_CALLS.get(), 0);
        assert!(tree.is_empty());
    }

    FROM_NODES_CALLS.set(0);
    let view = checked_with(&Built(login), |checked| {
        assert!(std::ptr::eq(
            checked.code_type().unwrap().unwrap(),
            Login::TYPE_INFO
        ));
        checked.build(&mut tree, Some(Login::TYPE_INFO))
    })
    .unwrap();
    assert!(tree.get_as::<Login>(view.root).is_some());
    assert_eq!(FROM_NODES_CALLS.get(), 1);
}

// A load without a requested code type refuses even an unregistered name before lookup.
#[test]
fn an_unregistered_code_type_gets_the_same_refusal() {
    let mut tree = UiTree::new();
    let source = Built(|file| {
        coded(
            file,
            Card::TYPE_INFO,
            "app::views::Missing",
            "8",
            Vec::new(),
        )
    });
    let errors = checked_with(&source, |checked| checked.build(&mut tree, None)).unwrap_err();
    assert_eq!(
        reported(&errors),
        [at(
            "this view names the code type `app::views::Missing`, which this load doesn't build",
            1
        )]
    );
    assert!(tree.is_empty());
}

// Building as declared reports the unknown code type before a later child property error.
#[test]
fn build_as_declared_reports_the_code_type_and_checker_problems() {
    let mut tree = UiTree::new();
    let source = Built(|file| {
        let child = element(
            file,
            Label::TYPE_INFO,
            20,
            vec![property(file, "Hue", 21, "red")],
        );
        coded(file, Card::TYPE_INFO, MISSING.rust_path, "8", vec![child])
    });

    let errors = checked_with(&source, |checked| checked.build_as_declared(&mut tree)).unwrap_err();

    assert_eq!(
        reported(&errors),
        [
            at("`app::views::Missing` isn't a registered type", 1),
            at("`Label` has no property `Hue`", 21)
        ]
    );
    assert!(tree.is_empty());
}

// A refusal and the other checker problems are identical whether the named type is linked or not.
#[test]
fn code_type_refusal_is_independent_of_registration() {
    let mut sources = SourceMap::new();
    let file = sources.add("login.view", "");
    let path = Login::TYPE_INFO.rust_path;
    let source = Built(|file| Document {
        root: element(
            file,
            Card::TYPE_INFO,
            0,
            vec![
                property(file, "First", 2, "1"),
                code_type(file, path, 5),
                property(file, "Last", 8, "2"),
            ],
        ),
    });
    let expected = Badge::TYPE_INFO;
    let refuse = |types: &[&'static TypeInfo]| {
        let registry = Registry::from_types(types).unwrap();
        let mut tree = UiTree::new();
        FROM_NODES_CALLS.set(0);
        let checked = check(&sources, file, &source, &registry, usize::MAX);
        let errors = checked.build(&mut tree, Some(expected)).unwrap_err();
        assert!(tree.is_empty());
        assert_eq!(FROM_NODES_CALLS.get(), 0);
        let (_, into, _) = login_between_labels(&mut tree);
        let before = Kept::of(&tree, into);
        let checked = check(&sources, file, &source, &registry, usize::MAX);
        assert_eq!(
            checked
                .build_into(&mut tree, &[into], expected)
                .unwrap_err(),
            errors
        );
        assert_eq!(Kept::of(&tree, into), before);
        errors
    };

    let errors = refuse(&[expected, Login::TYPE_INFO]);
    assert_eq!(errors, refuse(&[expected]));
    assert_eq!(
        reported(&errors),
        [
            at("`Card` has no property `First`", 2),
            at(
                &format!(
                    "this view names the code type `{path}`, not `{}`",
                    expected.rust_path
                ),
                5,
            ),
            at("`Card` has no property `Last`", 8),
        ]
    );
}

// The code type takes the root's place: it's built from the named nodes, the root's property is set
// on it, the root's child is linked under it in both trees, and its descriptor and names come back.
#[test]
fn code_type_takes_the_roots_place() {
    let mut tree = UiTree::new();

    let loaded = load_as(&mut tree, Login::TYPE_INFO, login).expect("a valid view");

    let login = tree
        .get_as::<Login>(loaded.root)
        .expect("the code type at the root");
    assert_eq!(login.spacing.gap.get(), 8.0);
    assert_eq!(login.spacing.gap.effective_source(), Precedence::Local);
    assert_eq!(Some(login.ui.title.id()), loaded.names.get("title"));
    assert_eq!(Some(login.ui.r#type.id()), loaded.names.get("type"));
    let logical: Vec<NodeId> = tree.children(TreeKind::Logical, loaded.root).collect();
    let visual: Vec<NodeId> = tree.children(TreeKind::Visual, loaded.root).collect();
    assert_eq!(logical, visual);
    assert!(matches!(logical.as_slice(), [stack] if tree.get_as::<Stack>(*stack).is_some()));
    assert!(
        loaded
            .code_type
            .is_some_and(|info| std::ptr::eq(info, Login::TYPE_INFO))
    );
    let names: Vec<&str> = loaded.names.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["title", "type"]);
    assert_eq!(tree.len(), 4);
}

/// The code type the file names, if any, without a build or a report.
fn read_code_type_of(
    language: &dyn Language,
) -> Result<Option<&'static TypeInfo>, UnknownCodeType> {
    checked_with(language, |checked| checked.code_type())
}

/// A failed lookup gives no report. Building the file as declared reports why it failed.
fn refused_code_type(language: &dyn Language) -> Vec<(String, usize)> {
    assert_eq!(read_code_type_of(language).unwrap_err(), UnknownCodeType);
    let mut tree = UiTree::new();
    let errors =
        checked_with(language, |checked| checked.build_as_declared(&mut tree)).unwrap_err();
    assert!(tree.is_empty());
    reported(&errors)
}

// The code type a view names is found without building the view: its descriptor comes back.
#[test]
fn code_type_is_read_without_building() {
    let found = read_code_type_of(&Built(login)).expect("a readable view");

    assert!(found.is_some_and(|info| std::ptr::eq(info, Login::TYPE_INFO)));
}

/// A language that reads as `language` does, counting its reads.
struct Counted<L> {
    language: L,
    reads: Cell<usize>,
}

impl<L: Language> Language for Counted<L> {
    fn read(
        &self,
        sources: &SourceMap,
        file: SourceId,
        registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        self.reads.set(self.reads.get() + 1);
        self.language.read(sources, file, registry)
    }

    fn crates(&self) -> Vec<&str> {
        self.language.crates()
    }
}

// One check of a view gives its code type and then builds it: the file is read once for both.
#[test]
fn a_checked_view_is_read_once_for_its_code_type_and_its_build() {
    let language = Counted {
        language: Built(login),
        reads: Cell::new(0),
    };
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");
    let registry = Registry::from_types(&[Login::TYPE_INFO, Badge::TYPE_INFO, Label::TYPE_INFO])
        .expect("no duplicates");
    let mut tree = UiTree::new();

    let checked = check(&sources, file, &language, &registry, usize::MAX);
    let found = checked.code_type().expect("a readable view");
    let loaded = checked
        .build(&mut tree, Some(Login::TYPE_INFO))
        .expect("a valid view");

    assert_eq!(language.reads.get(), 1);
    assert!(found.is_some_and(|info| std::ptr::eq(info, Login::TYPE_INFO)));
    assert!(
        loaded
            .code_type
            .is_some_and(|info| std::ptr::eq(info, Login::TYPE_INFO))
    );
}

// A readable view can name no code type. An unreadable file fails the lookup.
#[test]
fn a_view_without_a_code_type_has_none_to_find() {
    assert!(matches!(
        read_code_type_of(&Built(|file| stack(file, "1", Vec::new()))),
        Ok(None)
    ));
    assert_eq!(
        refused_code_type(&Unreadable),
        [at("expected `>`", 4), at("expected an element", 0)]
    );
    assert!(refused_code_type(&Silent).is_empty());
}

// The build explains why the registry can't supply the code type the file names.
#[test]
fn a_code_type_the_registry_cannot_build_is_reported() {
    let unregistered = |file| {
        coded(
            file,
            Card::TYPE_INFO,
            "app::views::Missing",
            "8",
            Vec::new(),
        )
    };
    let element_type = |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Label::TYPE_INFO.rust_path,
            "8",
            Vec::new(),
        )
    };

    assert_eq!(
        refused_code_type(&Built(unregistered)),
        [at("`app::views::Missing` isn't a registered type", 1)]
    );
    assert_eq!(
        refused_code_type(&Built(element_type)),
        [at(
            &format!("`{}` isn't a view's code type", Label::TYPE_INFO.rust_path),
            1
        )]
    );
}

// A view without a code type loads without one.
#[test]
fn view_without_a_code_type_has_none() {
    let loaded =
        load_with(&mut UiTree::new(), |file| stack(file, "1", Vec::new())).expect("a valid view");

    assert!(loaded.code_type.is_none());
}

// A code type the registry doesn't hold is reported at its path, and nothing stays in the tree.
#[test]
fn unregistered_code_type_is_reported() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, &MISSING, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            "app::views::Missing",
            "8",
            vec![named_label(file, "title", 40)],
        )
    })
    .expect_err("an unregistered code type");

    assert_eq!(
        reported(&diagnostics),
        [at("`app::views::Missing` isn't a registered type", 1)]
    );
    let help = diagnostics
        .iter()
        .next()
        .and_then(|diagnostic| diagnostic.help.as_deref());
    assert_eq!(
        help,
        Some("the code type's crate must be linked into the app")
    );
    assert!(tree.is_empty());
}

// A registered type that isn't built from a view, such as an element type, is reported at its
// path as no code type, and nothing stays in the tree.
#[test]
fn element_type_as_code_type_is_reported() {
    let mut tree = UiTree::new();
    let path = Label::TYPE_INFO.rust_path;

    let diagnostics = load_as(&mut tree, Label::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            path,
            "8",
            vec![named_label(file, "title", 40)],
        )
    })
    .expect_err("a type that isn't a code type");

    assert_eq!(
        reported(&diagnostics),
        [at(&format!("`{path}` isn't a view's code type"), 1)]
    );
    let help = diagnostics
        .iter()
        .next()
        .and_then(|diagnostic| diagnostic.help.as_deref());
    assert_eq!(
        help,
        Some("a code type is the struct `#[ui_class]` makes from this view")
    );
    assert!(tree.is_empty());
}

// The root's values are still checked when its code type isn't registered: a value the root's
// type refuses is reported beside the code type, and nothing stays in the tree.
#[test]
fn root_value_is_checked_when_the_code_type_is_unregistered() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, &MISSING, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            "app::views::Missing",
            "wide",
            vec![named_label(file, "title", 40)],
        )
    })
    .expect_err("an unregistered code type");

    assert_eq!(
        reported(&diagnostics),
        [
            at("`app::views::Missing` isn't a registered type", 1),
            at("invalid float literal", 4)
        ]
    );
    assert!(tree.is_empty());
}

// The root's values are still checked when its code type can't be built from the view: a value the
// root's type refuses is reported beside the missing name, and nothing stays in the tree.
#[test]
fn root_value_is_checked_when_a_name_is_missing() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "wide",
            vec![named_label(file, "title", 40)],
        )
    })
    .expect_err("a missing name and a refused value");

    assert_eq!(
        reported(&diagnostics),
        [
            at(&ViewError::Missing { field: "r#type" }.to_string(), 1),
            at("invalid float literal", 4)
        ]
    );
    assert!(tree.is_empty());
}

// Every field the view names no node for is reported at the code type, in the fields' order, and
// nothing stays in the tree.
#[test]
fn every_missing_name_is_reported_at_the_code_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![element(
                file,
                Stack::TYPE_INFO,
                20,
                vec![children(
                    file,
                    30,
                    vec![
                        element(file, Label::TYPE_INFO, 40, Vec::new()),
                        element(file, Label::TYPE_INFO, 50, Vec::new()),
                    ],
                )],
            )],
        )
    })
    .expect_err("two missing names");

    assert_eq!(
        reported(&diagnostics),
        [
            at(&ViewError::Missing { field: "title" }.to_string(), 1),
            at(&ViewError::Missing { field: "r#type" }.to_string(), 1)
        ]
    );
    assert!(tree.is_empty());
}

// A field the view names no node for is reported at the code type, and nothing stays in the tree.
#[test]
fn missing_name_is_reported_at_the_code_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![named_label(file, "title", 40)],
        )
    })
    .expect_err("a missing name");

    assert_eq!(
        reported(&diagnostics),
        [at(&ViewError::Missing { field: "r#type" }.to_string(), 1)]
    );
    assert!(tree.is_empty());
}

// A name whose node isn't of its field's type is reported at the name, found by its raw field,
// and nothing stays in the tree.
#[test]
fn wrong_type_is_reported_at_the_name() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Page::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![
                named_label(file, "title", 40),
                element(file, Stack::TYPE_INFO, 50, vec![name(file, "type", 52)]),
            ],
        )
    })
    .expect_err("a name of the wrong type");

    assert_eq!(
        reported(&diagnostics),
        [at(
            &ViewError::WrongType {
                field: "r#type",
                expected: "Label"
            }
            .to_string(),
            52
        )]
    );
    assert!(tree.is_empty());
}

// A named element whose type wasn't found reports only that: the code type isn't built, so its
// field isn't reported missing.
#[test]
fn unknown_named_element_reports_only_its_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Page::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![
                named_label(file, "title", 40),
                unknown(file, 50, vec![name(file, "type", 52)]),
            ],
        )
    })
    .expect_err("an unknown type");

    assert_eq!(reported(&diagnostics), [at("no type `Gauge`", 51)]);
    assert!(tree.is_empty());
}

// A value refused before the code type is built fails the load without building it, so its
// fields aren't reported missing.
#[test]
fn refused_value_skips_the_code_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![element(
                file,
                Label::TYPE_INFO,
                40,
                vec![property(file, "Size", 41, "big")],
            )],
        )
    })
    .expect_err("a refused value");

    assert_eq!(reported(&diagnostics), [at("invalid float literal", 42)]);
    assert!(tree.is_empty());
}

// The root's values are still checked when an earlier value error skips the code type: both
// refused values are reported, no field is reported missing, and nothing stays in the tree.
#[test]
fn root_value_is_checked_when_an_earlier_error_skips_the_code_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Card::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "wide",
            vec![element(
                file,
                Label::TYPE_INFO,
                40,
                vec![property(file, "Size", 41, "big")],
            )],
        )
    })
    .expect_err("two refused values");

    assert_eq!(
        reported(&diagnostics),
        [
            at("invalid float literal", 4),
            at("invalid float literal", 42)
        ]
    );
    assert!(tree.is_empty());
}

// A value the root's property refuses on the code type is reported, and the code type is freed
// with every other node.
#[test]
fn refused_root_value_frees_the_code_type() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        let mut view = login(file);
        view.root.members[1] = property(file, "Gap", 3, "wide");
        view
    })
    .expect_err("a refused value");

    assert_eq!(reported(&diagnostics), [at("invalid float literal", 4)]);
    assert!(tree.is_empty());
}

// A root whose content the code type doesn't take, as when the view's root type changed after it
// was compiled, is refused by the code type, and nothing stays in the tree.
#[test]
fn child_the_code_type_refuses_is_reported() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Login::TYPE_INFO, |file| {
        coded(
            file,
            Page::TYPE_INFO,
            Login::TYPE_INFO.rust_path,
            "8",
            vec![
                named_label(file, "title", 40),
                named_label(file, "type", 50),
            ],
        )
    })
    .expect_err("a refused child");

    let diagnostic = diagnostics.iter().next().expect("a diagnostic");
    assert_eq!(
        (
            diagnostic.message.as_str(),
            diagnostic.span.start,
            diagnostic.label.as_deref(),
            diagnostic.help.as_deref()
        ),
        (
            "`Login` refused this child",
            51,
            Some("this element takes a single child"),
            Some("a code type takes the content of the root its view was compiled with")
        )
    );
    assert_eq!(diagnostics.len(), 1);
    assert!(tree.is_empty());
}

// A code type without content refuses the root's child, and nothing stays in the tree.
#[test]
fn code_type_without_content_refuses_the_child() {
    let mut tree = UiTree::new();

    let diagnostics = load_as(&mut tree, Badge::TYPE_INFO, |file| {
        login_of(file, Badge::TYPE_INFO)
    })
    .expect_err("a refused child");

    let diagnostic = diagnostics.iter().next().expect("a diagnostic");
    assert_eq!(
        (
            diagnostic.message.as_str(),
            diagnostic.span.start,
            diagnostic.label.as_deref()
        ),
        (
            "`Badge` refused this child",
            21,
            Some("it takes no children")
        )
    );
    assert_eq!(diagnostics.len(), 1);
    assert!(tree.is_empty());
}

/// The login view whose `Gap` is `gap` and whose title says `title`, with `second` as the stack's
/// second element and, when `order` is given, the root's `Slot.Order` set to it.
fn login_saying(
    file: SourceId,
    gap: &str,
    title: &str,
    second: artic_view::document::Element,
    order: Option<&str>,
) -> Document {
    let mut members = vec![
        code_type(file, Login::TYPE_INFO.rust_path, 1),
        property(file, "Gap", 3, gap),
    ];
    members.extend(order.map(|order| attached(file, Slot::TYPE_INFO, "Order", 5, order)));
    let title = element(
        file,
        Label::TYPE_INFO,
        40,
        vec![name(file, "title", 42), property(file, "Text", 44, title)],
    );
    members.push(children(
        file,
        10,
        vec![element(
            file,
            Stack::TYPE_INFO,
            20,
            vec![children(file, 30, vec![title, second])],
        )],
    ));
    Document {
        root: element(file, Card::TYPE_INFO, 0, members),
    }
}

/// The login view whose `Gap` is `gap`, whose title says `title`, and whose root's `Slot.Order` is
/// `order`.
fn login_with(file: SourceId, gap: &str, title: &str, order: &str) -> Document {
    login_saying(file, gap, title, named_label(file, "type", 50), Some(order))
}

/// A stack holding a label, the login view and another label, in `tree`: the stack, the login
/// view's node and the two labels.
fn login_between_labels(tree: &mut UiTree) -> (NodeId, NodeId, [NodeId; 2]) {
    let parent = tree.alloc(Box::new(Stack::default()));
    let first = tree.alloc(Box::new(Label::default()));
    let login = load_as(tree, Login::TYPE_INFO, |file| {
        login_with(file, "8", "Old", "1")
    })
    .expect("a valid view")
    .root;
    let last = tree.alloc(Box::new(Label::default()));
    for child in [first, login, last] {
        tree.link_both(parent, None, child)
            .expect("a child of the stack");
    }
    (parent, login, [first, last])
}

/// A code type of the login view described by hand without `with_rebind_view`: it builds as
/// `Login` does, but can't point a node at new named nodes.
static UNBOUND: LazyLock<TypeInfo> = LazyLock::new(|| {
    TypeInfo::node("Unbound", "test_ui::Unbound", is_a::<Login>)
        .with_from_view(
            Login::TYPE_INFO
                .from_view
                .expect("the access feature is on"),
        )
        .with_content(Login::TYPE_INFO.content.expect("the login view's child"))
        .with_groups(Login::TYPE_INFO.groups)
});

/// Hands `use_checked` the file `language` reads, checked with the registry `load_file` uses and
/// `UNBOUND`, and returns what it returns.
fn checked_with<R>(language: &dyn Language, use_checked: impl FnOnce(Checked<'_>) -> R) -> R {
    checked_capped(language, usize::MAX, use_checked)
}

/// Checks the same file with a limit on the number of problems shown before the summary.
fn checked_capped<R>(
    language: &dyn Language,
    limit: usize,
    use_checked: impl FnOnce(Checked<'_>) -> R,
) -> R {
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");
    let registry = Registry::from_types(&[
        Login::TYPE_INFO,
        Badge::TYPE_INFO,
        Label::TYPE_INFO,
        Bare::TYPE_INFO,
        &UNBOUND,
    ])
    .expect("no duplicates");
    use_checked(check(&sources, file, language, &registry, limit))
}

/// Builds the file `language` reads into `into` in `tree`, with the registry `checked_with` uses:
/// the loaded view, or every diagnostic.
fn build_into(
    tree: &mut UiTree,
    into: NodeId,
    expected: &'static TypeInfo,
    language: &dyn Language,
) -> Result<LoadedView, Diagnostics> {
    checked_with(language, |checked| {
        let mut views = checked.build_into(tree, &[into], expected)?;
        assert_eq!(views.len(), 1);
        Ok(views.pop().expect("one target"))
    })
}

/// What a failed build into the login view's node must leave as it was: the tree's size and
/// reactive counts, the node's children in both trees, its gap, marks, order and the node its title
/// handle names.
#[derive(Debug, PartialEq)]
struct Kept {
    nodes: usize,
    live: LiveCounts,
    logical: Vec<NodeId>,
    visual: Vec<NodeId>,
    gap: f32,
    order: usize,
    marks: Marks,
    title: NodeId,
}

impl Kept {
    /// What `tree` holds now of the login view's node `login`.
    fn of(tree: &UiTree, login: NodeId) -> Kept {
        let view = tree.get_as::<Login>(login).expect("the login view");
        Kept {
            nodes: tree.len(),
            live: live_counts(),
            logical: tree.children(TreeKind::Logical, login).collect(),
            visual: tree.children(TreeKind::Visual, login).collect(),
            gap: view.spacing.gap.get(),
            marks: view.spacing.marks.get(),
            order: Slot::order(tree, login),
            title: view.ui.title.id(),
        }
    }
}

/// Builds the file `language` reads into the node `into` picks, given the login view's node
/// between two labels and those labels, after `prepare` changes the tree, and checks that the build
/// fails leaving the tree, the login view's node and its siblings as they were: the problems
/// reported.
fn refused_into(
    expected: &'static TypeInfo,
    language: &dyn Language,
    prepare: fn(&mut UiTree, NodeId),
    into: fn(&mut UiTree, NodeId, [NodeId; 2]) -> NodeId,
) -> Vec<(String, usize)> {
    let mut tree = UiTree::new();
    let (parent, login, labels) = login_between_labels(&mut tree);
    prepare(&mut tree, login);
    let target = into(&mut tree, login, labels);
    let before = Kept::of(&tree, login);

    let diagnostics =
        build_into(&mut tree, target, expected, language).expect_err("the build fails");

    assert_eq!(Kept::of(&tree, login), before);
    assert_eq!(
        tree.children(TreeKind::Logical, parent).collect::<Vec<_>>(),
        [labels[0], login, labels[1]]
    );
    reported(&diagnostics)
}

/// Builds the file `language` reads into the login view's node, expecting it to fail as it fails
/// to load, with the tree as it was: the problems reported.
fn refused_into_login(language: &dyn Language) -> Vec<(String, usize)> {
    let reported = refused_into(Login::TYPE_INFO, language, |_, _| {}, |_, login, _| login);
    let loaded = load_file(&mut UiTree::new(), Some(Login::TYPE_INFO), language)
        .expect_err("the load fails too");
    assert_eq!(reported, self::reported(&loaded));
    reported
}

// A view built into a kept node of its code type moves its content under that node in both trees,
// in place of the node's old content, which is freed: the node keeps its id, its parent and its
// place, its siblings keep theirs, its named handles point at the new nodes, the root's property
// and attached value are set on it, and the tree holds as many nodes as before.
#[test]
fn a_view_built_into_a_kept_node_takes_its_place() {
    let mut tree = UiTree::new();
    let (parent, login, labels) = login_between_labels(&mut tree);
    let before = Kept::of(&tree, login);

    let loaded =
        build_into(&mut tree, login, Login::TYPE_INFO, &Built(new_login)).expect("a valid view");

    assert_eq!(loaded.root, login);
    assert_eq!(
        tree.children(TreeKind::Logical, parent).collect::<Vec<_>>(),
        [labels[0], login, labels[1]]
    );
    assert_new_login(&tree, login, before, loaded);
}

/// Checks the new root values and named nodes and that no old content or temporary nodes remain.
fn assert_new_login(tree: &UiTree, login: NodeId, before: Kept, loaded: LoadedView) {
    let after = Kept::of(tree, login);
    assert_eq!((after.nodes, after.live), (before.nodes, before.live));
    assert_eq!(after.logical, after.visual);
    assert!(
        matches!(after.logical.as_slice(), [stack] if tree.get_as::<Stack>(*stack).is_some()),
        "{after:?}"
    );
    assert!(!before.logical.iter().any(|old| tree.contains(*old)));
    assert!(!tree.contains(before.title));
    assert_eq!((after.gap, after.order), (12.0, 3));
    assert_eq!(Some(after.title), loaded.names.get("title"));
    assert_eq!(
        tree.get_as::<Label>(after.title)
            .map(|title| title.text.get()),
        Some("New".to_owned())
    );
    let view = tree.get_as::<Login>(login).expect("the login view");
    assert_eq!(Some(view.ui.r#type.id()), loaded.names.get("type"));
    assert!(
        loaded
            .code_type
            .is_some_and(|info| std::ptr::eq(info, Login::TYPE_INFO))
    );
}

// A caller's descriptor names the expected path. The registry decides how to rebuild that type.
#[test]
fn build_into_checks_targets_with_the_registered_descriptor() {
    static EXPECTED: LazyLock<TypeInfo> =
        LazyLock::new(|| TypeInfo::node("Login", Login::TYPE_INFO.rust_path, is_a::<Login>));
    let mut tree = UiTree::new();
    let (_, login, _) = login_between_labels(&mut tree);
    let before = Kept::of(&tree, login);

    let loaded = build_into(&mut tree, login, &EXPECTED, &Built(new_login))
        .expect("the registered login type can be rebuilt");

    assert_new_login(&tree, login, before, loaded);
}

// Both targets keep their ids and get separate copies of the new content in target order.
#[test]
fn build_into_replaces_both_logins() {
    let mut tree = UiTree::new();
    let targets = [(); 2].map(|_| login_between_labels(&mut tree).1);
    let before = targets.map(|target| Kept::of(&tree, target));

    let loaded = checked_with(&Built(new_login), |checked| {
        checked.build_into(&mut tree, &targets, Login::TYPE_INFO)
    })
    .expect("both views take the file");

    assert_eq!(loaded.len(), targets.len());
    assert_ne!(loaded[0].names.get("title"), loaded[1].names.get("title"));
    for ((target, old), view) in targets.into_iter().zip(before).zip(loaded) {
        assert_eq!(view.root, target);
        assert_new_login(&tree, target, old, view);
    }
}

// A refusal on the third copy frees both earlier copies and leaves all three logins in place.
#[test]
fn build_into_frees_every_copy_when_a_later_one_is_refused() {
    let mut tree = UiTree::new();
    let logins = [(); 3].map(|_| login_between_labels(&mut tree));
    let targets = logins.map(|(_, login, _)| login);
    let before = targets.map(|login| Kept::of(&tree, login));
    let file = Built(|file| {
        let mut label = named_label(file, "type", 50);
        label.members.push(property(file, "Ticket", 54, "one"));
        login_saying(file, "12", "New", label, Some("3"))
    });

    let result = checked_with(&file, |checked| {
        Ticket::reset(2);
        checked.build_into(&mut tree, &targets, Login::TYPE_INFO)
    });
    Ticket::reset(usize::MAX);

    let errors = result.expect_err("the third copy runs out of tickets");
    assert_eq!(reported(&errors), [at("no tickets left", 55)]);
    for ((parent, login, [first, last]), old) in logins.into_iter().zip(before) {
        assert_eq!(Kept::of(&tree, login), old);
        assert_eq!(tree.shared_children(parent).unwrap(), [first, login, last]);
    }
}

/// Checks that a label refuses the login view without changing it or the first target.
fn refused_second(language: &dyn Language) -> Vec<(String, usize)> {
    let mut tree = UiTree::new();
    let (parent, login, [label, last]) = login_between_labels(&mut tree);
    let before = Kept::of(&tree, login);
    let text = tree.get_as::<Label>(label).unwrap().text.get();

    let errors = checked_capped(language, 1, |checked| {
        checked.build_into(&mut tree, &[login, label], Login::TYPE_INFO)
    })
    .expect_err("the label can't take a login view");

    assert_eq!(Kept::of(&tree, login), before);
    assert_eq!(tree.shared_children(parent).unwrap(), [label, login, last]);
    assert_eq!(tree.get_as::<Label>(label).unwrap().text.get(), text);
    reported(&errors)
}

// The first target refusal follows the capped file report, even after its summary.
#[test]
fn build_into_appends_the_second_refusal_after_the_file_summary() {
    let file = Built(|file| {
        let mut view = new_login(file);
        view.root.members.push(property(file, "First", 60, "1"));
        view.root.members.push(property(file, "Last", 70, "2"));
        view
    });

    assert_eq!(
        refused_second(&file),
        [
            at("`Card` has no property `First`", 60),
            at("1 more problem not shown", 70),
            wrong_login_type(),
        ]
    );
}

// A clean file and a refusing second target leave the first intact and no fresh nodes behind.
#[test]
fn build_into_checks_the_second_target_before_changing_the_first() {
    assert_eq!(refused_second(&Built(new_login)), [wrong_login_type()]);
}

/// Tries to replace a set of targets that violates a precondition of building in place.
fn invalid_targets(tree: &mut UiTree, targets: &[NodeId]) {
    checked_with(&Built(new_login), |checked| {
        let _ = checked.build_into(tree, targets, Login::TYPE_INFO);
    });
}

// Building in place requires at least one target.
#[test]
#[should_panic(expected = "build_into requires at least one target")]
fn build_into_requires_a_target() {
    invalid_targets(&mut UiTree::new(), &[]);
}

// Replacing the same node twice would invalidate the first view's named nodes.
#[test]
#[should_panic(expected = "build_into requires distinct targets")]
fn build_into_requires_distinct_targets() {
    let mut tree = UiTree::new();
    let (_, login, _) = login_between_labels(&mut tree);

    invalid_targets(&mut tree, &[login, login]);
}

/// Nests a login and its labels in the outer login's visual content.
fn nested_login(tree: &mut UiTree, outer: NodeId) -> (NodeId, NodeId) {
    let (parent, inner, [label, _]) = login_between_labels(tree);
    let content = tree.shared_children(outer).unwrap()[0];
    tree.link(TreeKind::Visual, content, None, parent).unwrap();
    (inner, label)
}

// An inner target listed first still goes away with the outer target's old content.
#[test]
fn build_into_skips_a_target_inside_another() {
    let mut tree = UiTree::new();
    let (_, outer, _) = login_between_labels(&mut tree);
    let (_, separate, _) = login_between_labels(&mut tree);
    let before = Kept::of(&tree, separate);
    let (inner, _) = nested_login(&mut tree, outer);

    let loaded = checked_with(&Built(new_login), |checked| {
        checked.build_into(&mut tree, &[inner, outer, separate], Login::TYPE_INFO)
    })
    .expect("the two outer views take the file");

    let [first, second]: [LoadedView; 2] = loaded.try_into().expect("only the swapped views");
    assert_eq!([first.root, second.root], [outer, separate]);
    assert!(!tree.contains(inner));
    assert_new_login(&tree, separate, before, second);
    let title = tree.get_as::<Login>(outer).unwrap().ui.title.id();
    assert_eq!(tree.get_as::<Label>(title).unwrap().text.get(), "New");
}

// A nested label cannot take a login view, but the outer swap frees it without checking it.
#[test]
fn build_into_checks_no_target_it_skips() {
    let mut tree = UiTree::new();
    let (_, outer, _) = login_between_labels(&mut tree);
    let (_, label) = nested_login(&mut tree, outer);

    let loaded = checked_with(&Built(new_login), |checked| {
        checked.build_into(&mut tree, &[outer, label], Login::TYPE_INFO)
    })
    .expect("only the outer login must take the file");

    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].root, outer);
    assert!(!tree.contains(label));
}

// Replacing content frees a logical descendant and detaches it from its outside visual parent.
#[test]
fn building_into_a_view_frees_content_linked_to_an_outside_parent() {
    let mut tree = UiTree::new();
    let (parent, login, labels) = login_between_labels(&mut tree);
    let stack = Kept::of(&tree, login).logical[0];
    let content = tree.alloc(Box::new(Label::default()));
    tree.link(TreeKind::Logical, stack, None, content).unwrap();
    tree.link(TreeKind::Visual, labels[0], None, content)
        .unwrap();

    let loaded =
        build_into(&mut tree, login, Login::TYPE_INFO, &Built(new_login)).expect("a valid view");

    assert_eq!(loaded.root, login);
    assert!(!tree.contains(content));
    assert!(tree.children(TreeKind::Visual, labels[0]).next().is_none());
    assert_eq!(
        tree.shared_children(parent).unwrap(),
        [labels[0], login, labels[1]]
    );
    for kind in TreeKind::ALL {
        assert_eq!(tree.parent(kind, parent), None);
        for label in labels {
            assert_eq!(tree.parent(kind, label), Some(parent));
        }
    }
}

// An attached value set on the kept node that the view doesn't write stays, as one its parent set
// on it.
#[test]
fn an_attached_value_the_view_does_not_write_stays_on_the_kept_node() {
    let mut tree = UiTree::new();
    let (_, login, _) = login_between_labels(&mut tree);
    Slot::set_order(&mut tree, login, 5);

    build_into(
        &mut tree,
        login,
        Login::TYPE_INFO,
        &Built(|file| login_saying(file, "12", "New", named_label(file, "type", 50), None)),
    )
    .expect("a valid view");

    assert_eq!(Slot::order(&tree, login), 5);
}

/// The login view saying `New`, with no `Gap` on its root.
fn login_without_gap(file: SourceId) -> Document {
    let mut document = new_login(file);
    document
        .root
        .members
        .retain(|member| !matches!(member, Member::Property { name, .. } if name == "Gap"));
    document
}

// A property code set on the kept node stays when the view's root doesn't write it.
#[test]
fn a_property_the_view_does_not_write_stays_on_the_kept_node() {
    let mut tree = UiTree::new();
    let (_, login, _) = login_between_labels(&mut tree);
    let gap = |tree: &UiTree| {
        tree.get_as::<Login>(login)
            .expect("the login view")
            .spacing
            .gap
            .get()
    };
    tree.get_as::<Login>(login)
        .expect("the login view")
        .spacing
        .gap
        .set(20.0);

    build_into(
        &mut tree,
        login,
        Login::TYPE_INFO,
        &Built(login_without_gap),
    )
    .expect("a valid view");

    assert_eq!(gap(&tree), 20.0);
}

// A property code set on the kept node takes the view's value when the view's root writes it.
#[test]
fn a_property_the_view_writes_takes_its_value_on_the_kept_node() {
    let mut tree = UiTree::new();
    let (_, login, _) = login_between_labels(&mut tree);
    let gap = |tree: &UiTree| {
        tree.get_as::<Login>(login)
            .expect("the login view")
            .spacing
            .gap
            .get()
    };
    tree.get_as::<Login>(login)
        .expect("the login view")
        .spacing
        .gap
        .set(20.0);

    build_into(&mut tree, login, Login::TYPE_INFO, &Built(new_login)).expect("a valid view");

    assert_eq!(gap(&tree), 12.0);
}

// A file the language can't read changes nothing, and its errors come back as `load` reports them.
#[test]
fn a_build_into_a_node_of_an_unreadable_file_changes_nothing() {
    refused_into_login(&Unreadable);
}

// A value its type refuses changes nothing, and is reported as `load` reports it.
#[test]
fn a_build_into_a_node_with_a_refused_value_changes_nothing() {
    let reported = refused_into_login(&Built(|file| login_with(file, "wide", "New", "3")));

    assert_eq!(reported.len(), 1, "{reported:?}");
}

// A name the code type needs that the view no longer writes changes nothing, and is reported as
// `load` reports it.
#[test]
fn a_build_into_a_node_with_a_missing_name_changes_nothing() {
    let reported = refused_into_login(&Built(|file| {
        login_saying(file, "12", "New", named_label(file, "kind", 50), Some("3"))
    }));

    assert_eq!(
        reported,
        [at(&ViewError::Missing { field: "r#type" }.to_string(), 1)]
    );
}

// A name the code type needs that the view writes on another type changes nothing, and is reported
// as `load` reports it.
#[test]
fn a_build_into_a_node_with_a_retyped_name_changes_nothing() {
    let reported = refused_into_login(&Built(|file| {
        let retyped = element(file, Stack::TYPE_INFO, 50, vec![name(file, "type", 52)]);
        login_saying(file, "12", "New", retyped, Some("3"))
    }));

    let retyped = ViewError::WrongType {
        field: "r#type",
        expected: "Label",
    };
    assert_eq!(reported, [at(&retyped.to_string(), 52)]);
}

/// The login view saying `New`.
fn new_login(file: SourceId) -> Document {
    login_with(file, "12", "New", "3")
}

/// Leaves the tree as `login_between_labels` made it.
fn unchanged(_tree: &mut UiTree, _login: NodeId) {}

/// The login view's node.
fn the_login(_tree: &mut UiTree, login: NodeId, _labels: [NodeId; 2]) -> NodeId {
    login
}

/// A login view's node `tree` no longer holds.
fn a_freed_login(tree: &mut UiTree, _login: NodeId, _labels: [NodeId; 2]) -> NodeId {
    let freed = load_as(tree, Login::TYPE_INFO, login)
        .expect("a valid view")
        .root;
    tree.free(freed);
    freed
}

/// A label beside the login view's node.
fn a_label(_tree: &mut UiTree, _login: NodeId, labels: [NodeId; 2]) -> NodeId {
    labels[0]
}

/// Links a label under the login view's node in the logical tree only.
fn a_logical_child_only(tree: &mut UiTree, login: NodeId) {
    let stray = tree.alloc(Box::new(Label::default()));
    tree.link(TreeKind::Logical, login, None, stray)
        .expect("a logical child");
}

// A node the tree no longer holds changes nothing, and is reported at the view's code type.
#[test]
fn a_build_into_a_freed_node_changes_nothing() {
    let reported = refused_into(
        Login::TYPE_INFO,
        &Built(new_login),
        unchanged,
        a_freed_login,
    );

    assert_eq!(
        reported,
        [at("the node to build the view into isn't in the tree", 1)]
    );
}

// A node of another type than the view's code type changes nothing, and is reported at the code
// type.
#[test]
fn a_build_into_a_node_of_another_type_changes_nothing() {
    let reported = refused_into(Login::TYPE_INFO, &Built(new_login), unchanged, a_label);

    assert_eq!(reported, [wrong_login_type()]);
}

/// The refusal of a node that isn't a login view, at the code type's span.
fn wrong_login_type() -> (String, usize) {
    at(
        &format!(
            "the node to build the view into isn't a `{}`",
            Login::TYPE_INFO.rust_path
        ),
        1,
    )
}

// A view without a code type has no node to build into: it changes nothing, and is reported at its
// root.
#[test]
fn a_view_without_a_code_type_is_built_into_no_node() {
    let reported = refused_into(
        Login::TYPE_INFO,
        &Built(|file| stack(file, "1", Vec::new())),
        unchanged,
        the_login,
    );

    assert_eq!(
        reported,
        [at(
            &format!(
                "this view has no code type; the caller loads it as `{}`",
                Login::TYPE_INFO.rust_path
            ),
            1
        )]
    );
}

// A kept node whose logical and visual children differ, as when code linked a child in one tree
// only, changes nothing, and is reported at the code type.
#[test]
fn a_build_into_a_node_whose_children_differ_changes_nothing() {
    let reported = refused_into(
        Login::TYPE_INFO,
        &Built(new_login),
        a_logical_child_only,
        the_login,
    );

    assert_eq!(
        reported,
        [at(
            "the node to build the view into holds different logical and visual children",
            1
        )]
    );
}

// A code type whose descriptor can't point a node at new named nodes, as one described by hand
// without `with_rebind_view`, changes nothing, and is reported at the code type.
#[test]
fn a_code_type_without_rebind_view_is_built_into_no_node() {
    let reported = refused_into(
        &UNBOUND,
        &Built(|file| login_of(file, &UNBOUND)),
        unchanged,
        the_login,
    );

    assert_eq!(
        reported,
        [at("`test_ui::Unbound` can't be rebuilt in place", 1)]
    );
}

/// The bare view, its `Gap` set to `gap` and its `Card` root holding nothing.
fn bare(file: SourceId, gap: &str) -> Document {
    coded(
        file,
        Card::TYPE_INFO,
        Bare::TYPE_INFO.rust_path,
        gap,
        Vec::new(),
    )
}

// A view whose code type takes no content is built into a kept node of that type: there is no child
// to move, the node keeps its id and has none, the root's value is set on it, and the fresh node is
// freed.
#[test]
fn a_view_without_content_is_built_into_a_kept_node() {
    let mut tree = UiTree::new();
    let kept = checked_with(&Built(|file| bare(file, "8")), |checked| {
        checked.build(&mut tree, Some(Bare::TYPE_INFO))
    })
    .expect("a valid view")
    .root;
    let nodes = tree.len();

    let loaded = build_into(
        &mut tree,
        kept,
        Bare::TYPE_INFO,
        &Built(|file| bare(file, "12")),
    )
    .expect("a valid view");

    assert_eq!(loaded.root, kept);
    assert_eq!(tree.len(), nodes);
    for tree_kind in [TreeKind::Logical, TreeKind::Visual] {
        assert_eq!(tree.children(tree_kind, kept).count(), 0);
    }
    let bare = tree.get_as::<Bare>(kept).expect("the bare view");
    assert_eq!(bare.spacing.gap.get(), 12.0);
}
