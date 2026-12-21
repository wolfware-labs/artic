//! Hand-built documents over hand-built types, as a language's front end would read them.

use artic_diagnostics::{CappedDiagnostics, Diagnostic, Diagnostics, SourceId};
use artic_registry::{
    AttachedPropertyInfo, AttachedTarget, ContentInfo, ContentMethod, PropertyRef, TypeInfo,
    TypeKind, Whitespace,
};
use artic_view::document::{Content, Element, Member, Problem};
use artic_view::testing::{LABEL, TEXT, add_child, add_children, from_view, info, no_object, span};
use artic_view::{CheckedView, Document};

/// Checks a document and returns all its problems in source order.
pub fn check(document: &Document) -> (CheckedView, Diagnostics) {
    let mut diagnostics = CappedDiagnostics::new(usize::MAX);
    let view = artic_view::check(document, &mut diagnostics);
    (view, diagnostics.finish())
}

/// Takes one child.
pub static FRAME: TypeInfo =
    info("Frame", "test_ui::Frame").with_content(ContentInfo::Collection {
        field: "child",
        method: Some(ContentMethod::Child),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    });

/// Its content sets `Text`; its whitespace is significant.
pub static CODE: TypeInfo = info("Code", "test_ui::Code")
    .with_content(ContentInfo::Property(PropertyRef {
        group: None,
        info: &TEXT[0],
    }))
    .with_properties(&TEXT)
    .with_whitespace(Whitespace::Significant);

/// Takes any number of children, and text as `Code` elements; its whitespace is significant.
pub static PARAGRAPH: TypeInfo = info("Paragraph", "test_ui::Paragraph")
    .with_content(ContentInfo::Collection {
        field: "inlines",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || Some(&CODE),
        add_child,
        add_children,
    })
    .with_whitespace(Whitespace::Significant);

/// Takes any number of children, and names `Image`, which has no content property, for its text;
/// its whitespace is significant.
pub static SHELF: TypeInfo = info("Shelf", "test_ui::Shelf")
    .with_content(ContentInfo::Collection {
        field: "items",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || Some(&IMAGE),
        add_child,
        add_children,
    })
    .with_whitespace(Whitespace::Significant);

/// Its content sets `Text`, but it can't be created from markup.
pub static DRAFT: TypeInfo = TypeInfo::node("Draft", "test_ui::Draft", no_object)
    .with_content(ContentInfo::Property(PropertyRef {
        group: None,
        info: &TEXT[0],
    }))
    .with_properties(&TEXT);

/// Takes any number of children, and names `Draft`, which markup can't create, for its text.
pub static PINBOARD: TypeInfo =
    info("Pinboard", "test_ui::Pinboard").with_content(ContentInfo::Collection {
        field: "notes",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || Some(&DRAFT),
        add_child,
        add_children,
    });

static GALLERY_TAKES: [&TypeInfo; 1] = [&IMAGE];

/// Takes only `Image`s, and names `Label`, which it doesn't take, for its text.
pub static GALLERY: TypeInfo =
    info("Gallery", "test_ui::Gallery").with_content(ContentInfo::Collection {
        field: "images",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || Some(&GALLERY_TAKES),
        convert_items: false,
        text_wrapper: || Some(&LABEL),
        add_child,
        add_children,
    });

static RACK_ATTACHED: [AttachedPropertyInfo; 2] = [
    AttachedPropertyInfo::new("Slot", "usize", AttachedTarget::ChildrenOfOwner),
    AttachedPropertyInfo::new("Tag", "String", AttachedTarget::Any),
];

/// Takes any number of children, and owns `Rack.Slot`, only for them, and `Rack.Tag`, for any
/// element.
pub static RACK: TypeInfo = info("Rack", "test_ui::Rack")
    .with_content(ContentInfo::Collection {
        field: "slots",
        method: Some(ContentMethod::Children),
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    })
    .with_attached_properties(&RACK_ATTACHED);

/// Its content sets `Text`; a view's code type can take its place at the root.
pub static CAPTION: TypeInfo = info("Caption", "test_ui::Caption")
    .with_content(ContentInfo::Property(PropertyRef {
        group: None,
        info: &TEXT[0],
    }))
    .with_properties(&TEXT)
    .with_code_type_root(true);

/// A node marked as a code type root even though its collection takes values.
pub static BAG: TypeInfo = info("Bag", "test_ui::Bag")
    .with_content(ContentInfo::Collection {
        field: "items",
        method: None,
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    })
    .with_code_type_root(true);

/// A view's code type: it takes no content and is built from its view, so it can't be created
/// from markup.
pub static LOGIN: TypeInfo =
    TypeInfo::node("Login", "test_ui::Login", no_object).with_from_view(from_view);

/// Takes no content and has a required field, so it can't be created from markup.
pub static SESSION: TypeInfo = TypeInfo::node("Session", "test_ui::Session", no_object);

/// A value: staged only while its members are set, never a node of the tree.
pub static TINT: TypeInfo = info("Tint", "test_ui::Tint").with_kind(TypeKind::Value);

/// Takes no content.
pub static IMAGE: TypeInfo = info("Image", "test_ui::Image");

/// A node whose collection accepts any value type.
pub static STOPS: TypeInfo =
    info("Stops", "test_ui::Stops").with_content(ContentInfo::Collection {
        field: "stops",
        method: None,
        max: None,
        takes: || None,
        convert_items: false,
        text_wrapper: || None,
        add_child,
        add_children,
    });

/// An element at `at` in an undeclared namespace, a problem reported once per view.
pub fn undeclared(file: SourceId, at: usize) -> Element {
    Element {
        ty: Err(Problem::once(
            "namespace:https://example.com/ui",
            Diagnostic::error(
                span(file, at + 1, at + 2),
                "no namespace `https://example.com/ui`",
            ),
        )),
        span: span(file, at, at + 1),
        members: Vec::new(),
    }
}

/// The property `name` named at `at`, whose value is `message`'s problem at `at + 1`.
pub fn property_problem(file: SourceId, name: &str, at: usize, message: &str) -> Member {
    Member::Property {
        name: name.to_owned(),
        span: span(file, at, at + 1),
        value: Err(Diagnostic::error(span(file, at + 1, at + 2), message).into()),
    }
}

/// A member the document can't hold yet, reported at `at`.
pub fn unsupported(file: SourceId, at: usize) -> Member {
    Member::Unsupported(
        Diagnostic::error(span(file, at, at + 1), "resource keys come with #111").into(),
    )
}

/// Indentation between elements: blank after the whitespace rules.
pub fn blank(file: SourceId, at: usize) -> Content {
    Content::Text {
        text: String::new(),
        raw: "\n  ".to_owned(),
        span: span(file, at, at + 1),
    }
}
