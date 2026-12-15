use artic_diagnostics::{Diagnostic, SourceMap, Span};
use artic_registry::ValueError;
use artic_view::document::Text;
use artic_view::{conversion_error, null_error, refused_at};

// Text and values alike report the property's refusal at the assigned span.
#[test]
fn refused_at_uses_the_same_span_and_label_as_a_text_conversion_error() {
    let file = SourceMap::new().add("view.ui", "wide");
    let span = Span::new(file, 0, 4);
    let text = Text {
        text: "wide".to_owned(),
        span,
    };
    let expected = Diagnostic::error(span, "refused").with_label("for `Panel.Width`");
    assert_eq!(refused_at(span, "Panel.Width", "refused"), expected);
    assert_eq!(conversion_error(&text, "Panel.Width", "refused"), expected);
}

// A null setter's unrelated error keeps its own message and needs no nullability hint.
#[test]
fn a_wrong_node_has_no_nullability_hint() {
    let file = SourceMap::new().add("view.ui", "null");
    let span = Span::new(file, 0, 4);
    assert_eq!(
        null_error(span, "Panel.Width", ValueError::WrongNode),
        Diagnostic::error(span, ValueError::WrongNode.to_string()).with_label("for `Panel.Width`"),
    );
}
