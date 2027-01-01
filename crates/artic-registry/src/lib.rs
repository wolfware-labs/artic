//! Type registry that lets UI languages find artic types and their properties.
//!
//! The derive adds a [`TypeInfo`] to [`UI_TYPES`] unless the type is marked `#[ui(unregistered)]`.
//! The linker gathers the entries, and [`Registry::from_link_time`] indexes them for lookup.
//! Constants and immutable statics register separately in [`UI_STATICS`].
//!
//! The `literals` feature fills [`PropertyInfo::literal`], for a code generator in a build script,
//! and the `access` feature fills [`PropertyInfo::access`], [`AttachedPropertyInfo::access`] and,
//! for a view's code type, [`TypeInfo::from_view`] and [`TypeInfo::rebind_view`], for a runtime
//! loader.

#[doc(hidden)]
pub mod __private;
mod access;
mod collection;
mod defaults;
mod descriptors;
mod registry;
mod template;
mod value;
mod value_error;
mod view_error;
mod with_children;

pub use access::PropertyAccess;
/// How a UI language writes a property's value type, re-exported beside [`ToRust`] for a value
/// type of an app's own.
pub use artic_core::{AsChild, AsObject, AsTemplate, AsText, RefusesObject, TakesObject, Written};
/// What [`PropertyInfo::literal`] writes with, re-exported so a code generator needs only this
/// crate.
pub use artic_core::{RustExpr, ToRust};
pub use collection::{UiCollection, check_child, is_a, type_names};
pub use defaults::OverrideDefaults;
pub use descriptors::{
    ArgInfo, AttachedPropertyInfo, AttachedTarget, ContentInfo, ContentMethod, EventInfo, FromView,
    HasGroup, PropertyGroup, PropertyGroupInfo, PropertyInfo, PropertyRef, RebindView, StaticInfo,
    TypeInfo, TypeKind, UiType, ValueProviderInfo, Whitespace, WriteLiteral, crate_and_item,
    crate_of,
};
pub use registry::{Duplicate, Entries, Lookup, Registry, RegistryError, StaticReach};
pub use template::{ControlTemplate, TemplateError, TemplateInstance};
pub use value::{ANOTHER_OBJECT, FromUiObject, UiValue};
pub use value_error::ValueError;
pub use view_error::ViewError;
pub use with_children::WithChildren;

#[doc(hidden)]
pub use linkme;
use linkme::distributed_slice;

/// Every [`TypeInfo`] registered by the crates linked into the binary.
///
/// The `UiType` derive adds one entry per type unless it is marked `#[ui(unregistered)]`.
/// To add an entry by hand, use [`register_type!`]:
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::PropertyVisitor;
/// use artic_core::tree::{NodeId, UiTree};
/// use artic_registry::{Registry, TypeInfo, is_a};
///
/// #[derive(Debug)]
/// struct Gauge;
/// impl Object for Gauge {
///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
/// }
///
/// static GAUGE: TypeInfo = TypeInfo::node("Gauge", "my_app::views::Gauge", is_a::<Gauge>)
///     .with_new(|tree: &mut UiTree| -> NodeId { tree.alloc(Box::new(Gauge)) });
///
/// artic_registry::register_type!(GAUGE);
///
/// let registry = Registry::from_link_time().expect("no duplicates");
/// assert!(registry.type_by_rust_path("my_app::views::Gauge").is_some());
/// ```
///
/// # Linking rules
///
/// The linker only gathers entries from crates that are part of the link, and two cases leave a
/// crate out without any error:
///
/// 1. **A crate that nothing references isn't linked.** rustc drops a dependency the code never
///    names, before the linker runs, so its entries disappear even though it is in `Cargo.toml`.
///    Naming it once keeps it: `use my_widgets as _;`.
/// 2. **An iOS static library needs `-force_load`.** `ld` only loads the archive members that
///    resolve a symbol it needs, and nothing refers to the members holding entries. Pass
///    `-force_load` with the archive, and pass the archive only once.
///
/// Entries survive fat and thin LTO, `codegen-units = 1`, `--gc-sections` and `-dead_strip`, and an
/// Android `cdylib` needs nothing extra.
#[distributed_slice]
pub static UI_TYPES: [&'static TypeInfo];

/// Adds a [`TypeInfo`] `static` to [`UI_TYPES`].
///
/// The crate calling it needs no `linkme` dependency of its own, and one module can register
/// several types. The entry only reaches the registry if the calling crate is linked; see the
/// linking rules on [`UI_TYPES`].
///
/// # Examples
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::PropertyVisitor;
/// use artic_core::tree::{NodeId, UiTree};
/// use artic_registry::{Registry, TypeInfo, is_a};
///
/// #[derive(Debug)]
/// struct Dial;
/// impl Object for Dial {
///     fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
/// }
///
/// static DIAL: TypeInfo = TypeInfo::node("Dial", "my_app::views::Dial", is_a::<Dial>)
///     .with_new(|tree: &mut UiTree| -> NodeId { tree.alloc(Box::new(Dial)) });
///
/// artic_registry::register_type!(DIAL);
///
/// let registry = Registry::from_link_time().expect("no duplicates");
/// assert!(registry.type_by_name("my_app", "Dial").found().is_some());
/// ```
#[macro_export]
macro_rules! register_type {
    ($info:path) => {
        const _: () = {
            #[$crate::linkme::distributed_slice($crate::UI_TYPES)]
            #[linkme(crate = $crate::linkme)]
            static ENTRY: &$crate::TypeInfo = &$info;
        };
    };
}

/// Every registered constant and immutable static linked into the binary.
///
/// The linking rules on [`UI_TYPES`] apply here too.
#[distributed_slice]
pub static UI_STATICS: [&'static StaticInfo];

/// Adds a [`StaticInfo`] descriptor to [`UI_STATICS`] without a direct dependency on `linkme`.
#[macro_export]
macro_rules! register_static {
    ($info:path) => {
        const _: () = {
            #[$crate::linkme::distributed_slice($crate::UI_STATICS)]
            #[linkme(crate = $crate::linkme)]
            static ENTRY: &$crate::StaticInfo = &$info;
        };
    };
}
