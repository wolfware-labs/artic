//! The diagnostic a back end reports when a property's type refuses the text a view sets it to,
//! so the compiler and the loader word it the same.

use crate::document::Text;
use artic_diagnostics::{Diagnostic, Span};
use artic_registry::ValueError;

/// The error for `text`, which the property `name` refused with `message`: at the text, labeled
/// with the property, such as ``for `Padding` ``, or ``for `Grid.Row` `` for an attached one.
#[must_use]
pub fn conversion_error(text: &Text, name: &str, message: impl Into<String>) -> Diagnostic {
    refused_at(text.span, name, message)
}

/// A property's conversion error at the span of its assigned value.
#[must_use]
fn refused_at(span: Span, name: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, message).with_label(format!("for `{name}`"))
}

/// The refusal of an explicit null, with the type requirement when the property cannot take null.
#[must_use]
pub fn null_error(span: Span, name: &str, error: ValueError) -> Diagnostic {
    let diagnostic = refused_at(span, name, error.to_string());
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
