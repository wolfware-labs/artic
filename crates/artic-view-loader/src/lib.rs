//! Builds the views of any UI language into a tree at run time.
//!
//! A [`Language`](artic_view::Language) reads a file into a document, and [`load()`] checks it with
//! `artic_view::check` and builds the checked view in a `UiTree`, as a compiled view would build
//! it. The loader creates each node and sets its ordinary and attached properties through the
//! registry before creating its parent. It then links children through each parent's content,
//! working from the root down. It reports up to `max_errors` problems in source order, then a
//! summary of any others. If the language can't read a document, its report passes through
//! unchanged. A view that fails leaves the tree as it was. A view
//! with a code type builds it in the root's place, as a compiled view does: the registry finds the
//! code type by its Rust path, its descriptor creates it from the nodes the view names, and the
//! root's members are set on it. A view that loads comes back as a [`LoadedView`]: its root, in
//! [`Names`] the node of each name it writes, and its code type's descriptor. [`check()`] reads
//! and checks a view once, so [`Checked::code_type`] finds the code type it names without building
//! it, and [`Checked::build`] then builds it from the same read.
//!
//! [`load()`] and [`Checked::build`] build only the code type the caller names.
//! [`Checked::build_as_declared`] builds the one the view names. Use it only for files
//! you trust like the app's own code.
//!
//! [`Checked::build_into`] builds a view into existing nodes of its code type. It skips any
//! target inside another target's content and checks the rest before changing any. Each
//! target it swaps keeps its id, place and own fields and gets its own copy of the content.

mod load;
mod loaded;

pub use artic_core::tree::Names;
pub use load::{Checked, UnknownCodeType, check, load};
pub use loaded::LoadedView;
