//! View hot reload: [`HotReload`] watches the app's views folder from a thread of its own, and
//! each view file saved there loads again on the UI thread.
//!
//! The service that does it is compiled in debug builds, and in any build with the facade's
//! `testing` feature on; in the others [`HotReload::start`] only logs that hot reload is off, and
//! a view builds through its compiled `build`.

use super::NamespaceMap;
use crate::view::{Diagnostics, SourceMap};
use artic_core::tree::{NodeId, UiTree};
use std::path::{Path, PathBuf};

#[cfg(any(debug_assertions, feature = "testing"))]
#[path = "xaml_hot_reload_service.rs"]
mod service;
#[cfg(feature = "testing")]
pub use service::testing;
pub(crate) use service::{BuildGuard, create_view, register};

/// The result of reloading a file, or a load failure when `create` builds a new view.
/// The app's `on_reload` callback receives the loader's capped report for this file.
#[derive(Debug)]
pub struct Reload {
    /// The file's path under the watched folder, where the watcher or the start scan found it: a
    /// link there is the link's path, not the file it names.
    pub file: PathBuf,
    /// The file's source, which the diagnostics render against.
    pub sources: SourceMap,
    /// The roots of the views the file was swapped into, in the order `create` built them. An error
    /// holds up to 20 problems with the file and a summary of any others. If a fatal error
    /// displaces earlier errors, their summary comes just before the fatal error. If a live
    /// view fails its check, the reason follows the file's report, for at most 22 entries.
    /// On error no view changed and the tree holds no node the load made.
    /// Each root is a live view of the code type the file names, which kept its node while its
    /// content was built from the file again ([`HotReload`] says what a swap keeps), so these are
    /// the app's hook to set again what its code set inside them. A file that names no code type,
    /// that another file also names, or whose code type has no live view swaps none. In each case
    /// the service builds the file to find its problems and frees the root. A view that the swap of
    /// another view of its type freed with that view's content isn't listed. The service owns every
    /// node it built: `on_reload` frees none.
    pub result: Result<Vec<NodeId>, Diagnostics>,
}

/// Watches the app's views folder, loads each view file saved there again on the UI thread, swaps
/// the live views it builds in place, and tells the app.
///
/// An app starts it with [`hot_reload!`](crate::xaml::hot_reload) in its build closure, before it
/// creates a view. It reads each `.xaml` file under the folder once to find the code type its
/// `x:Class` names, so a code type's `create` builds from the file that names it; a code type no
/// file names, or two files do, and a view whose file fails to load, builds through its compiled
/// `build`.
///
/// Hot reload uses the default [`Limits`](crate::xaml::Limits) except for `max_errors`, which
/// is 20, the alert's budget for one file. This applies even if the compiler used higher
/// limits. An over-limit file found during the initial scan leaves the view on its compiled
/// `build`. If a load or a save exceeds a limit, `on_reload` receives the problem. A new view
/// uses its compiled `build` and live views stay unchanged.
///
/// After processing reloads and their callbacks, the runner updates the alert in each window
/// from the current service. The alert shows the last saved file that still fails in full,
/// with all headlines in report order, including any summary. A failed save takes priority
/// over a failed `create`. If only creates have failed, the file whose first failure was most
/// recent appears in full. Another `create` refreshes its report without changing its place.
///
/// The alert then shows the first headline from each of up to four other failing files in
/// path order and counts any files left out. When the first file loads successfully, the
/// same rule picks its replacement. A headline can wrap.
/// The alert takes no focus or pointer input. Its accessible name is the displayed text.
///
/// The service groups and sorts failures by resolved path, using the reported path if resolution
/// fails. A successful load clears that file's entry. Removing a file alone schedules no load.
/// If a file disappears while a reload is pending, the service clears the entry for the path
/// it can still determine. A removed link can leave its target's entry until a successful load
/// of that target or a restart. The alert disappears when the current service has no failures.
///
/// The watcher runs on a thread of its own and holds only paths; each burst of writes to a
/// `.xaml` file, once 100 ms pass with no other, sends the file to the service, which wakes the UI
/// thread when nothing sent waits there yet, and the file loads there through a
/// [`Loader`](crate::xaml::Loader) and `on_reload` gets the result. What the watcher sent a service
/// goes with it when hot reload stops or starts again.
///
/// A save swaps every live view of the code type the file names in place, once the whole file has
/// loaded. Each view keeps its node, so the handle `create` returned still names it, and it keeps
/// its place in its parent, the code type's own fields, and the values set on it from outside the
/// file, but for those the file's root sets; a value the old file set on the root that the new one
/// no longer sets keeps its old value until the app restarts. Every node inside the view is built
/// from the file again, so text, children or handlers that code set on them after `create` are
/// gone: [`Reload::result`] lists the views swapped, for the app to set them again. Every view is
/// checked first (in the tree, of the code type, which can be rebuilt in place, with logical and
/// visual children that agree), so a file that fails, or a view that fails a check, changes no
/// view. A view that code put under another view of its type, through either tree, isn't swapped:
/// the other view's swap frees it with its content, as [`UiTree::free`] frees every node under a
/// node in either tree. The service records the views `create` builds while it runs, so a view
/// built before hot reload started, or started again, isn't swapped. A node id names no tree. If
/// an id from another tree names a view of the same code type in the app's tree, it counts as
/// that view, which is recorded once. The service drops ids that are missing or name another type
/// in the app's tree, so those ids cannot cause a reload to fail.
///
/// It holds nothing and isn't built: the service lives on the UI thread from
/// [`start`](HotReload::start).
#[derive(Debug)]
#[non_exhaustive]
pub struct HotReload;

