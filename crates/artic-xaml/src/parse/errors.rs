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

    /// Replace the first excess recoverable error with a summary at the last retained span.
    fn record(&mut self, diagnostic: Diagnostic, recovery: Recovery) {
        let max = self.max;
        let diagnostic = match recovery {
            Recovery::Stop => {
                self.diagnostics.truncate(max.saturating_sub(1));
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
