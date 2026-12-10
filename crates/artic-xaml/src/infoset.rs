//! The XAML infoset: the tree both XAML back ends read, with no trace of XML syntax.
//!
//! An infoset keeps what the markup means and forgets how it was written: `Content="Hi"`,
//! `<Button.Content>Hi</Button.Content>` and `<Button>Hi</Button>` all become an object with one
//! member holding the text. Every piece keeps the [`Span`] it came from, so later stages can point
//! at it. Type references carry the namespace their prefix stands for, but turning them into Rust
//! types needs the registry, which this crate doesn't depend on.

use artic_diagnostics::{SourceId, Span};
use std::fmt;

/// A parsed XAML file.
#[derive(Debug, Clone, PartialEq)]
pub struct XamlDocument {
    /// The file, in the [`SourceMap`](artic_diagnostics::SourceMap) it was parsed from.
    pub source: SourceId,
    /// The root element, always an [`XamlNode::Object`].
    pub root: XamlNode,
}

/// One node of the infoset.
#[derive(Debug, Clone, PartialEq)]
pub enum XamlNode {
    /// An object element, such as `<Button Width="100"/>`: "create a `Button`".
    Object {
        /// The element's type, unresolved.
        ty: TypeRef,
        /// The object's members: attributes in order, then property elements in order, then the
        /// content, if any, as one member.
        members: Vec<Member>,
        /// The namespace prefixes this element declares with `xmlns` attributes.
        namespaces: Vec<NamespaceDecl>,
        /// The whole element, from `<` to its end tag.
        span: Span,
    },
    /// Text: an attribute value, or text and CDATA inside an element, with entities decoded.
    Value {
        /// The text. For text inside an element, after whitespace normalization: the default rules,
        /// unless `xml:space="preserve"` is in effect; whitespace-only text is then empty, which
        /// adds nothing. For an attribute value, the same as `raw`.
        text: String,
        /// The text with its whitespace as written, which tells blank text that was written from
        /// none.
        raw: String,
        /// Where it was written; its length can differ from `text`'s when entities were decoded.
        span: Span,
        /// Where its first character that isn't XML whitespace was written, to its end: where its
        /// visible text starts. An empty span at its end for blank text, and the same as `span` for
        /// an attribute value.
        trimmed: Span,
    },
    /// A markup extension, such as `{Binding Name}`: an attribute value, or an argument, that
    /// starts with `{`. A value that starts with the `{}` escape is a [`XamlNode::Value`] instead.
    MarkupExtension {
        /// The extension's type, unresolved.
        ty: TypeRef,
        /// Arguments given by position.
        positional: Vec<XamlNode>,
        /// Arguments given by name, such as `Mode=TwoWay`. Each sets a property of the extension,
        /// so it's a [`Member`] like an attribute: a [`MemberKey::Property`] key spanning the name,
        /// and one value.
        named: Vec<Member>,
        /// The whole extension, braces included.
        span: Span,
    },
}

impl XamlNode {
    /// A value whose whitespace isn't normalized, such as an attribute value: `text` and `raw` are
    /// the same.
    pub(crate) fn value(text: String, span: Span) -> XamlNode {
        XamlNode::text(text, span, span.start)
    }

    /// A text node whose visible text, past its leading XML whitespace, starts at byte `visible`.
    pub(crate) fn text(text: String, span: Span, visible: usize) -> XamlNode {
        XamlNode::Value {
            raw: text.clone(),
            text,
            span,
            trimmed: Span::new(span.source, visible.min(span.end), span.end),
        }
    }

    /// Where the node was written.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            XamlNode::Object { span, .. }
            | XamlNode::Value { span, .. }
            | XamlNode::MarkupExtension { span, .. } => *span,
        }
    }
}

/// One member of an object: which member, and the nodes it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// Which member.
    pub key: MemberKey,
    /// What it holds, in document order: one value for an attribute, any number of nodes for a
    /// property element or for content.
    pub value: Vec<XamlNode>,
    /// Where the member is named: the attribute's name, or the property element's start tag. For
    /// content, the content itself.
    pub span: Span,
}

/// Which member of an object a [`Member`] sets.
#[derive(Debug, Clone, PartialEq)]
pub enum MemberKey {
    /// A property of the object's own type written without an owner, such as `Width`.
    Property(String),
    /// A dotted member, `Owner.Name`: a property `Owner` owns, set on this object, such as
    /// `Grid.Row`. When `Owner` is the object's own type, a back end reads it as the object's
    /// property if the type has one of that name, as `<Border.Background>` is, since only the
    /// registry knows; otherwise it stays attached, as `Grid.Row` on a `Grid` is.
    Attached {
        /// The type that declares the property, unresolved.
        owner: TypeRef,
        /// The property's name.
        name: String,
    },
    /// An instruction to the XAML processor rather than a property, such as `x:Name`.
    Directive(Directive),
    /// Text and child objects written directly inside the element, in document order.
    Content,
    /// Children of a collection. The parser never produces it: whether content goes into a
    /// collection depends on the registry, so the back ends decide.
    Items,
}

