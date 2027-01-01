//! XAML's view of artic: which crates artic's namespace URI stands for, and the runtime loader.
//!
//! The runtime loader, `Loader` with the `xaml-runtime` feature, takes this map when the app sets
//! it up, and an app's `build.rs` passes the same map to the compiler, so both resolve the same
//! names. An app adds its own URIs with [`NamespaceMap::alias`].

pub use artic_xaml::Limits;
pub use artic_xaml::namespaces::NamespaceMap;
#[cfg(feature = "xaml-runtime")]
use {
    crate::view::{Diagnostics, LoadedView, RegistryError, SourceId, SourceMap},
    artic_core::tree::UiTree,
    artic_diagnostics::{Diagnostic, Span},
    artic_registry::{Registry, TypeInfo, UiType},
    std::fs::File,
    std::io::{self, Read},
    std::path::Path,
};

/// XAML as a UI language, which [`compile_dir`] compiles with.
#[cfg(feature = "xaml-compiler")]
pub use artic_xaml_lang::Xaml;

/// Compiles every `.xaml` file under `dir` from a build script, with artic's paths: the short
/// form of [`crate::view::compile_dir`] for XAML. It reads `CARGO_PKG_NAME` for
/// [`Xaml::with_app_crate`] and uses the default [`Limits`]. For a trusted view that needs a
/// higher limit, pass a language configured with [`Xaml::with_limits`] to
/// [`crate::view::compile_dir`]. The long form passes `env!("CARGO_PKG_NAME")` itself.
///
/// An app's `build.rs`, with `artic` as a build-dependency and its `xaml-compiler` feature on. It
/// ends with [`CompileError::exit`](crate::view::CompileError::exit) when a view has errors, so
/// `cargo build` shows each at its `.xaml` line:
///
/// ```no_run
/// let namespaces = artic::xaml::namespaces();
/// artic::xaml::compile_dir("src/views", &namespaces).unwrap_or_else(|error| error.exit());
/// ```
///
/// The long form takes the paths too, for an app that renamed its `artic` dependency, and names
/// the app's package itself:
///
/// ```no_run
/// use artic::view::{Extension, compile_dir, crate_paths};
/// use artic::xaml::{Xaml, namespaces};
///
/// let mut paths = crate_paths();
/// for (krate, module) in [
///     ("artic_controls", "controls"),
///     ("artic_core", "core"),
///     ("artic_element", "element"),
///     ("artic_layout", "layout"),
///     ("artic_render", "render"),
/// ] {
///     paths.path(krate, &format!("::ui::{module}"));
/// }
/// const XAML: Extension = Extension::new(Xaml::EXTENSION);
/// let xaml = Xaml::new(namespaces()).with_app_crate(env!("CARGO_PKG_NAME"));
/// compile_dir("src/views", XAML, &xaml, &paths).unwrap_or_else(|error| error.exit());
/// ```
///
/// # Errors
///
/// As [`crate::view::compile_dir`].
#[cfg(feature = "xaml-compiler")]
pub fn compile_dir(
    dir: impl AsRef<std::path::Path>,
    namespaces: &NamespaceMap,
) -> Result<(), crate::view::CompileError> {
    let mut xaml = Xaml::new(namespaces.clone());
    if let Ok(app) = std::env::var("CARGO_PKG_NAME") {
        xaml = xaml.with_app_crate(&app);
    }
    const XAML: crate::view::Extension = crate::view::Extension::new(Xaml::EXTENSION);
    crate::view::compile_dir(dir, XAML, &xaml, &crate::view::crate_paths())
}

