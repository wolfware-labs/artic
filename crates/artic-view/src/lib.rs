//! The view every UI language reads its files into, and the checks it goes through.
//!
//! A language's front end reads a file into a [`Document`]: its elements with their types looked
//! up in the registry, and their members as written. [`check()`] finds each member on its type and
//! returns a [`CheckedView`], which a back end builds: the compiler writes it as Rust, and the
//! runtime loader builds it into a tree. A language implements [`Language`] to reach both.
//!
//! The `testing` feature adds `testing`: hand-built types and documents for this crate's tests
//! and those of the crates over it.

mod check;
mod conversion;
pub mod document;
mod language;
mod names;
#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod testing;
pub mod unsupported;

pub use check::{
    CheckedAttached, CheckedContent, CheckedElement, CheckedName, CheckedValue, CheckedView,
    FieldVisibility, check,
};
pub use conversion::{app_crate_help, conversion_error, null_error, unknown_static, value_error};
pub use document::Document;
pub use language::Language;
pub use names::field_name;
