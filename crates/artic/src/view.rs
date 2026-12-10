//! Views of any UI language: the source map their files are read from, the diagnostics they
//! report, which render against it, and the error a registry of the linked types can't be built
//! with; with `view-loader`, the view a runtime loader built, its root, its named nodes and the
//! code type's descriptor, `TypeInfo`; with `view-compiler`, compiling them to Rust: the paths
//! generated code reaches artic's crates by, and the build script's driver.

pub use artic_diagnostics::{Diagnostics, SourceId, SourceMap};
pub use artic_registry::RegistryError;
#[cfg(feature = "view-loader")]
pub use artic_registry::TypeInfo;
#[cfg(feature = "view-compiler")]
pub use artic_view_compiler::{CompileError, CratePaths, Extension, compile_dir};
#[cfg(feature = "view-loader")]
pub use artic_view_loader::{LoadedView, Names};

/// The path generated code reaches each artic crate by: the facade module it's re-exported as,
/// such as `artic_controls` as `::artic::controls`. An app that renamed its `artic` dependency
/// sets each path again and compiles its views with its language's long form.
#[cfg(feature = "view-compiler")]
#[must_use]
pub fn crate_paths() -> CratePaths {
    let mut paths = CratePaths::new();
    paths.path("artic_controls", "::artic::controls");
    paths.path("artic_core", "::artic::core");
    paths.path("artic_element", "::artic::element");
    paths.path("artic_layout", "::artic::layout");
    paths.path("artic_render", "::artic::render");
    paths
}

#[cfg(all(test, feature = "view-compiler"))]
mod tests {
    use super::*;

    // Each artic crate generated code names is reached through the facade module it's re-exported
    // as.
    #[test]
    fn crate_paths_map_crates_to_facade_modules() {
        let paths = crate_paths();

        assert_eq!(paths.path_of("artic_controls"), "::artic::controls");
        assert_eq!(paths.path_of("artic_core"), "::artic::core");
        assert_eq!(paths.path_of("artic_element"), "::artic::element");
        assert_eq!(paths.path_of("artic_layout"), "::artic::layout");
        assert_eq!(paths.path_of("artic_render"), "::artic::render");
        assert_eq!(
            paths.crates_named().collect::<Vec<_>>(),
            [
                "artic_controls",
                "artic_core",
                "artic_element",
                "artic_layout",
                "artic_render"
            ]
        );
    }
}
