//! Shared diagnostics for property values in the compiler and the loader.

use crate::document::{StaticUse, Text};
use artic_diagnostics::{Diagnostic, Span};
use artic_registry::{ValueError, crate_and_item};
use std::any::TypeId;

/// The error for `text`, which the property `name` refused with `message`: at the text, labeled
/// with the property, such as ``for `Padding` ``, or ``for `Grid.Row` `` for an attached one.
#[must_use]
pub fn conversion_error(text: &Text, name: &str, message: impl Into<String>) -> Diagnostic {
    value_error(text.span, name, message)
}

/// A property's conversion error at the span of its assigned value.
#[must_use]
pub fn value_error(span: Span, name: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, message).with_label(format!("for `{name}`"))
}

/// Explains why a build script cannot see a definition in its own crate.
/// Pass the kind with its article, such as "a type" or "an item".
#[must_use]
pub fn app_crate_help(kind: &str, krate: &str, item: &str) -> String {
    format!(
        "{kind} defined in `{krate}` doesn't exist yet when its build script runs: \
         move `{item}` to a library crate and add that crate to `[build-dependencies]`"
    )
}

/// An unavailable item, with the same diagnosis for a hidden item as for an unknown path.
/// A compiled view can only reach crates already built when `app_crate`'s build script runs.
/// Outside `app_crate`, the help also explains how to link the item's crate.
#[must_use]
pub fn unknown_static(span: Span, path: &str, app_crate: Option<&str>) -> Diagnostic {
    let (krate, item) = crate_and_item(path);
    let help = "mark it `#[ui_static]`, or `#[ui_static(expose)]` for a file loaded at run time";
    let diagnostic = Diagnostic::error(span, format!("no `#[ui_static]` item `{path}`"))
        .with_label("unknown static item");
    if app_crate == Some(krate) {
        let advice = app_crate_help("an item", krate, item);
        diagnostic.with_help(format!("{help}; {advice}"))
    } else {
        diagnostic.with_help(format!(
            "{help}; if it is already marked, its crate must be linked where the view is read: \
             name the crate once with `use <crate> as _;` in the app for a file it loads, \
             or in `build.rs` for a compiled view, which also needs the crate in \
             `[build-dependencies]`"
        ))
    }
}

/// Checks the type of an item by identity, using the declared type only for the diagnostic.
pub(crate) fn static_mismatch(
    item: &StaticUse,
    name: &str,
    value_type: &str,
    value_type_id: Option<fn() -> TypeId>,
) -> Option<Diagnostic> {
    let message = match value_type_id {
        Some(id) if id() == (item.info.value_type_id)() => return None,
        Some(_) => format!(
            "`{}` is a `{}`, not the `{value_type}` `{name}` takes",
            item.info.rust_path, item.info.value_type
        ),
        None => format!("`{name}` registers no value type identity"),
    };
    Some(value_error(item.span, name, message))
}

/// The refusal of an explicit null, with the type requirement when the property cannot take null.
#[must_use]
pub fn null_error(span: Span, name: &str, error: ValueError) -> Diagnostic {
    let diagnostic = value_error(span, name, error.to_string());
    match error {
        ValueError::NotNullable { .. } => {
            diagnostic.with_help("only a property whose type is an `Option` takes null")
        }
        _ => diagnostic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_diagnostics::{Severity, SourceMap};
    use pretty_assertions::assert_eq;

    // A refused value is an error at the value's text, with the type's message, labeled with the
    // property it was set to.
    #[test]
    fn conversion_error_is_at_the_value_and_names_the_property() {
        let file = SourceMap::new().add("view.ui", "");
        let text = Text {
            text: "wide".to_owned(),
            span: Span::new(file, 4, 8),
        };

        let diagnostic = conversion_error(&text, "Grid.Row", "invalid digit found in string");

        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.span, text.span);
        assert_eq!(diagnostic.message, "invalid digit found in string");
        assert_eq!(diagnostic.label.as_deref(), Some("for `Grid.Row`"));
    }

    // A null setter's unrelated error keeps its own message and needs no nullability hint.
    #[test]
    fn a_wrong_node_has_no_nullability_hint() {
        let file = SourceMap::new().add("view.ui", "null");
        let span = Span::new(file, 0, 4);
        assert_eq!(
            null_error(span, "Panel.Width", ValueError::WrongNode),
            Diagnostic::error(span, ValueError::WrongNode.to_string())
                .with_label("for `Panel.Width`"),
        );
    }
}
