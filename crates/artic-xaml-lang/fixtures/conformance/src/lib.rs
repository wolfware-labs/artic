//! Compiled views and diagnostics for comparing the compiler and runtime loader on the same files.

use artic::view::{Diagnostics, LoadedView, SourceId, SourceMap};
use artic::xaml::Loader;
use artic::{NodeId, UiTree};
use artic_xaml_compiler_fixture_controls as _;
use artic_xaml_compiler_fixture_docking as _;

/// The root and names as written in a compiled fixture.
#[derive(Debug)]
pub struct Built {
    pub root: NodeId,
    pub names: Vec<(&'static str, NodeId)>,
}

/// What the compiler produced for a fixture.
#[derive(Debug)]
pub enum Compiled {
    /// The included compiled view constructs its root and named handles.
    Built(fn(&mut UiTree) -> Built),
    /// The view compiled with a code type whose Rust lives outside this crate.
    CodeType,
    /// The compiler's rendered diagnostics for this input.
    Refused(&'static str),
}

/// Loads a fixture using the registry shared by the comparison.
pub type Load = fn(&Loader, &mut UiTree, &SourceMap, SourceId) -> Result<LoadedView, Diagnostics>;

/// The same input for the two back ends, with a path relative to the workspace's crates folder.
#[derive(Debug)]
pub struct Case {
    pub path: &'static str,
    pub source: &'static str,
    pub compiled: Compiled,
    pub load: Load,
}

include!(concat!(env!("OUT_DIR"), "/cases.rs"));
