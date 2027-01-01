//! A view as its language wrote it: types looked up, members not yet checked.
//!
//! A front end builds it, and so can a test. `Element` here is the document's element; code that
//! also uses `artic_element::Element` names this one through the module.

use artic_diagnostics::{Diagnostic, Span};
use artic_registry::{StaticInfo, TypeInfo};
use std::sync::Arc;

/// A view as its language wrote it: types looked up, members not yet checked.
#[derive(Debug, Clone)]
pub struct Document {
    /// The view's root element.
    pub root: Element,
}

/// An element of the view.
#[derive(Debug, Clone)]
pub struct Element {
    /// The element's type, or what the checker reports if it reaches the element.
    pub ty: Result<TypeUse, Problem>,
    /// Where the element is written.
    pub span: Span,
    /// Its members, in the language's member order, such as attributes, then properties written
    /// as elements, then the content.
    pub members: Vec<Member>,
}

/// A type an element uses, and where the document reached it.
#[derive(Debug, Clone)]
pub struct TypeUse {
    /// The type's descriptor.
    pub info: &'static TypeInfo,
    /// The module the document named the type in, such as `artic_controls::border`, or `None` when
    /// the type is reached at its crate's root.
    pub module: Option<Arc<str>>,
    /// Where the type's name is written.
    pub span: Span,
}

/// One member of an element.
#[derive(Debug, Clone)]
pub enum Member {
    /// A property set to a value.
    Property {
        /// The property's name as written.
        name: String,
        /// Where the member is named: an unknown property is reported here.
        span: Span,
        /// The value, or what the checker reports once it finds the property.
        value: Result<PropertyValue, Problem>,
    },
    /// An attached property set to a value, such as `Grid.Row`.
    Attached {
        /// The type that owns the property, or what the checker reports when it isn't found.
        owner: Result<TypeUse, Problem>,
        /// The property's name after the owner, such as `Row`.
        name: String,
        /// Where the member is named: an unknown or misplaced property is reported here.
        span: Span,
        /// The value, or what the checker reports once it finds the property.
        value: Result<PropertyValue, Problem>,
    },
    /// The name the view's code reaches the element by.
    Name(Result<Text, Problem>),
    /// The Rust type the view's code is, such as `app::views::login::LoginView`: written on the
    /// root, it takes the root's place.
    CodeType(Result<Text, Problem>),
    /// The visibility of the field the element's name gives, such as `pub(crate)`.
    FieldVisibility(Result<Text, Problem>),
    /// What is written directly inside the element, every node kept, blank text included.
    Content {
        /// From the first node to the last: the span a content property's text is set at.
        span: Span,
        /// The nodes, in order.
        nodes: Vec<Content>,
    },
    /// A member the document can't hold yet, reported whenever the checker reaches the element.
    Unsupported(Problem),
}

/// Something written directly inside an element.
#[derive(Debug, Clone)]
pub enum Content {
    /// Text.
    Text {
        /// The text after the language's whitespace rules; empty for blank text.
        text: String,
        /// The text as written. Blank text written between two elements of a type whose whitespace
        /// is significant counts as one space.
        raw: String,
        /// Where it is written, from its first character that isn't whitespace by the language's
        /// rules: where its visible text starts. An empty span at its end for blank text.
        span: Span,
    },
    /// A child element.
    Element(Element),
    /// A node the document can't hold yet, reported if the checker reads the content as text.
    Unsupported(Problem),
}

/// What a language read as the value of a property.
#[derive(Debug, Clone)]
pub enum PropertyValue {
    /// A scalar the back end can set directly.
    Value(Value),
    /// One or more elements written in a property member.
    Elements {
        /// The elements in written order.
        elements: Vec<Element>,
        /// Where the value is written.
        span: Span,
    },
}

impl PropertyValue {
    /// Where the value is written.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Value(value) => value.span(),
            Self::Elements { span, .. } => *span,
        }
    }
}

/// A resolved static item and the span of the expression that names it.
#[derive(Debug, Clone)]
pub struct StaticUse {
    /// The registered item's descriptor.
    pub info: &'static StaticInfo,
    /// Where the item is used.
    pub span: Span,
}

impl PartialEq for StaticUse {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.info, other.info) && self.span == other.span
    }
}

impl Eq for StaticUse {}

/// A scalar assigned to an ordinary or attached property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// Text that the property's declared type converts.
    Text(Text),
    /// A clone of a registered item.
    Static(StaticUse),
    /// An explicit null at its source span.
    Null {
        /// Where the null was written.
        span: Span,
    },
}

impl Value {
    /// Where the value is written.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Text(text) => text.span,
            Self::Static(item) => item.span,
            Self::Null { span } => *span,
        }
    }
}

/// Text with the span it was written at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// The text.
    pub text: String,
    /// Where it is written.
    pub span: Span,
}

/// A problem a front end found, which the checker reports if it reaches it.
#[derive(Debug, Clone)]
pub struct Problem {
    /// What to report.
    pub diagnostic: Box<Diagnostic>,
    /// A key reported only once per view, at the first use the checker reaches, prefixed by its
    /// kind, such as `namespace:` and the URI of an undeclared namespace.
    pub once: Option<Arc<str>>,
}

impl Problem {
    /// A problem reported wherever the checker reaches it.
    #[must_use]
    pub fn new(diagnostic: Diagnostic) -> Problem {
        Problem {
            diagnostic: Box::new(diagnostic),
            once: None,
        }
    }

    /// A problem reported only at the first use of `key` the checker reaches.
    #[must_use]
    pub fn once(key: impl Into<Arc<str>>, diagnostic: Diagnostic) -> Problem {
        Problem {
            diagnostic: Box::new(diagnostic),
            once: Some(key.into()),
        }
    }
}

impl From<Diagnostic> for Problem {
    fn from(diagnostic: Diagnostic) -> Problem {
        Problem::new(diagnostic)
    }
}
