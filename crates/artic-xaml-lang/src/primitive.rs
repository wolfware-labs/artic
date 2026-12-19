//! Primitive elements written as the whole value of a property element.

use crate::unsupported;
use artic_diagnostics::Diagnostic;
use artic_registry::Written;
use artic_view::conversion_error;
use artic_view::document::{Problem, Text};
use artic_xaml::infoset::{Directive, MarkupType, Member, MemberKey, TypeRef, XamlNode};
use std::fmt::Display;
use std::str::FromStr;

/// A markup type that supplies literal text to a property.
pub(crate) enum Primitive {
    String,
    Int32,
    Double,
    Boolean,
}

impl Primitive {
    /// The primitive for `kind`, or `None` for a value provider.
    pub(crate) fn of(kind: MarkupType) -> Option<Self> {
        match kind {
            MarkupType::String => Some(Self::String),
            MarkupType::Int32 => Some(Self::Int32),
            MarkupType::Double => Some(Self::Double),
            MarkupType::Boolean => Some(Self::Boolean),
            MarkupType::Type | MarkupType::Static | MarkupType::Null => None,
        }
    }

    /// Checks the literal without changing the spelling the property receives.
    fn check(self, text: &str) -> Result<(), String> {
        match self {
            Self::String => Ok(()),
            Self::Int32 => check_literal::<i32>(text),
            Self::Double => check_literal::<f64>(text),
            Self::Boolean => check_literal::<bool>(text),
        }
    }

    /// A valid literal for the diagnostic that suggests the element form.
    pub(crate) fn example(self) -> &'static str {
        match self {
            Self::String => "text",
            Self::Int32 => "3",
            Self::Double => "1.5",
            Self::Boolean => "true",
        }
    }
}

/// Checks a typed literal with the same text parser its type uses for attributes.
fn check_literal<T: Written + FromStr>(text: &str) -> Result<(), String>
where
    T::Err: Display,
{
    T::from_text(text).map(drop)
}

/// A primitive object's type and its members, when the node is one.
fn object(node: &XamlNode) -> Option<(&TypeRef, Primitive, &[Member])> {
    let XamlNode::Object { ty, members, .. } = node else {
        return None;
    };
    let kind = Primitive::of(ty.markup_type()?)?;
    Some((ty, kind, members))
}

/// The error for a primitive outside the whole value of a property element.
pub(crate) fn misplaced(ty: &TypeRef) -> Diagnostic {
    Diagnostic::error(
        ty.span,
        format!("`{ty}` is a value: write it as a property's value"),
    )
    .with_help(format!("put `<{ty}>…</{ty}>` inside a property element"))
}

/// The problems on a primitive in element content, with the position error first.
pub(crate) fn content_problems(node: &XamlNode) -> Option<impl Iterator<Item = Diagnostic>> {
    let (ty, _, members) = object(node)?;
    Some(std::iter::once(misplaced(ty)).chain(key_problems(members)))
}

/// The resource key diagnostics shared by primitives in content and in property elements.
fn key_problems(members: &[Member]) -> impl Iterator<Item = Diagnostic> {
    members
        .iter()
        .filter(|member| member.key == MemberKey::Directive(Directive::Key))
        .map(|member| unsupported::resource_key(member.span))
}

/// The text of a property's primitive, or its error. Indentation beside it adds no value.
pub(crate) fn literal(nodes: &[XamlNode]) -> Option<Result<Text, Problem>> {
    let (ty, kind, members) = nodes.iter().find_map(object)?;
    let mixed = nodes
        .iter()
        .filter(|node| !matches!(node, XamlNode::Value { trimmed, .. } if trimmed.is_empty()))
        .nth(1)
        .is_some();
    if mixed {
        return Some(Err(misplaced(ty).into()));
    }
    Some(read(ty, kind, members))
}

/// Reads the primitive's one text node and checks its spelling before the property converts it.
fn read(ty: &TypeRef, kind: Primitive, members: &[Member]) -> Result<Text, Problem> {
    let text_only = || Diagnostic::error(ty.span, format!("`{ty}` takes only literal text"));
    if let Some(problem) = key_problems(members).next() {
        return Err(problem.into());
    }
    let (text, span) = match members {
        [] => ("", ty.span),
        [
            Member {
                key: MemberKey::Content,
                value,
                ..
            },
        ] => match value.as_slice() {
            [XamlNode::Value { text, trimmed, .. }] => (text.as_str(), *trimmed),
            nodes => {
                return Err(nodes
                    .iter()
                    .find_map(object)
                    .map_or_else(text_only, |(inner, _, _)| misplaced(inner))
                    .into());
            }
        },
        _ => return Err(text_only().into()),
    };
    let value = Text {
        text: text.to_owned(),
        span,
    };
    kind.check(text)
        .map_err(|message| conversion_error(&value, &ty.to_string(), message))?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every primitive has an example, and the three value providers have none.
    #[test]
    fn only_primitives_have_literal_examples() {
        for kind in MarkupType::ALL {
            let expected = match kind {
                MarkupType::Type | MarkupType::Static | MarkupType::Null => None,
                MarkupType::String => Some("text"),
                MarkupType::Int32 => Some("3"),
                MarkupType::Double => Some("1.5"),
                MarkupType::Boolean => Some("true"),
            };
            assert_eq!(
                Primitive::of(kind).map(Primitive::example),
                expected,
                "{kind:?}"
            );
        }
    }
}
