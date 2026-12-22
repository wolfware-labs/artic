use crate::{Diagnostic, Diagnostics, Severity, Span};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Collects one report in source order, keeping at most the requested number of problems.
///
/// Problems at the same byte offset keep their insertion order. If any problems were omitted,
/// [`finish`](Self::finish) appends a summary at the first omitted span.
#[derive(Clone, Debug)]
pub struct CappedDiagnostics {
    kept: BinaryHeap<Entry>,
    max: usize,
    next: u64,
    dropped: usize,
    first_dropped: Option<((usize, u64), Span)>,
    any_error: bool,
}

/// A diagnostic ordered by its starting byte and unique position in the input stream.
#[derive(Clone, Debug)]
struct Entry {
    diagnostic: Diagnostic,
    sequence: u64,
}

impl Entry {
    /// The source order within this report.
    fn key(&self) -> (usize, u64) {
        (self.diagnostic.span.start, self.sequence)
    }
}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(&other.key())
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Entry {}

impl CappedDiagnostics {
    /// Starts an empty report. Pass [`usize::MAX`] to keep every problem.
    #[must_use]
    pub fn new(max: usize) -> Self {
        Self {
            kept: BinaryHeap::new(),
            max,
            next: 0,
            dropped: 0,
            first_dropped: None,
            any_error: false,
        }
    }

    /// Adds a problem, displacing the latest kept problem if this one comes earlier.
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.any_error |= diagnostic.severity == Severity::Error;
        let entry = Entry {
            diagnostic,
            sequence: self.next,
        };
        self.next += 1;
        if self.kept.len() < self.max {
            self.kept.push(entry);
            return;
        }
        let dropped = self.displace(entry);
        self.record_dropped(&dropped);
    }

    /// Returns the entry to drop, keeping the incoming one if it precedes the latest kept entry.
    /// Each entry's sequence makes its key unique even when two problems start at the same byte.
    fn displace(&mut self, mut entry: Entry) -> Entry {
        if let Some(mut last) = self.kept.peek_mut()
            && entry < *last
        {
            std::mem::swap(&mut *last, &mut entry);
        }
        entry
    }

    /// Counts an omitted problem and remembers the earliest omitted key and span.
    fn record_dropped(&mut self, entry: &Entry) {
        self.dropped += 1;
        if self.first_dropped.is_none_or(|(key, _)| entry.key() < key) {
            self.first_dropped = Some((entry.key(), entry.diagnostic.span));
        }
    }

    /// Whether any error was added, including one omitted from the report.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.any_error
    }

    /// Returns the kept problems in source order and a summary when problems were omitted.
    /// The summary is an error if all errors were omitted, so failure remains visible.
    #[must_use]
    pub fn finish(self) -> Diagnostics {
        let mut diagnostics = Diagnostics::new();
        diagnostics.extend(
            self.kept
                .into_sorted_vec()
                .into_iter()
                .map(|entry| entry.diagnostic),
        );
        if let Some((_, span)) = self.first_dropped {
            let message = not_shown(self.dropped);
            let summary = if self.any_error && !diagnostics.has_errors() {
                Diagnostic::error(span, message)
            } else {
                Diagnostic::note(span, message)
            };
            diagnostics.push(summary);
        }
        diagnostics
    }
}

/// Formats the summary for `count` problems omitted from a report.
#[must_use]
pub fn not_shown(count: usize) -> String {
    let noun = if count == 1 { "problem" } else { "problems" };
    format!("{count} more {noun} not shown")
}