/// Loads XAML views into a tree at run time, as a compiled view builds them: each element created
/// from its type's descriptor, each property set from its text through the registry, and every
/// problem reported in the compiler's words. A load returns the view's root, the node of each name
/// it writes with `x:Name`, and the code type built at the root for a typed load.
///
/// It finds types in the crates linked into the app, through the URIs of the map it's made with,
/// and keeps that registry for every load. [`Loader::load`] refuses a view with an `x:Class`.
/// Use [`Loader::load_as`] to name the one code type that this load can build.
///
/// The default [`Limits`] allow 1 MiB of source text, 4,096 elements (including the root and
/// property elements), 64 levels of nesting, 256 attributes per element (including namespace
/// declarations), 32 nested markup extensions and 256 UTF-8 bytes per decoded namespace URI
/// (including any `using:` prefix). A failed load reports up to 100 problems and a summary of
/// any others. Set different bounds with [`Loader::with_limits`].
///
/// Use [`Loader::read_file`] to bound the read before adding a file to the [`SourceMap`].
/// If you read untrusted text another way, read at most `max_size + 1` bytes, for example
/// with [`std::io::Read::take`], and reject the file if the extra byte exists.
///
/// ```
/// use artic::UiTree;
/// use artic::controls::{Border, TextBlock};
/// use artic::view::SourceMap;
/// use artic::xaml::{Loader, namespaces};
///
/// let loader = Loader::new(namespaces())?;
/// let mut sources = SourceMap::new();
/// let text = r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" Padding="8">
///     <TextBlock x:Name="title" Text="Welcome"/>
/// </Border>"#;
/// let file = sources.add("card.xaml", text);
/// let mut tree = UiTree::new();
/// let view = loader
///     .load(&mut tree, &sources, file)
///     .map_err(|diagnostics| diagnostics.render(&sources))?;
/// assert!(tree.get_as::<Border>(view.root).is_some());
/// let title = view.names.get("title").ok_or("the title")?;
/// assert_eq!(
///     tree.get_as::<TextBlock>(title).map(|block| block.text.get()),
///     Some("Welcome".to_owned())
/// );
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "xaml-runtime")]
#[derive(Debug)]
pub struct Loader {
    registry: Registry,
    xaml: artic_xaml_lang::Xaml,
}

#[cfg(feature = "xaml-runtime")]
impl Loader {
    /// A loader over the types linked into the app, reading the URIs of `namespaces`, such as
    /// [`namespaces()`] with the app's own aliases. A file can only name static items marked
    /// `#[ui_static(expose)]`.
    ///
    /// # Errors
    ///
    /// Returns any duplicate types or items reported by [`Registry::from_link_time`].
    pub fn new(namespaces: NamespaceMap) -> Result<Loader, RegistryError> {
        Ok(Loader {
            registry: Registry::from_link_time()?,
            xaml: artic_xaml_lang::Xaml::new(namespaces),
        })
    }

