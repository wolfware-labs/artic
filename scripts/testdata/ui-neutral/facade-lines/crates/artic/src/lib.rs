//! - `xaml`: the namespace URIs XAML views use.
//! - `xaml-compiler`: the short form for XAML views.
//! - `xaml-runtime`: loads XAML views at run time.
//! - `xaml-hot-reload`: loads XAML views again when they change.
#[cfg(any(feature = "view-compiler", feature = "view-loader"))]
pub mod loader {}
#[cfg(feature = "xaml")]
pub mod xaml;
