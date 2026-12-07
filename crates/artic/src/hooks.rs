//! The frame hooks the facade registers on every app's runner.

use artic_platform::Runner;
use artic_render::Renderer;

/// What the facade holds while an app builds, before its runner exists: nothing.
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) struct BuildGuard;

/// What the facade holds while an app builds, before its runner exists: hot reload's hold, which
/// ends a service the build started if the runner is never made, as when the build panics.
#[cfg(feature = "xaml-hot-reload")]
pub(crate) use crate::xaml::reload::BuildGuard;

/// Takes the facade's hold before an app's build closure runs.
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn guard_build() -> BuildGuard {
    BuildGuard
}

/// Takes the facade's hold before an app's build closure runs: hot reload's.
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn guard_build() -> BuildGuard {
    BuildGuard::new()
}

/// Registers the facade's frame hooks on `runner`, which takes over `build`'s hold.
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register<R: Renderer>(_runner: &mut Runner<R>, _build: BuildGuard) {}

/// Registers the facade's frame hooks on `runner`, which takes over `build`'s hold: with hot
/// reload, its after-drain hook.
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register<R: Renderer>(runner: &mut Runner<R>, build: BuildGuard) {
    crate::xaml::reload::register(runner, build);
}
