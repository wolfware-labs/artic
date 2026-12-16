//! The XAML front end: reading a file into a [`Document`], each type looked up and each member
//! as written.

use crate::primitive;
use crate::resolve::resolve;
use crate::unsupported;
use artic_diagnostics::{Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use artic_ident::{PathRules, path_refusal};
use artic_registry::{Registry, TypeKind};
use artic_view::Language;
use artic_view::document::{
    Content, Document, Element, Member, Problem, PropertyValue, StaticUse, Text, TypeUse, Value,
};
use artic_xaml::Limits;
use artic_xaml::infoset::{
    Directive, MarkupType, Member as XamlMember, MemberKey, TypeRef, XamlNode,
};
use artic_xaml::namespaces::NamespaceMap;

/// XAML as a [`Language`]: reads `.xaml` files, finding types through the URIs `namespaces`
/// declares or a `using:` module. Each file uses the default [`Limits`], including 4,096
/// elements, unless the caller uses [`Xaml::with_limits`].
#[derive(Debug, Clone)]
pub struct Xaml {
    namespaces: NamespaceMap,
    limits: Limits,
    app_crate: Option<String>,
}

impl Xaml {
    /// The extension of XAML files, `xaml`, written without its dot.
    pub const EXTENSION: &str = "xaml";

    /// XAML with the URIs of `namespaces`, such as `artic::xaml::namespaces()`.
    #[must_use]
    pub fn new(namespaces: NamespaceMap) -> Xaml {
        Xaml {
            namespaces,
            app_crate: None,
            limits: Limits::default(),
        }
    }

    /// The parsing limits for files this language reads.
    #[must_use]
    pub const fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Sets the parsing limits for files this language reads.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Xaml {
        Xaml { limits, ..self }
    }

    /// XAML read for the package whose build script runs, such as `env!("CARGO_PKG_NAME")`, a `-`
    /// read as `_`: items and types missing from this crate get help about build dependencies.
    #[must_use]
    pub fn with_app_crate(self, name: &str) -> Xaml {
        Xaml {
            app_crate: Some(name.replace('-', "_")),
            ..self
        }
    }
}

impl Language for Xaml {
    fn read(
        &self,
        sources: &SourceMap,
        file: SourceId,
        registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        match artic_xaml::parse_with(sources, file, &self.limits) {
            Ok(document) => {
                let reader = Reader {
                    registry,
                    namespaces: &self.namespaces,
                    app_crate: self.app_crate.as_deref(),
                };
                let root = reader.element(&document.root);
                (Some(Document { root }), Diagnostics::new())
            }
            Err(diagnostics) => (None, diagnostics),
        }
    }

    fn crates(&self) -> Vec<&str> {
        self.namespaces.crates_named().collect()
    }
}

/// What reading looks types up in.
struct Reader<'a> {
    registry: &'a Registry,
    namespaces: &'a NamespaceMap,
    app_crate: Option<&'a str>,
}