/// An `x:` directive.
///
/// An attribute is a directive when its prefix stands for [`XamlNamespace::Markup`], whatever the
/// prefix is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directive {
    /// `x:Name`
    Name,
    /// `x:Key`
    Key,
    /// `x:Class`
    Class,
    /// `x:DataType`
    DataType,
    /// `x:Uid`
    Uid,
    /// `x:FieldModifier`
    FieldModifier,
}

impl Directive {
    /// Every directive, in the order the spec lists them.
    pub const ALL: [Directive; 6] = [
        Directive::Name,
        Directive::Key,
        Directive::Class,
        Directive::DataType,
        Directive::Uid,
        Directive::FieldModifier,
    ];

    /// The name it's written with after the markup prefix, such as `Name` for `x:Name`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Directive::Name => "Name",
            Directive::Key => "Key",
            Directive::Class => "Class",
            Directive::DataType => "DataType",
            Directive::Uid => "Uid",
            Directive::FieldModifier => "FieldModifier",
        }
    }

    /// The directive written as `name` after the markup prefix, if `name` is one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Directive> {
        Directive::ALL
            .into_iter()
            .find(|directive| directive.name() == name)
    }
}

/// A type of the markup namespace: a markup extension, or an XAML 2009 primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkupType {
    /// `x:Type`
    Type,
    /// `x:Static`
    Static,
    /// `x:Null`
    Null,
    /// `x:String`
    String,
    /// `x:Int32`
    Int32,
    /// `x:Double`
    Double,
    /// `x:Boolean`
    Boolean,
}

impl MarkupType {
    /// Every markup type, in the order the spec lists them.
    pub const ALL: [MarkupType; 7] = [
        MarkupType::Type,
        MarkupType::Static,
        MarkupType::Null,
        MarkupType::String,
        MarkupType::Int32,
        MarkupType::Double,
        MarkupType::Boolean,
    ];

    /// The name it's written with after the markup prefix, such as `Null` for `x:Null`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            MarkupType::Type => "Type",
            MarkupType::Static => "Static",
            MarkupType::Null => "Null",
            MarkupType::String => "String",
            MarkupType::Int32 => "Int32",
            MarkupType::Double => "Double",
            MarkupType::Boolean => "Boolean",
        }
    }

    /// The markup type written as `name` after the markup prefix, if `name` is one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<MarkupType> {
        MarkupType::ALL
            .into_iter()
            .find(|markup| markup.name() == name)
    }

    /// Whether it's written as a markup extension, like `{x:Null}`, rather than as an element, like
    /// `<x:String>`.
    #[must_use]
    pub fn is_markup_extension(self) -> bool {
        matches!(
            self,
            MarkupType::Type | MarkupType::Static | MarkupType::Null
        )
    }
}

/// A type named in markup, with its namespace resolved but not yet resolved to a Rust type.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeRef {
    /// The namespace prefix as written, such as `local` in `local:Gauge`, or `None` for the default
    /// namespace.
    pub prefix: Option<String>,
    /// The type's name.
    pub name: String,
    /// The namespace the prefix stands for where the name is written.
    pub namespace: XamlNamespace,
    /// Where the name was written.
    pub span: Span,
}

impl TypeRef {
    /// The markup type it names, if it names one in the markup namespace.
    #[must_use]
    pub fn markup_type(&self) -> Option<MarkupType> {
        if self.namespace == XamlNamespace::Markup {
            MarkupType::from_name(&self.name)
        } else {
            None
        }
    }

    /// Whether `other` names the same type, whatever prefixes the two are written with.
    #[must_use]
    pub fn is_same_type(&self, other: &TypeRef) -> bool {
        self.namespace == other.namespace && self.name == other.name
    }
}

impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Written {
            prefix: self.prefix.as_deref(),
            name: &self.name,
        }
        .fmt(f)
    }
}

/// A name as written with its prefix: `prefix:name`, or `name` without one.
pub(crate) struct Written<'a> {
    pub(crate) prefix: Option<&'a str>,
    pub(crate) name: &'a str,
}

impl fmt::Display for Written<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.prefix {
            Some(prefix) => write!(f, "{prefix}:{}", self.name),
            None => f.write_str(self.name),
        }
    }
}