    /// Hot reload reads the app's own views, which can name every item the compiler can.
    #[cfg(all(
        feature = "xaml-hot-reload",
        any(debug_assertions, feature = "testing")
    ))]
    pub(crate) fn for_hot_reload(namespaces: NamespaceMap) -> Result<Self, RegistryError> {
        let mut loader = Self::new(namespaces)?;
        loader.registry = loader
            .registry
            .with_static_reach(artic_registry::StaticReach::Every);
        Ok(loader)
    }

    /// Sets the parsing limits and how many problems each load reports individually.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Loader {
        self.xaml = self.xaml.with_limits(limits);
        self
    }

    /// Reads a UTF-8 view into `sources` for [`Loader::load`] or [`Loader::load_as`].
    /// The caller chooses the path. Relative paths start in the current directory and the
    /// source map keeps the path as given. The loader reads at most one byte beyond
    /// [`Limits::max_size`] to detect a file over the limit.
    ///
    /// ```
    /// use artic::view::SourceMap;
    /// use artic::xaml::{Loader, namespaces};
    ///
    /// let loader = Loader::new(namespaces())?;
    /// let mut sources = SourceMap::new();
    /// let dir = tempfile::tempdir()?;
    /// let path = dir.path().join("card.xaml");
    /// std::fs::write(&path, r#"<Border xmlns="https://artic.rs/ui"/>"#)?;
    /// let file = loader.read_file(&mut sources, &path)
    ///     .map_err(|errors| errors.render(&sources))?;
    /// let mut tree = artic::UiTree::new();
    /// let view = loader.load(&mut tree, &sources, file)
    ///     .map_err(|errors| errors.render(&sources))?;
    /// # assert!(tree.contains(view.root));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// If the file can't be read, exceeds the size limit or contains invalid UTF-8, returns
    /// one diagnostic at the start of an empty source named by `path` in `sources`.
    ///
    /// # Panics
    ///
    /// As [`SourceMap::add`] if the map runs out of source ids.
    pub fn read_file(
        &self,
        sources: &mut SourceMap,
        path: impl AsRef<Path>,
    ) -> Result<SourceId, Diagnostics> {
        let path = path.as_ref();
        let limits = self.xaml.limits();
        let max = limits.max_size();
        let mut read_error = |error: io::Error| {
            problem(
                sources.add(path, ""),
                format!("the view can't be read: {error}"),
            )
        };
        let file = File::open(path).map_err(&mut read_error)?;
        let hint = file.metadata().ok().map(|metadata| metadata.len());
        let Some(bytes) = read_bounded(file, max, hint).map_err(&mut read_error)? else {
            let span = Span::new(sources.add(path, ""), 0, 0);
            return Err(artic_xaml::size_error(limits, span).into());
        };
        let text = String::from_utf8(bytes).map_err(|_| {
            read_error(io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            ))
        })?;
        Ok(sources.add(path, text))
    }

    /// Loads a XAML view without a code type. Returns its root and its named nodes.
    /// To build a view that declares `x:Class`, call [`Loader::load_as`] with the expected type.
    ///
    /// # Errors
    ///
    /// Returns parsing problems in the order the parser reports them. If a fatal error
    /// displaces earlier errors, their summary comes just before the fatal error.
    /// If parsing succeeds, returns the view's problems in source order, including a declared
    /// `x:Class`. Its refusal comes with all checker problems before looking up the code type
    /// or building any node. A summary counts problems beyond the limit. A failed load leaves
    /// no new node in `tree`.
    pub fn load(
        &self,
        tree: &mut UiTree,
        sources: &SourceMap,
        file: SourceId,
    ) -> Result<LoadedView, Diagnostics> {
        self.load_with_type(tree, sources, file, None)
    }

    /// Loads a XAML view that declares `T` as its code type. Its named nodes supply the fields
    /// of the code type built in place of the root element.
    ///
    /// # Errors
    ///
    /// Returns the view's problems as [`Loader::load`] does. An absent or different `x:Class`
    /// is reported with the checker's problems before looking up the code type or building
    /// any node.
    pub fn load_as<T: UiType>(
        &self,
        tree: &mut UiTree,
        sources: &SourceMap,
        file: SourceId,
    ) -> Result<LoadedView, Diagnostics> {
        self.load_with_type(tree, sources, file, Some(T::TYPE_INFO))
    }

    fn load_with_type(
        &self,
        tree: &mut UiTree,
        sources: &SourceMap,
        file: SourceId,
        expected: Option<&'static TypeInfo>,
    ) -> Result<LoadedView, Diagnostics> {
        self.check(sources, file)
            .require_document()?
            .build(tree, expected)
    }

    /// Reads and checks the XAML file `file` of `sources` once, for its code type and then its
    /// build, which [`Loader::load`] makes in one call.
    pub(crate) fn check(
        &self,
        sources: &SourceMap,
        file: SourceId,
    ) -> artic_view_loader::Checked<'_> {
        artic_view_loader::check(
            sources,
            file,
            &self.xaml,
            &self.registry,
            self.xaml.limits().max_errors(),
        )
    }
}