impl Reader<'_> {
    /// Reads an object element and the elements in its content.
    fn element(&self, node: &XamlNode) -> Element {
        let XamlNode::Object {
            ty, members, span, ..
        } = node
        else {
            unreachable!("only object elements are read as elements")
        };
        let resolved = resolve(ty, self.registry, self.namespaces, self.app_crate);
        let mut read = Vec::with_capacity(members.len());
        for member in members {
            self.member(member, ty, &resolved, &mut read);
        }
        Element {
            ty: resolved,
            span: *span,
            members: read,
        }
    }

    /// Reads one member of an element written as `written` and resolved to `ty`. A dotted
    /// member is the element's own when its owner is the element's type, compared as resolved, or
    /// as written when either isn't found.
    fn member(
        &self,
        member: &XamlMember,
        written: &TypeRef,
        ty: &Result<TypeUse, Problem>,
        read: &mut Vec<Member>,
    ) {
        let value_type = ty
            .as_ref()
            .ok()
            .filter(|ty| ty.info.kind == TypeKind::Value);
        if let Some(value) = value_type
            && let MemberKey::Directive(
                directive @ (Directive::Name | Directive::DataType | Directive::Uid),
            ) = member.key
        {
            let ty = value.info.name;
            let message = match directive {
                Directive::Name => format!("x:Name names an element; `{ty}` is a value"),
                _ => format!(
                    "`{ty}` is a value: `x:{}` applies to an element",
                    directive.name()
                ),
            };
            read.push(Member::Unsupported(
                Diagnostic::error(member.span, message).into(),
            ));
            return;
        }
        let directive_text = |problem| {
            let mut text = text(member, problem)?;
            if value_type.is_some() {
                text.span = member.span;
            }
            Ok(text)
        };
        let found = match &member.key {
            MemberKey::Property(name) => Some(self.property(name, member)),
            MemberKey::Attached { owner, name } => {
                let resolved = resolve(owner, self.registry, self.namespaces, self.app_crate);
                let own_type = match (&resolved, ty) {
                    (Ok(owner), Ok(ty)) => owner.info.rust_path == ty.info.rust_path,
                    _ => owner.is_same_type(written),
                };
                Some(if own_type && !is_attached(ty, name) {
                    self.property(name, member)
                } else {
                    Member::Attached {
                        owner: resolved,
                        name: name.clone(),
                        span: member.span,
                        value: self.value(member),
                    }
                })
            }
            MemberKey::Directive(Directive::Name) => Some(Member::Name(directive_text(
                "`x:Name` takes a name written as text",
            ))),
            MemberKey::Directive(Directive::Class) => Some(Member::CodeType(directive_text(
                "`x:Class` takes a type's path written as text",
            ))),
            MemberKey::Directive(Directive::FieldModifier) => Some(Member::FieldVisibility(
                directive_text("`x:FieldModifier` takes a visibility written as text"),
            )),
            MemberKey::Directive(Directive::Key) => Some(Member::Unsupported(
                unsupported::resource_key(member.span).into(),
            )),
            MemberKey::Directive(Directive::DataType | Directive::Uid) => None,
            MemberKey::Content | MemberKey::Items => {
                let mut nodes = Vec::with_capacity(member.value.len());
                for node in &member.value {
                    if let Some(problems) = primitive::content_problems(node) {
                        read.extend(problems.map(|problem| Member::Unsupported(problem.into())));
                    } else {
                        nodes.push(self.content(node));
                    }
                }
                Some(Member::Content {
                    span: member.span,
                    nodes,
                })
            }
        };
        read.extend(found);
    }

    /// Reads one content node after the parent has handled misplaced primitives.
    fn content(&self, node: &XamlNode) -> Content {
        match node {
            XamlNode::Value {
                text, raw, trimmed, ..
            } => Content::Text {
                text: text.clone(),
                raw: raw.clone(),
                span: *trimmed,
            },
            XamlNode::Object { .. } => Content::Element(self.element(node)),
            XamlNode::MarkupExtension { ty, span, .. } => {
                Content::Unsupported(unsupported::markup_extension(ty, *span).into())
            }
        }
    }

    /// The property `name` of the element `member` is written on, set to what `member` holds.
    fn property(&self, name: &str, member: &XamlMember) -> Member {
        Member::Property {
            name: name.to_owned(),
            span: member.span,
            value: self.value(member),
        }
    }

    /// Reads text, null, a static item or one or more elements. A provider keeps its own diagnostic
    /// even when it follows an element.
    fn value(&self, member: &XamlMember) -> Result<PropertyValue, Problem> {
        if let [
            XamlNode::MarkupExtension {
                ty,
                positional,
                named,
                span,
            },
        ] = member.value.as_slice()
        {
            match ty.markup_type() {
                Some(MarkupType::Null) => {
                    if positional.is_empty() && named.is_empty() {
                        return Ok(PropertyValue::Value(Value::Null { span: *span }));
                    }
                    return Err(
                        Diagnostic::error(*span, format!("`{ty}` takes no arguments")).into(),
                    );
                }
                Some(MarkupType::Static) => {
                    let path = static_path(ty, positional, named, *span)?;
                    let info = self
                        .registry
                        .static_by_rust_path(path)
                        .ok_or_else(|| artic_view::unknown_static(*span, path, self.app_crate))?;
                    return Ok(PropertyValue::Value(Value::Static(StaticUse {
                        info,
                        span: *span,
                    })));
                }
                _ => {}
            }
        }
        if let Some(literal) = primitive::literal(&member.value) {
            return literal.map(Value::Text).map(PropertyValue::Value);
        }
        let mut text = String::new();
        let mut first_text = None;
        let mut elements = Vec::new();
        for node in &member.value {
            match node {
                XamlNode::Value {
                    text: value,
                    trimmed,
                    ..
                } => {
                    if !trimmed.is_empty() {
                        first_text.get_or_insert(*trimmed);
                    }
                    text.push_str(value);
                }
                XamlNode::MarkupExtension { ty, span, .. } => {
                    return Err(unsupported::markup_extension(ty, *span).into());
                }
                XamlNode::Object { ty, .. }
                    if ty
                        .markup_type()
                        .is_some_and(MarkupType::is_markup_extension) =>
                {
                    return Err(unsupported::provider_as_element(ty).into());
                }
                XamlNode::Object { .. } => elements.push(self.element(node)),
            }
        }
        let span = match member.value.as_slice() {
            [only] => only.span(),
            _ => member.span,
        };
        if elements.is_empty() {
            Ok(PropertyValue::Value(Value::Text(Text { text, span })))
        } else if let Some(span) = first_text {
            Err(Diagnostic::error(span, "write the value as text or as elements, not both").into())
        } else {
            Ok(PropertyValue::Elements { elements, span })
        }
    }
}

