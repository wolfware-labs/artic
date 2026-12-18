//! The winit host for artic: desktop windows and the event loop on Windows, macOS and Linux.
//!
//! A launcher passes [`Host`] to `artic::run` with a renderer and the app, or to
//! `artic_platform::run` with a `Runner`. It implements `artic_platform::Host`, and no `winit`
//! type appears in its public items outside the hidden `testing` module, which only its benches
//! use. The design is `docs/design/host.md`.

mod accessibility;
mod displays;
mod driver;
mod error;
mod host;
mod input;
mod keys;
mod surfaces;
mod translate;
mod window;

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod testing;

pub use error::Error;
pub use host::Host;
