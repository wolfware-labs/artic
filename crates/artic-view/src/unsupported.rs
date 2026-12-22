//! The constructs a later issue adds, which the checker reports with that issue in every
//! language. A front end reports its own syntax's constructs itself.

use artic_diagnostics::{Diagnostic, Span};

/// An event handler set where a property is, at the member's name.
#[must_use]
pub fn event(span: Span) -> Diagnostic {
    Diagnostic::error(span, "event handlers come with #82")
}
