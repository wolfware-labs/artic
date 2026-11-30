//! - `xaml`: the namespace URIs XAML views use.
//! - `xaml-compiler`: the short form for XAML views.
//! - `xaml-runtime`: loads XAML views at run time.
#[cfg(any(feature = "view-compiler", feature = "xaml-runtime"))]
pub mod loader {}
#[cfg(feature = "xaml")]
pub mod xaml;