impl Extend<Diagnostic> for CappedDiagnostics {
    fn extend<I: IntoIterator<Item = Diagnostic>>(&mut self, diagnostics: I) {
        for diagnostic in diagnostics {
            self.push(diagnostic);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CappedDiagnostics, Entry};
    use crate::{Diagnostic, SourceMap, Span};
    use pretty_assertions::assert_eq;

    /// A one-byte span in a sample source.
    fn span(start: usize) -> Span {
        let file = SourceMap::new().add("sample", "0123456789");
        Span::new(file, start, start + 1)
    }

    // One omitted problem takes the singular form.
    #[test]
    fn not_shown_for_one_problem() {
        assert_eq!(crate::not_shown(1), "1 more problem not shown");
    }

    // Several omitted problems take the plural form.
    #[test]
    fn not_shown_for_several_problems() {
        assert_eq!(crate::not_shown(3), "3 more problems not shown");
    }

    // Equality follows source order even when the messages differ.
    #[test]
    fn entry_equality_uses_start_and_sequence() {
        let entry = |start, sequence, message| Entry {
            diagnostic: Diagnostic::note(span(start), message),
            sequence,
        };
        let first = entry(1, 0, "first");
        assert_eq!(first, entry(1, 0, "another message"));
        assert_ne!(first, entry(1, 1, "first"));
        assert_ne!(first, entry(2, 0, "first"));
    }

    // The first omitted problem can change as earlier problems arrive.
    #[test]
    fn keeps_the_lowest_problems_and_counts_the_rest() {
        let mut report = CappedDiagnostics::new(3);
        for start in [7, 4, 9, 2, 6, 1, 0, 8, 3, 5] {
            report.push(Diagnostic::error(span(start), "problem"));
            assert!(report.kept.len() <= 3);
            assert!(report.clone().finish().len() <= 4);
        }
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::error(span(0), "problem"),
                Diagnostic::error(span(1), "problem"),
                Diagnostic::error(span(2), "problem"),
                Diagnostic::note(span(3), "7 more problems not shown"),
            ]
        );
    }

    // Equal starts retain insertion order across the cutoff, regardless of span length.
    #[test]
    fn equal_starts_keep_push_order() {
        let mut report = CappedDiagnostics::new(2);
        let wide = Span { end: 9, ..span(1) };
        report.extend([
            Diagnostic::warning(wide, "first"),
            Diagnostic::warning(span(1), "second"),
            Diagnostic::warning(wide, "third"),
            Diagnostic::warning(span(1), "fourth"),
        ]);
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::warning(wide, "first"),
                Diagnostic::warning(span(1), "second"),
                Diagnostic::note(wide, "2 more problems not shown"),
            ]
        );
    }

    // With no room for problems the summary alone must preserve failure.
    #[test]
    fn a_zero_cap_reports_an_error_note() {
        let mut report = CappedDiagnostics::new(0);
        report.push(Diagnostic::error(span(2), "failed"));
        assert!(report.has_errors());
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [Diagnostic::error(span(2), "1 more problem not shown")]
        );
    }

    // An earlier warning can displace the only error without turning failure into success.
    #[test]
    fn a_dropped_error_is_still_an_error() {
        let mut report = CappedDiagnostics::new(1);
        report.push(Diagnostic::error(span(4), "failed"));
        report.push(Diagnostic::warning(span(1), "early"));
        assert!(report.has_errors());
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::warning(span(1), "early"),
                Diagnostic::error(span(4), "1 more problem not shown"),
            ]
        );
    }

    // Dropping warnings must not make the report fail.
    #[test]
    fn warnings_past_the_cap_end_with_a_note() {
        let mut report = CappedDiagnostics::new(1);
        report.extend([0, 1, 2].map(|start| Diagnostic::warning(span(start), "warning")));
        assert!(!report.has_errors());
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::warning(span(0), "warning"),
                Diagnostic::note(span(1), "2 more problems not shown"),
            ]
        );
    }

    // A kept error leaves the singular summary as a note.
    #[test]
    fn one_dropped_problem_is_singular() {
        let mut report = CappedDiagnostics::new(1);
        report.extend([0, 1].map(|start| Diagnostic::error(span(start), "failed")));
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::error(span(0), "failed"),
                Diagnostic::note(span(1), "1 more problem not shown"),
            ]
        );
    }

    // An unbounded report allocates only as problems arrive and still orders them.
    #[test]
    fn an_unbounded_cap_never_adds_a_note() {
        let mut report = CappedDiagnostics::new(usize::MAX);
        assert_eq!(report.kept.capacity(), 0);
        report.push(Diagnostic::note(span(2), "later"));
        report.push(Diagnostic::error(span(1), "earlier"));
        assert_eq!(
            report.finish().into_iter().collect::<Vec<_>>(),
            [
                Diagnostic::error(span(1), "earlier"),
                Diagnostic::note(span(2), "later"),
            ]
        );
    }
}
