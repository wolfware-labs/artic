//! Compiles the views of any UI language to Rust.
//!
//! A [`Language`] reads a file into a document. [`compile_str`] checks it with
//! `artic_view::check` and writes the checked view as the module body that builds it: a
//! `CODE_TYPE` constant, a `View` struct with one handle per named element, and the root unless
//! the view has a code type, and a `build` function that creates each element with its builder,
//! children first, and the root as the code type when it has one. Every problem in the document is
//! reported in one pass. [`compile_dir`] does it for every view of a directory, from a build
//! script. [`CratePaths`] says how generated code reaches each crate.
//!
//! # Errors in `cargo build`
//!
//! A view's problems are reported at the view's path in the crate, as rustc reports its own, with
//! the line under them: `src/views/login.ui:12:9: error: ...`. [`compile_dir`] gathers the
//! problems of every view, so one build shows them all, and a build script ends with
//! [`CompileError::exit`], which prints them on stderr, adds Cargo's one-line summary, and fails
//! the build.
//!
//! # A rustc error in a compiled view
//!
//! When the views compile but rustc refuses the code they make, such as a code type that doesn't
//! fit its view, rustc points into the generated file, `$OUT_DIR/views/src/views/login.rs`. Each
//! element's statements there follow a comment naming where the element is written:
//!
//! ```text
//! // src/views/login.ui:12:9
//! let __e3 = ::artic::controls::Border::new()
//!     .padding(::artic::layout::Thickness::new(12.0_f32, 8.0_f32, 12.0_f32, 8.0_f32))
//!     .build(tree);
//! ```
//!
//! Read up from the line rustc names to the nearest such comment, and open the view at that line
//! and column. Cargo prints `$OUT_DIR` in full, under
//! `target/<profile>/build/<package>-<hash>/out`.

mod dir;
mod emit;
mod lower;
mod paths;

pub use dir::{CompileError, Extension, compile_dir, compile_into, find_views};
pub use paths::CratePaths;

use artic_diagnostics::{CappedDiagnostics, Diagnostics, SourceId, SourceMap};
use artic_registry::Registry;
use artic_view::Language;

/// Compiles one document of `language` to the Rust module body for it.
///
/// Use a path relative to the crate in `sources`, such as `src/views/login.ui`. The header and
/// doc comments show that path, escaping tabs and any character that
/// `artic_diagnostics::shows_as_is` rejects.
///
/// `registry` decides which static items the document can name. A registry starts at
/// [`StaticReach::Exposed`](artic_registry::StaticReach::Exposed), which reaches only the items
/// marked `#[ui_static(expose)]`; a compiler sees every registered item, as [`compile_dir`] does,
/// so build it with `.with_static_reach(StaticReach::Every)`.
///
/// # Errors
///
/// Returns the problems found, in source order: the language's errors and, if it reads the file
/// as a document, every unknown type or property, every static item the registry doesn't reach,
/// every literal its type refuses and every construct the compiler doesn't support yet.
pub fn compile_str(
    sources: &SourceMap,
    file: SourceId,
    language: &(impl Language + ?Sized),
    registry: &Registry,
    paths: &CratePaths,
) -> Result<String, Diagnostics> {
    let (document, mut diagnostics) = language.read(sources, file, registry);
    let Some(document) = document else {
        diagnostics.sort_by_start();
        return Err(diagnostics);
    };
    let mut report = CappedDiagnostics::new(usize::MAX);
    report.extend(diagnostics);
    let view = artic_view::check(&document, &mut report);
    let (view, lowered) = lower::lower(&view, paths, &language.crates());
    report.extend(lowered);
    let diagnostics = report.finish();
    match view {
        Some(view) if !diagnostics.has_errors() => Ok(emit::emit(&view, sources.get(file))),
        _ => Err(diagnostics),
    }
}
