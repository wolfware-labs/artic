//! An app whose views its build script compiles, for the compiler's integration tests. It denies
//! `missing_docs`, as an app may, so the compiled views and code types must document what they make
//! public.

#![deny(missing_docs)]

mod namespaces;
pub use namespaces::namespaces;

/// A spacing available to views loaded at run time from this app.
#[artic::ui_static(expose)]
pub const GAP: f32 = 12.0;

/// The compiled views.
pub mod views {
    pub mod app;
    /// `src/views/card.xaml`.
    pub mod card {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/card.rs"));
    }

    /// `src/views/docking.xaml`.
    pub mod docking {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/docking.rs"));
    }

    pub mod login;
    pub mod null_root;

    /// `src/views/presets.xaml`.
    pub mod presets {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/presets.rs"));
    }

    /// `src/views/statics.xaml`.
    pub mod statics {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/statics.rs"));
    }

    /// `src/views/swatches.xaml`.
    pub mod swatches {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/swatches.rs"));
    }

    /// `src/views/values.xaml`.
    pub mod values {
        include!(concat!(env!("OUT_DIR"), "/views/src/views/values.rs"));
    }
}

use artic::controls::TextBlock;
use artic::prelude::Handle;
use views::login::LoginView;

/// The email field, a `pub(crate)` named node reached from outside the code type's module.
pub fn email(view: &LoginView) -> Handle<TextBlock> {
    view.ui.email
}
