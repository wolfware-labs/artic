//! The diagnostic a back end reports when a property's type refuses the text a view sets it to,
//! so the compiler and the loader word it the same.

use crate::document::Text;
use artic_diagnostics::Diagnostic;

/// The error for `text`, which the property `name` refused with `message`: at the text, labelled
/// with the property, such as ``for `Padding` ``, or ``for `Grid.Row` `` for an attached one.
#[must_use]
pub fn conversion_error(text: &Text, name: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(text.span, message).with_label(format!("for `{name}`"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_diagnostics::{Severity, SourceMap, Span};
    use pretty_assertions::assert_eq;

    // A refused value is an error at the value's text, with the type's message, labelled with the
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
}
