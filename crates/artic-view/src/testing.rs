//! Hand-built types and documents for tests, as a language's front end would read them: types no
//! node backs, and members written at given byte offsets of a file.

use crate::Language;
use crate::document::{
    Content, Document, Element, Member, PropertyValue, StaticUse, Text, TypeUse, Value,
};
use artic_core::Object;
use artic_core::tree::{NodeId, UiTree};
use artic_diagnostics::{Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use artic_registry::{
    AttachedPropertyInfo, AttachedTarget, ContentInfo, ContentMethod, EventInfo, PropertyGroupInfo,
    PropertyInfo, PropertyRef, Registry, RustExpr, StaticInfo, TypeInfo, ValueError, ViewError,
};
use std::any::TypeId;
use std::cell::Cell;

thread_local! {
    /// How many more times this thread can parse a ticket.
    static BUDGET: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// A text value that can succeed on one copy of a view and fail on the next.
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ticket;

impl Ticket {
    /// Lets this thread parse `count` tickets before the next one fails.
    pub fn reset(count: usize) {
        BUDGET.set(count);
    }
}

impl std::str::FromStr for Ticket {
    type Err = &'static str;

    /// Spends one ticket for any text.
    fn from_str(_: &str) -> Result<Self, Self::Err> {
        let left = BUDGET.get().checked_sub(1).ok_or("no tickets left")?;
        BUDGET.set(left);
        Ok(Self)
    }
}

impl artic_core::ToRust for Ticket {
    /// Writes the unit struct's path.
    fn to_rust(&self, out: &mut RustExpr) {
        out.type_path(env!("CARGO_CRATE_NAME"), "testing::Ticket");
    }
}

artic_core::text_value!(Ticket);

/// Reads no node: these tests never build a tree.
pub fn no_object(_object: &dyn Object) -> bool {
    unreachable!("these tests never read a node")
}

/// Creates no node: these tests never build a tree.
pub fn new_node(_tree: &mut UiTree) -> NodeId {
    unreachable!("these tests never create a node")
}

/// Builds no code type: these tests never build a tree.
pub fn from_view(
    _tree: &mut UiTree,
    _lookup: &dyn Fn(&str) -> Option<NodeId>,
) -> Result<NodeId, Vec<ViewError>> {
    unreachable!("these tests never build a code type")
}

/// Adds no child: these tests never build a tree.
pub fn add_child(_tree: &mut UiTree, _parent: NodeId, _child: NodeId) -> Result<(), ValueError> {
    unreachable!("these tests never add a child")
}

/// Adds no children because these tests never build a tree.
pub fn add_children(
    _tree: &mut UiTree,
    _parent: NodeId,
    _children: &[NodeId],
) -> Result<(), ValueError> {
    unreachable!("these tests never add children")
}

/// A node type named `name` at `rust_path` with no content, properties, groups or events, which
/// markup can create.
pub const fn info(name: &'static str, rust_path: &'static str) -> TypeInfo {
    TypeInfo::node(name, rust_path, no_object).with_new(new_node)
}

/// Writes a number, or refuses text that isn't one.
pub fn number(text: &str, out: &mut RustExpr) -> Result<(), String> {
    let value: f32 = text
        .parse()
        .map_err(|_| format!("`{text}` isn't a number"))?;
    out.f32(value);
    Ok(())
}

/// Writes text as a string.
pub fn string(text: &str, out: &mut RustExpr) -> Result<(), String> {
    out.str(text);
    Ok(())
}

static WIDTH: [PropertyInfo; 1] = [PropertyInfo::new("Width", "width", "f32").with_literal(number)];
static MARGIN: [PropertyInfo; 1] =
    [PropertyInfo::new("Margin", "margin", "f32").with_literal(number)];
static LAYOUT: [PropertyGroupInfo; 1] = [PropertyGroupInfo {
    field: "layout",
    properties: &MARGIN,
    methods: "test_ui::layout::LayoutMethods",
}];
static PANEL_EVENTS: [EventInfo; 1] = [EventInfo {
    name: "Click",
    args_type: "test_ui::ClickArgs",
}];

/// The property `Text`, written as a string.
pub static TEXT: [PropertyInfo; 1] =
    [PropertyInfo::new("Text", "text", "String").with_literal(string)];

/// Takes any number of children; has `Width`, the group `layout` with `Margin`, and the event
/// `Click`.
pub static PANEL: TypeInfo = info("Panel", "test_ui::panel::Panel")
    .with_content(ContentInfo::Collection {
        field: "children",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    })
    .with_properties(&WIDTH)
    .with_groups(&LAYOUT)
    .with_events(&PANEL_EVENTS);

/// Accepts null for an own, group, and attached property and can host a view's code type.
pub static OPTIONS: TypeInfo = info("Options", "test_ui::Options")
    .with_properties(&[PropertyInfo::new("Width", "width", "Option<f32>")
        .with_nullable()
        .with_value_type_id(TypeId::of::<f32>)])
    .with_groups(&[PropertyGroupInfo {
        field: "layout",
        properties: &[PropertyInfo::new("Margin", "margin", "Option<f32>")
            .with_nullable()
            .with_value_type_id(TypeId::of::<f32>)],
        methods: "test_ui::layout::LayoutMethods",
    }])
    .with_attached_properties(&[AttachedPropertyInfo::new(
        "Limit",
        "Option<f32>",
        AttachedTarget::Any,
    )
    .with_nullable()
    .with_value_type_id(TypeId::of::<f32>)])
    .with_code_type_root(true);

/// Takes one child; has the group `layout` with `Margin`; a view's code type can take its place
/// at the root.
pub static HOST: TypeInfo = info("Host", "test_ui::host::Host")
    .with_content(ContentInfo::Collection {
        field: "child",
        method: Some(ContentMethod::Child),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    })
    .with_groups(&LAYOUT)
    .with_code_type_root(true);

/// Its content sets `Text`, whitespace collapsed.
pub static LABEL: TypeInfo = info("Label", "test_ui::label::Label")
    .with_content(ContentInfo::Property(PropertyRef {
        group: None,
        info: &TEXT[0],
    }))
    .with_properties(&TEXT);

/// A view's file, `view.ui`, empty: a source the spans below can point into.
pub fn file() -> SourceId {
    SourceMap::new().add("view.ui", "")
}

/// The bytes `start..end` of `file`.
pub fn span(file: SourceId, start: usize, end: usize) -> Span {
    Span::new(file, start, end)
}

/// An element of type `info` written at `at`, its type's name at `at + 1`.
pub fn element(
    file: SourceId,
    info: &'static TypeInfo,
    at: usize,
    members: Vec<Member>,
) -> Element {
    Element {
        ty: Ok(TypeUse {
            info,
            module: None,
            span: span(file, at + 1, at + 2),
        }),
        span: span(file, at, at + 1),
        members,
    }
}

/// An element at `at` whose type `Gauge` wasn't found, reported at `at + 1`.
pub fn unknown(file: SourceId, at: usize, members: Vec<Member>) -> Element {
    Element {
        ty: Err(Diagnostic::error(span(file, at + 1, at + 2), "no type `Gauge`").into()),
        span: span(file, at, at + 1),
        members,
    }
}

/// The property `name` named at `at`, set to `value` at `at + 1`.
pub fn property(file: SourceId, name: &str, at: usize, value: &str) -> Member {
    assignment(file, None, name, at, |span| text_value(span, value))
}

/// A property at `at` that holds elements in written order.
pub fn property_elements(file: SourceId, name: &str, at: usize, elements: Vec<Element>) -> Member {
    Member::Property {
        name: name.to_owned(),
        span: span(file, at, at + 1),
        value: Ok(PropertyValue::Elements {
            elements,
            span: span(file, at + 1, at + 2),
        }),
    }
}

/// The name `text` at `at`.
pub fn name(file: SourceId, text: &str, at: usize) -> Member {
    Member::Name(Ok(Text {
        text: text.to_owned(),
        span: span(file, at, at + 1),
    }))
}

/// The code type `path` at `at`.
pub fn code_type(file: SourceId, path: &str, at: usize) -> Member {
    Member::CodeType(Ok(Text {
        text: path.to_owned(),
        span: span(file, at, at + 1),
    }))
}

/// The field visibility `text` at `at`.
pub fn visibility(file: SourceId, text: &str, at: usize) -> Member {
    Member::FieldVisibility(Ok(Text {
        text: text.to_owned(),
        span: span(file, at, at + 1),
    }))
}

/// The attached property `owner.name` named at `at`, set to `value` at `at + 1`.
pub fn attached(
    file: SourceId,
    owner: &'static TypeInfo,
    name: &str,
    at: usize,
    value: &str,
) -> Member {
    assignment(file, Some(owner), name, at, |span| text_value(span, value))
}

/// An ordinary or attached property named at `at`, set to null at `at + 1`.
pub fn null(file: SourceId, owner: Option<&'static TypeInfo>, name: &str, at: usize) -> Member {
    assignment(file, owner, name, at, |span| Value::Null { span })
}

/// An ordinary or attached property named at `at`, set from the item `info`.
pub fn static_item(
    file: SourceId,
    owner: Option<&'static TypeInfo>,
    name: &str,
    at: usize,
    info: &'static StaticInfo,
) -> Member {
    assignment(file, owner, name, at, |span| {
        Value::Static(StaticUse { info, span })
    })
}

/// A literal assignment at `span`.
fn text_value(span: Span, text: &str) -> Value {
    Value::Text(Text {
        text: text.to_owned(),
        span,
    })
}

/// A property assignment with its name and value at consecutive bytes.
fn assignment(
    file: SourceId,
    owner: Option<&'static TypeInfo>,
    name: &str,
    at: usize,
    build: impl FnOnce(Span) -> Value,
) -> Member {
    let name = name.to_owned();
    let value = Ok(PropertyValue::Value(build(span(file, at + 1, at + 2))));
    let span = span(file, at, at + 1);
    match owner {
        Some(info) => Member::Attached {
            owner: Ok(TypeUse {
                info,
                module: None,
                span,
            }),
            name,
            span,
            value,
        },
        None => Member::Property { name, span, value },
    }
}

/// Content starting at `at`.
pub fn content(file: SourceId, at: usize, nodes: Vec<Content>) -> Member {
    Member::Content {
        span: span(file, at, at + 1),
        nodes,
    }
}

/// Content of `elements`, starting at `at`.
pub fn children(file: SourceId, at: usize, elements: Vec<Element>) -> Member {
    content(
        file,
        at,
        elements.into_iter().map(Content::Element).collect(),
    )
}

/// Text at `at`, the same after the whitespace rules as written.
pub fn text(file: SourceId, text: &str, at: usize) -> Content {
    Content::Text {
        text: text.to_owned(),
        raw: text.to_owned(),
        span: span(file, at, at + 1),
    }
}

/// Each diagnostic's message and where it starts.
pub fn reported(diagnostics: &Diagnostics) -> Vec<(String, usize)> {
    diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.clone(), diagnostic.span.start))
        .collect()
}

