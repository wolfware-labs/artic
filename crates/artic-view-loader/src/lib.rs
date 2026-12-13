//! Builds the views of any UI language into a tree at run time.
//!
//! A [`Language`](artic_view::Language) reads a file into a document, and [`load()`] checks it with
//! `artic_view::check` and builds the checked view in a `UiTree`, as a compiled view would build
//! it: each element created from its type's descriptor, its properties set from their text
//! through the registry's property access, its children added through its content, and its
//! attached properties set before its parent adds it. Every problem the view has is reported
//! in one call, in the compiler's words, and a view that fails leaves the tree as it was. A view
//! with a code type builds it in the root's place, as a compiled view does: the registry finds the
//! code type by its Rust path, its descriptor creates it from the nodes the view names, and the
//! root's members are set on it. A view that loads comes back as a [`LoadedView`]: its root, in
//! [`Names`] the node of each name it writes, and its code type's descriptor. [`check()`] reads
//! and checks a view once, so [`Checked::code_type`] finds the code type it names without building
//! it, and [`Checked::build`] then builds it from the same read. [`Checked::build_into`] builds a
//! view with a code type into a node of that type the tree already holds, in place of its content,
//! so the node keeps its id, its place and its own fields, as hot reload swaps a view in place;
//! [`Checked::check_into`] checks a node against the same rules without building anything.

mod load;
mod loaded;

pub use load::{Checked, check, load};
pub use loaded::{LoadedView, Names};