/// What a namespace prefix stands for: the vocabulary a type name comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum XamlNamespace {
    /// `https://artic.rs/markup`, the XAML language itself: `x:Name`, `{x:Null}`, `<x:String>`.
    Markup,
    /// A vocabulary URI declared by XAML types, such as `https://artic.rs/ui`.
    Uri(String),
    /// A Rust module path written as `using:my_app::views`, without the `using:`.
    Using(String),
}

/// A namespace prefix declared with `xmlns` or `xmlns:prefix`.
#[derive(Debug, Clone, PartialEq)]
pub struct NamespaceDecl {
    /// The declared prefix, or `None` for the default namespace (`xmlns="…"`).
    pub prefix: Option<String>,
    /// The namespace it maps to.
    pub uri: String,
    /// The whole `xmlns…="…"` attribute.
    pub span: Span,
}

impl NamespaceDecl {
    /// The attribute that declares `prefix`: `xmlns:prefix`, or `xmlns` for the default namespace.
    #[must_use]
    pub fn attribute(prefix: Option<&str>) -> String {
        match prefix {
            Some(prefix) => format!("xmlns:{prefix}"),
            None => "xmlns".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    // Each directive is found by the name it's written with after `x:`, and every one is listed.
    #[test]
    fn directive_names_round_trip() {
        assert_eq!(Directive::ALL.len(), 6);
        for directive in Directive::ALL {
            assert_eq!(Directive::from_name(directive.name()), Some(directive));
        }
        assert_eq!(Directive::from_name("Shared"), None);
    }

    // Each markup type is found by the name it's written with after `x:`, and only `x:Type`,
    // `x:Static` and `x:Null` are markup extensions.
    #[test]
    fn markup_type_names_round_trip() {
        assert_eq!(MarkupType::ALL.len(), 7);
        for markup in MarkupType::ALL {
            assert_eq!(MarkupType::from_name(markup.name()), Some(markup));
        }
        assert_eq!(MarkupType::from_name("Name"), None);
        let providers: Vec<_> = MarkupType::ALL
            .into_iter()
            .filter(|markup| markup.is_markup_extension())
            .collect();
        assert_eq!(
            providers,
            [MarkupType::Type, MarkupType::Static, MarkupType::Null]
        );
    }

    // A type names a markup type only in the markup namespace.
    #[test]
    fn markup_type_is_named_in_the_markup_namespace() {
        let span = artic_diagnostics::SourceMap::new().add("view.xaml", "");
        let ty = |namespace: XamlNamespace| TypeRef {
            prefix: None,
            name: "Null".to_owned(),
            namespace,
            span: Span::new(span, 0, 0),
        };
        assert_eq!(
            ty(XamlNamespace::Markup).markup_type(),
            Some(MarkupType::Null)
        );
        assert_eq!(
            ty(XamlNamespace::Using("app".to_owned())).markup_type(),
            None
        );
    }

    // A type is shown as written, with its prefix when it has one.
    #[test]
    fn type_ref_displays_as_written() {
        let span = artic_diagnostics::SourceMap::new().add("view.xaml", "");
        let ty = |prefix: Option<&str>| TypeRef {
            prefix: prefix.map(str::to_owned),
            name: "Gauge".to_owned(),
            namespace: XamlNamespace::Markup,
            span: Span::new(span, 0, 0),
        };

        assert_eq!(ty(Some("local")).to_string(), "local:Gauge");
        assert_eq!(ty(None).to_string(), "Gauge");
    }

    // Two references name the same type when their namespace and name match, whatever their
    // prefixes and spans.
    #[test]
    fn same_type_ignores_the_prefix() {
        let file = artic_diagnostics::SourceMap::new().add("view.xaml", "");
        let ty = |prefix: &str, name: &str, namespace: &str, at: usize| TypeRef {
            prefix: Some(prefix.to_owned()),
            name: name.to_owned(),
            namespace: XamlNamespace::Using(namespace.to_owned()),
            span: Span::new(file, at, at),
        };
        let gauge = ty("a", "Gauge", "app", 0);

        assert!(gauge.is_same_type(&ty("b", "Gauge", "app", 4)));
        assert!(!gauge.is_same_type(&ty("a", "Dial", "app", 0)));
        assert!(!gauge.is_same_type(&ty("a", "Gauge", "other", 0)));
    }

    // A declaration's attribute names its prefix, or is `xmlns` for the default namespace.
    #[test]
    fn namespace_attribute_names_the_prefix() {
        assert_eq!(NamespaceDecl::attribute(Some("x")), "xmlns:x");
        assert_eq!(NamespaceDecl::attribute(None), "xmlns");
    }
}
