//! What a UI language gives artic: a reader from its files to documents.

use crate::Document;
use artic_diagnostics::{Diagnostics, SourceId, SourceMap};
use artic_registry::Registry;

/// A UI language: what reads its files into documents.
///
/// It takes `&self` and returns owned values, so a tool can pick one at run time, as a `&dyn
/// Language`. A language that reads untrusted files must bound the nesting depth and number of
/// elements in the [`Document`] it returns before the checker and loader walk the view.
pub trait Language {
    /// Reads `file` into a document, looking each type up in `registry`. Returns `None` when the
    /// file can't be read as a document, with at least one diagnostic saying why. The diagnostics
    /// are for problems that don't depend on where the checker looks; the others are the
    /// document's [`Problem`](crate::document::Problem)s.
    fn read(
        &self,
        sources: &SourceMap,
        file: SourceId,
        registry: &Registry,
    ) -> (Option<Document>, Diagnostics);

    /// The crates its configuration names, which generated code references so the app links them.
    /// A crate a view reaches only by its Rust path is linked by the app itself.
    fn crates(&self) -> Vec<&str>;
}
