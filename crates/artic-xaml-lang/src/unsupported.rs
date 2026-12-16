//! The XAML constructs a later issue adds, each reported with that issue.

use crate::primitive::{self, Primitive};
use artic_diagnostics::{Diagnostic, Span};
use artic_xaml::infoset::{MarkupType, TypeRef};

/// An `x:` type written as an element: a primitive, such as `<x:String>`, or a value provider.
pub(crate) fn markup_element(ty: &TypeRef) -> Diagnostic {
    if ty
        .markup_type()
        .is_some_and(MarkupType::is_markup_extension)
    {
        provider_as_element(ty)
    } else {
        primitive::misplaced(ty)
    }
}

/// A value provider written as an element.
pub(crate) fn provider_as_element(ty: &TypeRef) -> Diagnostic {
    let arguments = match ty.markup_type() {
        Some(MarkupType::Null) => "",
        _ => " …",
    };
    Diagnostic::error(
        ty.span,
        format!("`{ty}` is a value provider, not an element"),
    )
    .with_help(format!(
        "write it as an attribute value: `{{{ty}{arguments}}}`"
    ))
}

/// `x:Key`, which only a resource dictionary gives meaning to.
pub(crate) fn resource_key(span: Span) -> Diagnostic {
    Diagnostic::error(span, "resources come with #111")
}

/// A markup extension as a value: the issue that adds it, or an unknown value provider. An `x:`
/// primitive written as one names the element form it takes.
pub(crate) fn markup_extension(ty: &TypeRef, span: Span) -> Diagnostic {
    let comes_with =
        |issue: &str| Diagnostic::error(span, format!("`{{{ty}}}` comes with {issue}"));
    match ty.markup_type() {
        Some(kind) => match Primitive::of(kind) {
            None => comes_with("#62"),
            Some(primitive) => {
                let example = primitive.example();
                Diagnostic::error(
                    span,
                    format!("a primitive is written as an element, `<{ty}>{example}</{ty}>`"),
                )
            }
        },
        None => match ty.name.as_str() {
            "StaticResource" => comes_with("#112"),
            "Binding" => comes_with("#94"),
            "DynamicResource" => comes_with("#113"),
            "TemplateBinding" => comes_with("#85"),
            _ => Diagnostic::error(span, format!("unknown value provider `{ty}`")),
        },
    }
}
