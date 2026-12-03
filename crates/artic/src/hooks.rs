//! The frame hooks the facade registers on every app's runner.

use artic_platform::Runner;
use artic_render::Renderer;

/// Registers the facade's frame hooks on `runner`.
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register<R: Renderer>(_runner: &mut Runner<R>) {}

/// Registers the facade's frame hooks on `runner`: with hot reload, the after-drain hook that
/// loads the view files saved since the last call.
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register<R: Renderer>(runner: &mut Runner<R>) {
  runner.hooks().after_drain(crate::xaml::reload::reload_due);
}