/// Reads through the first byte past `max`, returning `None` if that byte exists.
/// The length hint sizes the buffer without deciding whether the input fits.
#[cfg(feature = "xaml-runtime")]
fn read_bounded(reader: impl Read, max: usize, hint: Option<u64>) -> io::Result<Option<Vec<u8>>> {
    let bound = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    let mut bytes = Vec::new();
    if let Some(len) = hint {
        let capacity = usize::try_from(len.min(bound)).map_err(io::Error::other)?;
        bytes.try_reserve_exact(capacity)?;
    }
    reader.take(bound).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// One error at the start of `source`.
#[cfg(feature = "xaml-runtime")]
fn problem(source: SourceId, message: impl Into<String>) -> Diagnostics {
    Diagnostic::error(Span::new(source, 0, 0), message).into()
}

#[cfg(feature = "xaml-hot-reload")]
#[path = "xaml_hot_reload.rs"]
pub(crate) mod reload;
#[cfg(all(feature = "xaml-hot-reload", feature = "testing"))]
#[doc(hidden)]
pub use reload::testing;
#[cfg(feature = "xaml-hot-reload")]
pub use reload::{HotReload, Reload};

/// `hot_reload!` with the `xaml-hot-reload` feature: starts [`HotReload`] on the app's views
/// folder in the app's debug builds, and evaluates `namespaces` only in its release builds. The
/// `cfg` attributes are part of the expansion, so the app's profile decides.
#[cfg(feature = "xaml-hot-reload")]
#[doc(hidden)]
#[macro_export]
macro_rules! __hot_reload {
    ($namespaces:expr, $on_reload:expr $(,)?) => {{
        #[cfg(debug_assertions)]
        $crate::xaml::HotReload::start(
            $namespaces,
            ::core::option_env!("ARTIC_VIEWS_DIR"),
            $on_reload,
        );
        #[cfg(not(debug_assertions))]
        let _ = $namespaces;
    }};
}

/// `hot_reload!` without the `xaml-hot-reload` feature: evaluates `namespaces` only.
#[cfg(not(feature = "xaml-hot-reload"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __hot_reload {
    ($namespaces:expr, $on_reload:expr $(,)?) => {{
        let _ = $namespaces;
    }};
}

/// Starts view hot reload: `hot_reload!(namespaces, on_reload)` watches the views folder the app's
/// build script compiled, with `HotReload::start`, so each save of a view loads it again and hands
/// it to `on_reload`. An app calls it once, in its build closure before it creates a view.
///
/// The macro needs the `xaml` feature on the app's normal `artic` dependency, in every build: under
/// Cargo's resolver 2 or later (the default from edition 2021) the features of its build-dependency
/// don't reach the app's code, and `xaml` adds no runtime loader.
/// An app turns `xaml-hot-reload` on for development only, as through a feature of its own.
///
/// Hot reload runs in debug builds only: in the app's release builds, with the feature on, the call
/// evaluates `namespaces` and does nothing else, as without the feature, so the binary holds no
/// path of the machine it was built on.
///
/// The service swaps each live view of a saved file in place before `on_reload` hears of it, and
/// owns every node it built. The `on_reload` callback gets the views swapped or the loader's
/// capped report, as `Reload::result` says, and frees nothing. The example only shows the problems.
///
/// Without the `xaml-hot-reload` feature it evaluates `namespaces` and does nothing else, so an
/// app builds with the feature off and every view compiled. `on_reload` isn't compiled then, since
/// the types of its arguments exist only with the feature, which keeps an app without
/// `xaml-runtime` from paying for them (D23). So the callback is checked only in debug builds with
/// the feature: write it as a closure, since a named fn would name `Reload`, which builds without
/// the feature don't have, and give what it uses a use outside it too, since a variable or a static
/// that only the callback uses warns as unused in the other builds.
///
/// ```
/// use artic::xaml::{hot_reload, namespaces};
///
/// let app = artic::App::new(|tree| {
///     hot_reload!(namespaces(), |_tree, reload| {
///         if let Err(problems) = &reload.result {
///             eprintln!("{}", problems.render(&reload.sources));
///         }
///     });
///     artic::element::Application::new().build(tree)
/// });
/// # drop(app);
/// ```
#[doc(inline)]
pub use crate::__hot_reload as hot_reload;

