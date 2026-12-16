//! Primitive elements written as the whole value of a property element.

use crate::unsupported;
use artic_diagnostics::Diagnostic;
use artic_view::conversion_error;
use artic_view::document::{Problem, Text};
use artic_xaml::infoset::{Directive, MarkupType, Member, MemberKey, TypeRef, XamlNode};

/// A primitive object's type and its members, when the node is one.
pub(crate) fn object(node: &XamlNode) -> Option<(&TypeRef, MarkupType, &[Member])> {
    let XamlNode::Object { ty, members, .. } = node else {
        return None;
    };
    let kind = ty.markup_type()?;
    if kind.is_markup_extension() {
        None
    } else {
        Some((ty, kind, members))
    }
}

/// The error for a primitive outside the whole value of a property element.
pub(crate) fn misplaced(ty: &TypeRef) -> Diagnostic {
    Diagnostic::error(
        ty.span,
        format!("`{ty}` is a value: write it as a property's value"),
    )
    .with_help(format!("put `<{ty}>…</{ty}>` inside a property element"))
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
fn read(ty: &TypeRef, kind: MarkupType, members: &[Member]) -> Result<Text, Problem> {
    let text_only = || Diagnostic::error(ty.span, format!("`{ty}` takes only literal text"));
    if let Some(key) = members
        .iter()
        .find(|member| member.key == MemberKey::Directive(Directive::Key))
    {
        return Err(unsupported::resource_key(key.span).into());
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
    let checked = match kind {
        MarkupType::Int32 => text
            .parse::<i32>()
            .map(|_| ())
            .map_err(|error| error.to_string()),
        MarkupType::Double => text
            .parse::<f64>()
            .map(|_| ())
            .map_err(|error| error.to_string()),
        MarkupType::Boolean => text
            .parse::<bool>()
            .map(|_| ())
            .map_err(|error| error.to_string()),
        MarkupType::String => Ok(()),
        MarkupType::Type | MarkupType::Static | MarkupType::Null => {
            unreachable!("value providers are not primitive elements")
        }
    };
    checked.map_err(|message| conversion_error(&value, &ty.to_string(), message))?;
    Ok(value)
}