impl HotReload {
    /// Starts watching `dir` and everything under it, links to folders aside, on the current
    /// thread, the UI thread, loading views with the URIs of `namespaces` and handing each reload
    /// to `on_reload`. A later call replaces this one and stops its watcher. The runner of the app
    /// whose build closure started the service ends it when the runner drops, or ends any service
    /// that replaced it while that app ran; if the build closure panics, the service ends as the
    /// panic leaves `run`. One started while an app runs that replaces none of those, as by an
    /// event handler of an app whose build closure started none, is held by no runner: it lasts
    /// until a later call replaces it. One started outside any app, as in `main` before `run`, is
    /// held by the runner of the next app run on the thread. One app runs at a time: an app run
    /// while another's runner lives is refused before its build closure runs, so it starts no
    /// service and takes no hold.
    ///
    /// A link in `dir` to a file outside it is a view, but on Linux, Android, macOS and Windows a
    /// save to that file doesn't hot reload: the OS reports the write against the file's own
    /// folder, which isn't watched. Creating or replacing the link reloads it; removing it removes
    /// the view.
    ///
    /// Hot reload is a development aid that never stops the app: with no `dir`, or when the loader
    /// or the watcher can't be made, nothing is watched, the reason is logged, and every view
    /// builds through its compiled `build`.
    ///
    /// This method watches files only when the facade has debug assertions enabled. In a
    /// custom profile the app and the facade can differ. The `hot_reload!` macro checks the
    /// app's debug assertions before calling this method. Without debug assertions the facade
    /// omits the watcher and overlay unless `testing` is enabled for tests and benchmarks.
    pub fn start(
        namespaces: NamespaceMap,
        dir: Option<impl AsRef<Path>>,
        on_reload: impl FnMut(&mut UiTree, Reload) + 'static,
    ) {
        service::start(namespaces, dir.as_ref().map(AsRef::as_ref), on_reload);
    }
}

/// What stands in for the service in the builds without it: a view builds through its compiled
/// `build`, no hook is registered, and [`HotReload::start`](super::HotReload::start) only logs that
/// hot reload is off.
#[cfg(not(any(debug_assertions, feature = "testing")))]
mod service {
    use super::{NamespaceMap, Reload};
    use artic_core::tree::{Handle, UiTree};
    use artic_element::ElementKind;
    use artic_platform::Runner;
    use artic_registry::UiType;
    use artic_render::Renderer;
    use std::path::Path;
    use {notify as _, thiserror as _};

    /// Logs that hot reload is off: this build holds no service to start.
    pub(super) fn start(
        _namespaces: NamespaceMap,
        _dir: Option<&Path>,
        _on_reload: impl FnMut(&mut UiTree, Reload) + 'static,
    ) {
        log::debug!("view hot reload is off: this is a release build");
    }

    /// Builds the view of the code type `T` in `tree` with its compiled `build`: this build holds
    /// no service to load it from a file.
    #[inline]
    pub(crate) fn create_view<T: ElementKind + UiType>(
        tree: &mut UiTree,
        build: fn(&mut UiTree) -> Handle<T>,
    ) -> Handle<T> {
        build(tree)
    }

    /// Holds nothing while an app builds: this build holds no service.
    pub(crate) struct BuildGuard;

    impl BuildGuard {
        /// Takes no hold: this build holds no service.
        #[inline]
        pub(crate) fn new() -> BuildGuard {
            BuildGuard
        }
    }

    /// Registers no hook: this build holds no service.
    pub(crate) fn register<R: Renderer>(_runner: &mut Runner<R>, _build: BuildGuard) {}
}