/// The exact decoded path of an item supplied as the only positional argument.
fn static_path<'a>(
    ty: &TypeRef,
    positional: &'a [XamlNode],
    named: &[XamlMember],
    span: Span,
) -> Result<&'a str, Problem> {
    let rules = PathRules {
        min_segments: 2,
        raw: true,
    };
    if named.is_empty()
        && let [XamlNode::Value { text, .. }] = positional
        && path_refusal(text, rules).is_none()
    {
        return Ok(text);
    }
    Err(Diagnostic::error(
        span,
        format!("`{{{ty}}}` takes the Rust path of a `#[ui_static]` item"),
    )
    .with_help("write the Rust path from the crate name, such as `my_controls::sizes::WIDE`")
    .into())
}

/// The text a directive holds, or `problem` when it isn't written as text.
fn text(member: &XamlMember, problem: &str) -> Result<Text, Problem> {
    match member.value.as_slice() {
        [XamlNode::Value { text, span, .. }] => Ok(Text {
            text: text.clone(),
            span: *span,
        }),
        _ => Err(Diagnostic::error(member.span, problem).into()),
    }
}

/// Whether `ty`, when found, has an attached property `name` and no property of its own by that
/// name: `Owner.Name` on an element of the owner's own type sets that attached property, as a grid
/// in a grid sets its `Grid.Row`, and the element's own property otherwise.
fn is_attached(ty: &Result<TypeUse, Problem>, name: &str) -> bool {
    ty.as_ref().is_ok_and(|ty| {
        ty.info.property(name).is_none() && ty.info.attached_property(name).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A provider after an object keeps its own diagnostic in a mixed infoset.
    #[test]
    fn extension_among_elements_keeps_its_problem() {
        let mut sources = SourceMap::new();
        let file = sources.add(
            "view.xaml",
            r#"<A xmlns="https://artic.rs/ui" P="{Binding}"><A.Q><B/></A.Q></A>"#,
        );
        let root = artic_xaml::parse(&sources, file).expect("a view").root;
        let mut mixed = None;
        if let XamlNode::Object { members, .. } = root {
            let [provider, mut property]: [_; 2] = members
                .try_into()
                .expect("one attribute and one property element");
            property.value.extend(provider.value);
            mixed = Some(property);
        }
        let property = mixed.expect("an object at the root");
        let reader = Reader {
            registry: &Registry::from_link_time().unwrap(),
            namespaces: &NamespaceMap::new(),
            app_crate: None,
        };
        let problem = reader.value(&property).unwrap_err();
        assert_eq!(problem.diagnostic.message, "`{Binding}` comes with #94");
    }
}