// The registry only knows linked crates, and a crate nothing refers to is left out of the link:
// these keep the crates `ARTIC_UI` names in every app that uses this module.
use artic_controls as _;
use artic_element as _;
use artic_render as _;

pub use artic_xaml::namespaces::ARTIC_UI;

/// A map holding artic's URI, standing for the artic crates that define UI types.
#[must_use]
pub fn namespaces() -> NamespaceMap {
    let mut map = NamespaceMap::new();
    map.alias(
        ARTIC_UI,
        &["artic_element", "artic_controls", "artic_render"],
    );
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "xaml-runtime")]
    mod bounded_read {
        use super::*;

        /// Supplies bytes up to the probe byte and fails if the reader asks for more.
        #[derive(Default)]
        struct Endless {
            pulled: usize,
        }

        impl Read for Endless {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                if self.pulled == 17 && !buffer.is_empty() {
                    return Err(io::Error::other("read past the probe byte"));
                }
                let count = buffer.len().min(17 - self.pulled);
                buffer[..count].fill(b'x');
                self.pulled += count;
                Ok(count)
            }
        }

        // A growing input stops at the first byte beyond the limit.
        #[test]
        fn reads_only_one_extra_byte() {
            let mut reader = Endless::default();
            let result = read_bounded(&mut reader, 16, None).unwrap();
            assert!(result.is_none());
            assert_eq!(reader.pulled, 17);
        }

        // A file exactly at the limit fits in full.
        #[test]
        fn accepts_the_last_byte_at_the_limit() {
            let source = b"0123456789abcdef";
            let bytes = read_bounded(&source[..], 16, Some(16)).unwrap().unwrap();
            assert_eq!(bytes, source[..]);
        }

        // An accurate length hint keeps the source buffer at the size of the file.
        #[test]
        fn reserves_only_the_file_length() {
            let source = io::repeat(b'x').take(100_000);
            let bytes = read_bounded(source, 100_000, Some(100_000))
                .unwrap()
                .unwrap();
            assert_eq!(bytes.len(), 100_000);
            assert_eq!(bytes.capacity(), bytes.len());
        }

        // A stale hint cannot make a small read reserve the whole reported size.
        #[test]
        fn caps_the_reservation_at_the_probe_byte() {
            let bytes = read_bounded(io::empty(), 16, Some(u64::MAX))
                .unwrap()
                .unwrap();
            assert!(bytes.is_empty());
            assert_eq!(bytes.capacity(), 17);
        }

        // An impossible reservation fails before the first read.
        #[test]
        fn reports_a_failed_reservation() {
            let mut reader = Endless::default();
            assert!(read_bounded(&mut reader, usize::MAX, Some(u64::MAX)).is_err());
            assert_eq!(reader.pulled, 0);
        }
    }

    // Each crate artic's URI names is the namespace of a real UI type, so renaming or splitting a
    // crate can't leave the map pointing at nothing.
    #[test]
    fn artic_uri_names_real_namespaces() {
        use artic_registry::UiType;

        let map = namespaces();
        let crates = map.crates(ARTIC_UI).expect("artic's URI");

        assert!(
            crates
                .iter()
                .any(|name| name == <artic_controls::Border as UiType>::TYPE_INFO.namespace())
        );
        assert!(
            crates
                .iter()
                .any(|name| name == <artic_element::Surface as UiType>::TYPE_INFO.namespace())
        );
        assert!(
            crates.iter().any(
                |name| name == <artic_render::SolidColorBrush as UiType>::TYPE_INFO.namespace()
            )
        );
    }

    // artic's URI stands for the crates that define its UI types, the same each time.
    #[test]
    fn facade_maps_the_artic_uri() {
        let map = namespaces();

        assert_eq!(
            map.crates(ARTIC_UI)
                .map(|crates| crates.iter().map(String::as_str).collect::<Vec<_>>()),
            Some(vec!["artic_element", "artic_controls", "artic_render"])
        );
        assert_eq!(namespaces(), map);
    }
}
