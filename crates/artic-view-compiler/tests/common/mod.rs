//! A hand-built UI language over hand-built types, as a front end would give the compiler,
//! and a separate scratch folder for each test.

#![allow(dead_code, reason = "each test binary uses part of it")]

use artic_diagnostics::{Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use artic_registry::{Registry, TypeInfo};
use artic_view::Language;
use artic_view::document::{Document, Element, TypeUse};
use artic_view::testing::{CRATES, HOST, LABEL, PANEL, info};
use artic_view_compiler::Extension;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Creates a named folder in a fresh temporary directory under Cargo's test directory.
/// Copies of the same test can run at once. Dropping the guard removes the whole directory.
pub fn scratch(name: impl AsRef<Path>) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a temporary folder");
    let root = dir.path().join(name);
    fs::create_dir_all(&root).expect("a writable test folder");
    (dir, root)
}

/// Takes no content; a code type can take its place.
pub static BADGE: TypeInfo = info("Badge", "test_ui::badge::Badge").with_code_type_root(true);

/// The registry of the hand-built types.
pub fn registry() -> Registry {
    Registry::from_types(&[&PANEL, &LABEL, &HOST, &BADGE]).expect("no duplicate types")
}

/// The extension of the files `Named` reads.
pub const VIEW: Extension = Extension::new("view");

/// A language whose file is the name of its root's type, such as `Panel`.
pub struct Named;

impl Language for Named {
    fn read(
        &self,
        sources: &SourceMap,
        file: SourceId,
        registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        let name = sources.get(file).text().trim();
        let at = Span::new(file, 0, name.len());
        let ty = registry
            .type_by_name("test_ui", name)
            .found()
            .map(|info| TypeUse {
                info,
                module: None,
                span: at,
            })
            .ok_or_else(|| Diagnostic::error(at, format!("no type `{name}`")).into());
        let root = Element {
            ty,
            span: at,
            members: Vec::new(),
        };
        (Some(Document { root }), Diagnostics::new())
    }

    fn crates(&self) -> Vec<&str> {
        CRATES.to_vec()
    }
}
