//! artic: a cross-platform UI framework with views in a UI language and logic in Rust.
//!
//! This facade re-exports the public API. The crates with UI and value types are its modules:
//! [`controls`], [`core`], [`element`](mod@element), [`layout`] and [`render`]. Enable a
//! feature to add a UI language. The facade never selects a host or renderer.
//!
//! An app crate's `pub fn app() -> artic::App` says how to build its tree. On the desktop,
//! `artic-launch` selects the host and renderer for `#[artic_launch::main]` and
//! `artic_launch::run(app())`. To select your own adapters, pass them to [`run`].
//! A launcher's `main` returns [`Report`] on error.
//!
//! [`ui_class`] makes a struct the code type of a compiled view: the element at its root, holding
//! its named nodes. The root also has what an app's own code writes: the reactive types, the tree
//! and its handles, [`element`](macro@element) and the element traits, and the `UiType` and
//! `UiEnum` derives.
//!
//! Features:
//!
//! - `view-compiler`: `view::compile_dir`, `view::Extension` and `view::crate_paths()`, which
//!   compile a directory of views of any UI language to Rust from `build.rs`.
//! - `view-loader`: the `view` types a runtime loader of any UI language takes, returns, reports
//!   and fails with: `SourceMap`, `SourceId`, `LoadedView` with its `Names` and the code type's
//!   descriptor, `TypeInfo`, `Diagnostics` and `RegistryError`.
//! - `xaml`: `xaml::namespaces()`, the namespace URIs XAML views use, and `xaml::hot_reload!`,
//!   which does nothing without the hot reload feature; no runtime loader. An app that calls the
//!   macro turns this feature on in its normal `artic` dependency, in every build, since under
//!   Cargo's resolver 2 or later (the default from edition 2021) its build-dependency's features
//!   don't reach its code.
//! - `xaml-compiler`: `xaml::compile_dir`, the short form for XAML views. Turns `xaml` and
//!   `view-compiler` on.
//! - `xaml-runtime`: `xaml::Loader`, which loads XAML views at run time. Turns `xaml` and
//!   `view-loader` on. The loader bounds untrusted input. A view can name only types
//!   registered for markup and linked into the app. Use `#[derive(UiType)]` to register a type.
//!   Use `Loader::load_as::<T>` to allow a specific code type for one load.
//!   In a release build (rustc 1.99.1, `x86_64-unknown-linux-gnu`, `cargo build --release`)
//!   measured in #548, enabling the feature added about 400 KB to `hello` after stripping
//!   (about 750 KB unstripped). Compared with the same default build of `hello`, the `loaded`
//!   example that reads the view at run time added about 770 KB after stripping
//!   (about 1.2 MB unstripped).
//!   See “Binary size” in `CONTRIBUTING.md`.
//! - `xaml-hot-reload`: turns `xaml-runtime` on, adds `xaml::HotReload` and makes `hot_reload!`
//!   start it. In debug builds the watcher reloads saved views and shows failed loads in an
//!   accessible overlay in each window. Release builds omit both unless `testing` is on.
//!
//! With hot reload enabled, the `testing` feature exposes the watcher, overlay and after-drain
//! hook to tests and benchmarks. Its `testing::start` can watch files even in release builds.
//! The public `HotReload::start` still requires debug assertions. The testing helpers are
//! outside the stable API.

#![deny(unused_crate_dependencies)]

// The integration tests' and benches' dev-dependencies, which the crate's own unit tests don't use.
#[cfg(test)]
use {
    accesskit as _, accesskit_consumer as _, artic as _, artic_test as _, criterion as _,
    insta as _, pretty_assertions as _, tempfile as _,
};

#[doc(hidden)]
pub mod __private;

/// The controls and the panel group.
pub use artic_controls as controls;
/// The tree, its handles and the reactive properties.
pub use artic_core as core;
/// The element contract, the property groups every element has, and the surfaces.
pub use artic_element as element;
/// Layout and the geometry and text values properties take, such as `Thickness`.
pub use artic_layout as layout;
/// Scenes, colors, brushes and shadows.
pub use artic_render as render;

/// Makes a struct the code type of a compiled view, the element at the root of the view.
pub use artic_macros::ui_class;
/// Registers a public constant or immutable static for use in views.
pub use artic_macros::ui_static;

pub use app::{App, run};
pub use artic_core::property::Property;
pub use artic_core::reactive::{Memo, Signal, effect};
pub use artic_core::tree::{Handle, NodeId, UiTree};
pub use artic_element::{Element, ElementImpl, ElementKind};
pub use artic_macros::{UiEnum, UiType, element};
pub use artic_platform::Error;
pub use artic_registry::UiType;
pub use report::Report;

/// What a view needs in scope: the tree, typed handles and the builder methods of the property
/// groups every element has, such as `.margin(…)` and `.width(…)`.
pub mod prelude {
    pub use artic_controls::{PanelMethods, TextFormatMethods};
    pub use artic_core::tree::{Handle, UiTree};
    pub use artic_element::{
        AppearanceMethods, IdentityMethods, InteractionMethods, LayoutMethods,
    };
}

mod app;
mod hooks;
mod report;
#[cfg(any(feature = "view-compiler", feature = "view-loader"))]
pub mod view;
#[cfg(feature = "xaml")]
pub mod xaml;
