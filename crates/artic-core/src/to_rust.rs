//! [`ToRust`]: values that write the Rust expression that builds them, for code generated at
//! build time.
//!
//! - [`ToRust`]: the trait, implemented here for the standard types a value can hold.
//! - [`RustExpr`]: the string builder an impl writes into.
//! - [`Written`]: how a UI language writes a value, as text, an object or a child element, which
//!   picks the conversions a property of that type is loaded with.

mod route;
mod rust_expr;
mod std_impls;

pub use route::{AsChild, AsObject, AsTemplate, AsText, RefusesObject, TakesObject, Written};
pub use rust_expr::RustExpr;

/// A value that can write the Rust expression that builds it, for code generated at build time.
///
/// A build script parses the text once through [`Written::from_text`] and writes the value into
/// the code it generates. Types that use the default `FromStr` parser can register it with
/// [`text_value!`](crate::text_value). An impl names its own type with
/// [`RustExpr::type_path`] and `env!("CARGO_CRATE_NAME")`, and standard types in full with
/// [`RustExpr::raw`].
pub trait ToRust {
    /// Writes an expression that evaluates to this value.
    fn to_rust(&self, out: &mut RustExpr);
}