/// `(message, at)` as [`reported`] lists it.
pub fn at(message: &str, at: usize) -> (String, usize) {
    (message.to_owned(), at)
}

/// The crates the test languages name.
pub const CRATES: [&str; 1] = ["test_ui"];

/// A language whose reader returns the document `build` makes for the file, and which names the
/// crate `test_ui`.
pub struct Built<F>(pub F);

impl<F> std::fmt::Debug for Built<F> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Built")
    }
}

impl<F> Language for Built<F>
where
    F: Fn(SourceId) -> Document,
{
    fn read(
        &self,
        _sources: &SourceMap,
        file: SourceId,
        _registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        (Some(self.0(file)), Diagnostics::new())
    }

    fn crates(&self) -> Vec<&str> {
        CRATES.to_vec()
    }
}

/// The error the test languages that fail report: `expected an element` at the file's start.
fn read_error(file: SourceId) -> Diagnostics {
    Diagnostic::error(Span::new(file, 0, 0), "expected an element").into()
}

/// A language whose reader returns the document `build` makes for the file together with an error
/// at the file's start, as `Language::read` allows.
pub struct Faulty<F>(pub F);

impl<F> std::fmt::Debug for Faulty<F> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Faulty")
    }
}

impl<F> Language for Faulty<F>
where
    F: Fn(SourceId) -> Document,
{
    fn read(
        &self,
        _sources: &SourceMap,
        file: SourceId,
        _registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        (Some(self.0(file)), read_error(file))
    }

    fn crates(&self) -> Vec<&str> {
        CRATES.to_vec()
    }
}

