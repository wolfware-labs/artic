//! The frame hooks the facade registers on every app's runner.

use artic_platform::Runner;
use artic_render::Renderer;

/// Registers the facade's frame hooks on `runner`.
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register<R: Renderer>(_runner: &mut Runner<R>) {}

/// Registers the facade's frame hooks on `runner`: with hot reload, its after-drain hook.
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register<R: Renderer>(runner: &mut Runner<R>) {
  crate::xaml::reload::register(runner);
}
