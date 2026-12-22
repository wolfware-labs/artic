//! The shared error budget for a document, including its attribute values.

use super::Fatal;
use artic_diagnostics::{Diagnostic, Diagnostics};

pub(super) struct Errors {
    diagnostics: Diagnostics,
    max: usize,
}

enum Recovery {
    Continue,
    Stop,
}

impl Errors {
    pub(super) fn new(max: usize) -> Self {
        Self {
            diagnostics: Diagnostics::new(),
            max,
        }
    }

    pub(super) fn report(&mut self, diagnostic: Diagnostic) {
        self.record(diagnostic, Recovery::Continue);
    }

    pub(super) fn fatal(&mut self, diagnostic: Diagnostic) -> Fatal {
        self.record(diagnostic, Recovery::Stop);
        Fatal
    }

    /// Summarizes excess recoverable errors at the last retained span. A fatal error stays
    /// last, after the summary of any errors it displaces.
    fn record(&mut self, diagnostic: Diagnostic, recovery: Recovery) {
        let max = self.max;
        let diagnostic = match recovery {
            Recovery::Stop => {
                self.make_room_for_fatal();
                diagnostic
            }
            Recovery::Continue if self.check().is_err() => return,
            Recovery::Continue if self.diagnostics.len() == max => {
                let span = self
                    .diagnostics
                    .iter()
                    .next_back()
                    .map_or(diagnostic.span, |last| last.span);
                Diagnostic::error(
                    span,
                    format!("too many errors; parsing stopped after {max}"),
                )
            }
            Recovery::Continue => diagnostic,
        };
        self.diagnostics.push(diagnostic);
    }

    fn make_room_for_fatal(&mut self) {
        let keep = self.max.saturating_sub(1);
        let Some(span) = self.diagnostics.iter().nth(keep).map(|error| error.span) else {
            return;
        };
        let count = self.diagnostics.len() - keep;
        self.diagnostics.truncate(keep);
        self.diagnostics
            .push(Diagnostic::error(span, omitted(count)));
    }

    pub(super) fn check(&self) -> Result<(), Fatal> {
        if self.diagnostics.len() > self.max {
            return Err(Fatal);
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Diagnostics {
        self.diagnostics
    }
}

fn omitted(count: usize) -> String {
    let noun = if count == 1 { "problem" } else { "problems" };
    format!("at least {count} more {noun} not shown")
}

#[cfg(test)]
mod tests {
    use super::Errors;
    use artic_diagnostics::{Diagnostic, SourceMap, Span};
    use pretty_assertions::assert_eq;

    fn assert_fatal_report(max: usize, messages: &[&str], summary: &str) {
        let file = SourceMap::new().add("test.xaml", "abc");
        let mut errors = Errors::new(max);
        for (i, message) in messages.iter().enumerate() {
            errors.report(Diagnostic::error(Span::new(file, i, i + 1), *message));
        }
        let fatal = Diagnostic::error(Span::new(file, 2, 3), "fatal");

        let _ = errors.fatal(fatal.clone());

        assert_eq!(
            errors.finish().into_iter().collect::<Vec<_>>(),
            [Diagnostic::error(Span::new(file, 0, 1), summary), fatal]
        );
    }

    // A displaced summary counts as one entry even when it mentions several problems.
    #[test]
    fn a_displaced_summary_counts_as_one_entry() {
        assert_fatal_report(
            1,
            &["3 more problems not shown"],
            "at least 1 more problem not shown",
        );
    }

    // A fatal error can displace both the last retained error and the recoverable stop.
    #[test]
    fn a_fatal_error_counts_both_displaced_entries() {
        assert_fatal_report(1, &["first", "next"], "at least 2 more problems not shown");
    }

    // At zero a fatal error after a recoverable stop keeps the first location and the fatal.
    #[test]
    fn a_fatal_error_keeps_the_zero_cap_summary() {
        assert_fatal_report(0, &["first"], "at least 1 more problem not shown");
    }
}