/// A language that can't read its files: no document, and two errors out of source order, at byte
/// 4 and then at the file's start.
#[derive(Debug)]
pub struct Unreadable;

impl Language for Unreadable {
    fn read(
        &self,
        _sources: &SourceMap,
        file: SourceId,
        _registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        let mut diagnostics: Diagnostics =
            Diagnostic::error(Span::new(file, 4, 4), "expected `>`").into();
        diagnostics.extend(read_error(file));
        (None, diagnostics)
    }

    fn crates(&self) -> Vec<&str> {
        CRATES.to_vec()
    }
}

/// A language that reads no document and reports nothing, against `Language::read`'s contract.
#[derive(Debug)]
pub struct Silent;

impl Language for Silent {
    fn read(
        &self,
        _sources: &SourceMap,
        _file: SourceId,
        _registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        (None, Diagnostics::new())
    }

    fn crates(&self) -> Vec<&str> {
        CRATES.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_core::property::PropertyVisitor;
    use pretty_assertions::assert_eq;

    /// An object with no properties, to hand the stubs something to refuse.
    #[derive(Debug)]
    struct Bare;

    impl Object for Bare {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }

    // A parsed ticket names its constructor in the testing module.
    #[test]
    fn ticket_writes_its_rust_path() {
        let mut out = RustExpr::new();
        let ticket = "one".parse::<Ticket>().expect("a ticket");
        artic_core::ToRust::to_rust(&ticket, &mut out);
        assert_eq!(out.as_str(), "::artic_view::testing::Ticket");
    }

    // The stub that reads a node panics: a test that reaches it built a tree it says it doesn't.
    #[test]
    #[should_panic(expected = "these tests never read a node")]
    fn no_object_panics() {
        no_object(&Bare);
    }

    // The stub that creates a node panics: a test that reaches it built a tree it says it doesn't.
    #[test]
    #[should_panic(expected = "these tests never create a node")]
    fn new_node_panics() {
        new_node(&mut UiTree::new());
    }

    // The stub that adds a child panics: a test that reaches it built a tree it says it doesn't.
    #[test]
    #[should_panic(expected = "these tests never add a child")]
    fn add_child_panics() {
        let mut tree = UiTree::new();
        let (parent, child) = (tree.alloc(Box::new(Bare)), tree.alloc(Box::new(Bare)));
        let _ = add_child(&mut tree, parent, child);
    }

    // The stub that adds children panics: a test that reaches it built a tree it says it doesn't.
    #[test]
    #[should_panic(expected = "these tests never add children")]
    fn add_children_panics() {
        let mut tree = UiTree::new();
        let parent = tree.alloc(Box::new(Bare));
        let children = [tree.alloc(Box::new(Bare)), tree.alloc(Box::new(Bare))];
        let _ = add_children(&mut tree, parent, &children);
    }

    static BARE: TypeInfo = info("Bare", "test_ui::bare::Bare");

    // `info` called at run time gives the descriptor a static built with it holds: a creatable node
    // type with nothing else set.
    #[test]
    fn info_at_run_time_matches_its_static() {
        let built = info(BARE.name, BARE.rust_path);

        assert_eq!(format!("{built:?}"), format!("{BARE:?}"));
        assert!(built.new.is_some());
        assert!(built.content.is_none());
    }

    /// The text a member holds, or a panic naming the member it got.
    fn text_of(member: Member) -> Text {
        match member {
            Member::Name(Ok(text))
            | Member::CodeType(Ok(text))
            | Member::FieldVisibility(Ok(text)) => text,
            other => panic!("expected a member holding text, got {other:?}"),
        }
    }

    // An element written at 10 spans byte 10, and its type's name byte 11.
    #[test]
    fn element_spans_its_start_and_its_type_name_after_it() {
        let file = file();
        let built = element(file, &PANEL, 10, Vec::new());

        assert_eq!(built.span, Span::new(file, 10, 11));
        assert_eq!(
            built.ty.expect("a found type").span,
            Span::new(file, 11, 12)
        );
    }

    // An unknown element written at 10 spans byte 10, and its missing type is reported at byte 11.
    #[test]
    fn unknown_spans_its_start_and_reports_its_type_after_it() {
        let file = file();
        let built = unknown(file, 10, Vec::new());

        assert_eq!(built.span, Span::new(file, 10, 11));
        let problem = built.ty.expect_err("a type that wasn't found");
        assert_eq!(problem.diagnostic.span, Span::new(file, 11, 12));
        assert_eq!(problem.diagnostic.message, "no type `Gauge`");
    }

    // A property named at 10 spans byte 10, and its value byte 11.
    #[test]
    fn property_spans_its_name_and_its_value_after_it() {
        let file = file();
        let Member::Property { name, span, value } = property(file, "Width", 10, "4") else {
            panic!("expected a property");
        };

        assert_eq!(name, "Width");
        assert_eq!(span, Span::new(file, 10, 11));
        let expected = Value::Text(Text {
            text: "4".to_owned(),
            span: Span::new(file, 11, 12),
        });
        assert!(matches!(value, Ok(PropertyValue::Value(text)) if text == expected));
    }

    // A property of elements named at 10 spans byte 10, and its elements byte 11.
    #[test]
    fn property_elements_span_their_name_and_their_elements_after_it() {
        let file = file();
        let built = property_elements(file, "Items", 10, vec![]);

        assert!(matches!(
            built,
            Member::Property {
                span,
                value: Ok(PropertyValue::Elements { span: inner, .. }),
                ..
            } if span == Span::new(file, 10, 11) && inner == Span::new(file, 11, 12)
        ));
    }

    // An attached property named at 10 spans byte 10 with its owner, and its value byte 11.
    #[test]
    fn attached_spans_its_name_and_its_value_after_it() {
        let file = file();
        let Member::Attached {
            owner,
            name,
            span,
            value,
        } = attached(file, &PANEL, "Dock", 10, "Left")
        else {
            panic!("expected an attached property");
        };

        let owner = owner.expect("a found owner");
        assert!(std::ptr::eq(owner.info, &PANEL));
        assert_eq!(
            (owner.span, name.as_str(), span),
            (Span::new(file, 10, 11), "Dock", Span::new(file, 10, 11))
        );
        assert_eq!(value.expect("a value").span(), Span::new(file, 11, 12));
    }

    // Children written at 10 are content starting at byte 10 that holds each element, in order.
    #[test]
    fn children_are_content_of_the_elements_in_order() {
        let file = file();
        let Member::Content { span, nodes } = children(
            file,
            10,
            vec![
                element(file, &LABEL, 20, Vec::new()),
                unknown(file, 30, Vec::new()),
            ],
        ) else {
            panic!("expected content");
        };

        assert_eq!(span, Span::new(file, 10, 11));
        let starts: Vec<usize> = nodes
            .iter()
            .map(|node| match node {
                Content::Element(element) => element.span.start,
                other => panic!("expected an element, got {other:?}"),
            })
            .collect();
        assert_eq!(starts, [20, 30]);
    }

    // Text written at 10 spans byte 10 and is written as it reads.
    #[test]
    fn text_is_written_as_it_reads() {
        let file = file();
        let Content::Text { text, raw, span } = text(file, "Hi", 10) else {
            panic!("expected text");
        };

        assert_eq!(
            (text.as_str(), raw.as_str(), span),
            ("Hi", "Hi", Span::new(file, 10, 11))
        );
    }

    // The built language reads the document its function makes for the file, reports nothing and
    // names `test_ui`.
    #[test]
    fn built_reads_the_document_it_makes() {
        let mut sources = SourceMap::new();
        let file = sources.add("view.view", "");
        let language = Built(|file| Document {
            root: element(file, &PANEL, 3, Vec::new()),
        });
        let registry = Registry::from_types(&[]).expect("no types, no duplicates");

        let (document, diagnostics) = language.read(&sources, file, &registry);

        assert_eq!(
            document.expect("a document").root.span,
            Span::new(file, 3, 4)
        );
        assert!(diagnostics.is_empty());
        assert_eq!(language.crates(), ["test_ui"]);
        assert_eq!(format!("{language:?}"), "Built");
    }

    // The faulty language reads the document its function makes for the file, reports one error at
    // the file's start and names `test_ui`.
    #[test]
    fn faulty_reads_the_document_it_makes_with_an_error() {
        let mut sources = SourceMap::new();
        let file = sources.add("view.view", "");
        let language = Faulty(|file| Document {
            root: element(file, &PANEL, 3, Vec::new()),
        });
        let registry = Registry::from_types(&[]).expect("no types, no duplicates");

        let (document, diagnostics) = language.read(&sources, file, &registry);

        assert_eq!(
            document.expect("a document").root.span,
            Span::new(file, 3, 4)
        );
        assert_eq!(reported(&diagnostics), [at("expected an element", 0)]);
        assert_eq!(language.crates(), ["test_ui"]);
        assert_eq!(format!("{language:?}"), "Faulty");
    }

    // The unreadable language reads no document and reports two errors out of source order; the
    // silent one reads none and reports nothing. Both name `test_ui`.
    #[test]
    fn unreadable_and_silent_read_no_document() {
        let mut sources = SourceMap::new();
        let file = sources.add("view.view", "");
        let registry = Registry::from_types(&[]).expect("no types, no duplicates");

        let (document, diagnostics) = Unreadable.read(&sources, file, &registry);
        assert!(document.is_none());
        assert_eq!(
            reported(&diagnostics),
            [at("expected `>`", 4), at("expected an element", 0)]
        );
        assert_eq!(Unreadable.crates(), ["test_ui"]);

        let (document, diagnostics) = Silent.read(&sources, file, &registry);
        assert!(document.is_none());
        assert!(diagnostics.is_empty());
        assert_eq!(Silent.crates(), ["test_ui"]);
    }

    // Each diagnostic is listed by its message and where it starts, in order.
    #[test]
    fn reported_lists_each_message_and_start() {
        let file = file();
        let mut diagnostics = Diagnostics::new();
        diagnostics.extend([
            Diagnostic::error(Span::new(file, 7, 9), "second"),
            Diagnostic::error(Span::new(file, 2, 3), "first"),
        ]);

        assert_eq!(reported(&diagnostics), [at("second", 7), at("first", 2)]);
        assert_eq!(at("first", 2), ("first".to_owned(), 2));
    }

    // A name, a code type and a field visibility written at 10 each span byte 10.
    #[test]
    fn text_members_span_the_byte_they_are_written_at() {
        let file = file();
        let at = |text: &str| Text {
            text: text.to_owned(),
            span: Span::new(file, 10, 11),
        };

        assert_eq!(text_of(name(file, "panel", 10)), at("panel"));
        assert_eq!(text_of(code_type(file, "app::View", 10)), at("app::View"));
        assert_eq!(
            text_of(visibility(file, "pub(crate)", 10)),
            at("pub(crate)")
        );
    }
}
