use crate::tree::NodeId;
use std::fmt::Display;
use std::str::FromStr;

/// How a UI language writes a value of this type, and whether a staged object can become one.
///
/// A property's value type implements it, and the code a UI type's derive generates picks the
/// value's conversions by its two associated types. Text goes through [`Written::from_text`],
/// which calls [`FromStr`] by default. A text value can use [`text_value!`](crate::text_value)
/// alongside its [`FromStr`] and [`ToRust`](crate::ToRust) implementations.
///
/// ```
/// use artic_core::{RustExpr, ToRust};
/// use std::str::FromStr;
///
/// #[derive(Debug, Clone, PartialEq)]
/// struct Percent(f32);
///
/// impl FromStr for Percent {
///     type Err = std::num::ParseFloatError;
///
///     fn from_str(text: &str) -> Result<Percent, Self::Err> {
///         text.trim_end_matches('%').parse().map(Percent)
///     }
/// }
///
/// impl ToRust for Percent {
///     fn to_rust(&self, out: &mut RustExpr) {
///         out.call(env!("CARGO_CRATE_NAME"), "Percent", &[&self.0]);
///     }
/// }
///
/// artic_core::text_value!(Percent);
/// ```
///
/// `#[derive(UiEnum)]` and `#[derive(UiType)]` implement it for the types they derive. A node type
/// that implements `UiType` by hand implements it with
/// [`node_type_value!`](crate::node_type_value); a value type that implements `UiType` by hand,
/// taken from a staged object through `FromUiObject`, writes the impl out with [`AsObject`] and
/// [`TakesObject`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be written in a UI language",
    label = "neither text, an object nor a child element",
    note = "derive `UiType` or `UiEnum`; a node type implementing `UiType` by hand adds `artic::core::node_type_value!({Self})`, a hand-written value type writes the impl with `TakesObject`, and a type set from text implements `FromStr` and `ToRust` and adds `artic::core::text_value!({Self})` (`artic_core::` without the `artic` crate)"
)]
pub trait Written {
    /// How the value is written: [`AsText`], [`AsObject`], [`AsChild`] or [`AsTemplate`].
    type As;
    /// [`TakesObject`] when a staged object becomes this value, else [`RefusesObject`].
    type FromObject;

    /// Parses text from a UI language. By default this calls [`FromStr`] and displays its error.
    /// A standard type such as `bool` can override this when its UI spelling differs from Rust's.
    fn from_text(text: &str) -> Result<Self, String>
    where
        Self: Sized + FromStr,
        <Self as FromStr>::Err: Display,
    {
        Self::from_str(text).map_err(|error| error.to_string())
    }
}

/// The value is written as text, which parses into it and is written back as Rust.
#[derive(Debug)]
pub enum AsText {}

/// The value is a UI type, written as an object.
#[derive(Debug)]
pub enum AsObject {}

/// The value is a child element, filled in by the element written inside.
#[derive(Debug)]
pub enum AsChild {}

/// The value is a control template, written as a template element.
#[derive(Debug)]
pub enum AsTemplate {}

/// A staged object becomes the value.
#[derive(Debug)]
pub enum TakesObject {}

/// No staged object becomes the value: one given is taken out of the tree and refused.
#[derive(Debug)]
pub enum RefusesObject {}

/// Implements [`Written`] for text values that implement [`FromStr`] and [`ToRust`](crate::ToRust).
/// [`Written::from_text`] uses the default [`FromStr`] parser. These values refuse staged objects.
#[macro_export]
macro_rules! text_value {
    ($($ty:ty),+ $(,)?) => {$(
        impl $crate::Written for $ty {
            type As = $crate::AsText;
            type FromObject = $crate::RefusesObject;
        }
    )+};
}

/// Implements [`Written`] for each type given as a node type that implements `UiType` by hand:
/// written as an object, and never taken from one, since its objects stay in the tree. A value type
/// that implements `UiType` by hand writes the impl out instead, with [`AsObject`] and
/// [`TakesObject`], so the loader moves its staged object into the property.
///
/// Each property `#[derive(UiType)]` or `#[derive(UiProperties)]` declares with an object type
/// checks, at compile time, that the type's `TypeInfo::kind` fits the impl: `TypeKind::Value` with
/// `TakesObject`, `TypeKind::Node` with `RefusesObject`. The check fires at that property, not
/// here, so a type no derived property holds isn't checked.
#[macro_export]
macro_rules! node_type_value {
    ($($ty:ty),+ $(,)?) => {$(
        impl $crate::Written for $ty {
            type As = $crate::AsObject;
            type FromObject = $crate::RefusesObject;
        }
    )+};
}

impl Written for NodeId {
    type As = AsChild;
    type FromObject = RefusesObject;
}
