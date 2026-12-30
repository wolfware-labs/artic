//! Items the UI derives and `#[ui_static]` name. Not part of the stable API.

use crate::ControlTemplate;
use crate::value::check_staged;
use std::fmt::Display;
use std::marker::PhantomData;
use std::str::FromStr;

pub use crate::{
    ArgInfo, AttachedPropertyInfo, AttachedTarget, ContentInfo, ContentMethod, EventInfo,
    FromUiObject, HasGroup, OverrideDefaults, PropertyAccess, PropertyGroup, PropertyGroupInfo,
    PropertyInfo, PropertyRef, RustExpr, StaticInfo, ToRust, TypeInfo, TypeKind, UiCollection,
    UiType, UiValue, ValueError, ValueProviderInfo, ViewError, Whitespace, WithChildren,
    check_child, is_a, register_static, register_type,
};
pub use artic_core::event::Event;
pub use artic_core::property::{
    Affects, AttachedKey, Inheritance, ParseEnumError, Precedence, Property, PropertyKey,
    PropertyVisitor, SharedKey, inherit,
};
pub use artic_core::tree::{Handle, NodeId, UiTree};
pub use artic_core::{
    AsChild, AsObject, AsTemplate, AsText, Object, RefusesObject, TakesObject, Written,
};

/// What `literal` returns for a property whose value is an element.
pub(crate) const TAKES_AN_ELEMENT: &str = "this property takes an element, not text";

/// What `literal` returns for a property whose value is a template.
const TAKES_A_TEMPLATE: &str = "this property takes a template, not text";

/// What a property's thunks say they were given as text, for [`ValueError::WrongType`].
pub(crate) const TEXT: &str = "text";
/// What a property's thunks say they were given as a node, for [`ValueError::WrongType`].
const AN_ELEMENT: &str = "an element";
/// What a property's `set_object` says it was given when its value type isn't taken from an object.
const AN_OBJECT: &str = "an object";

/// How a property's thunks turn what the loader holds into the value type `V`. The value's
/// [`Route`] gives it, so a property whose type can't be written in a UI language fails at that
/// one route, and its thunks report the same error at the same place.
#[derive(Debug)]
pub struct ValueOps<V> {
    /// Parses text, or says it didn't parse as `expected`.
    pub parse: fn(&str, &'static str) -> std::result::Result<V, ValueError>,
    /// Takes a node as the value, or refuses it.
    pub node: fn(NodeId, &'static str) -> std::result::Result<V, ValueError>,
}

/// How a property's `literal` writes text written in a UI language as Rust, for a value of type
/// `V`. The value's [`Route::literal_ops`] gives it.
#[derive(Debug)]
pub struct LiteralOps<V> {
    /// Parses text and writes the value it gives, or says why it can't.
    pub write: fn(&str, &mut RustExpr) -> std::result::Result<(), String>,
    /// The value type the text parses as.
    pub value: PhantomData<V>,
}

/// The `LiteralOps` of a value that is an element: they refuse text.
fn element_literal_ops<V>() -> LiteralOps<V> {
    LiteralOps {
        write: |_, _| Err(TAKES_AN_ELEMENT.to_owned()),
        value: PhantomData,
    }
}

/// An object or a template takes neither text nor a child node.
fn refuse_text_and_node<V>() -> ValueOps<V> {
    ValueOps {
        parse: not_text,
        node: not_a_node,
    }
}

/// Refuses a node for a property that cannot hold one.
fn not_a_node<V>(_node: NodeId, expected: &'static str) -> std::result::Result<V, ValueError> {
    Err(ValueError::WrongType {
        expected,
        found: AN_ELEMENT,
    })
}

/// Refuses text for a property that takes an element or a template.
fn not_text<V>(_text: &str, expected: &'static str) -> std::result::Result<V, ValueError> {
    Err(ValueError::WrongType {
        expected,
        found: TEXT,
    })
}

/// The conversions of a value written as the marker `Self` says, for the value type `V`: generated
/// code names them as `<<V as Written>::As as Route<V>>`, so the value type alone picks them, and
/// no method lookup or trait in scope where the code expands takes part.
///
/// The derive checks every property's value type outside the thunks the `access` feature keeps, so
/// a type a UI language can't write fails to compile with the feature off too:
///
/// ```compile_fail,E0277
/// use artic_core::property::Property;
/// use artic_macros::UiType;
///
/// #[derive(Debug, Default, PartialEq)]
/// struct Telemetry;
///
/// #[derive(Debug, UiType)]
/// struct Gauge {
///     #[ui]
///     reading: Property<Telemetry>,
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{V}` can't be written the way its `Written` impl says",
    note = "a text value (`AsText`) implements `FromStr` and `ToRust`, an object (`AsObject`) implements `UiType`, only `NodeId` is written as a child (`AsChild`), and a control template uses `AsTemplate`"
)]
pub trait Route<V> {
    /// Gives the thunks' conversions from text and from a node.
    fn value_ops() -> ValueOps<V>;

    /// Gives the literal's conversion: parse text and write the value it gives, or refuse it.
    fn literal_ops() -> LiteralOps<V>;
}

impl<V> Route<V> for AsText
where
    V: Written + FromStr + ToRust,
    V::Err: Display,
{
    fn value_ops() -> ValueOps<V> {
        ValueOps {
            parse: |text, expected| {
                V::from_text(text).map_err(|message| ValueError::Parse { expected, message })
            },
            node: not_a_node,
        }
    }

    fn literal_ops() -> LiteralOps<V> {
        LiteralOps {
            write: |text, out| {
                V::from_text(text)?.to_rust(out);
                Ok(())
            },
            value: PhantomData,
        }
    }
}

/// Text and a node are both refused: the value is an object, which the loader moves in as one.
impl<V: UiType> Route<V> for AsObject {
    fn value_ops() -> ValueOps<V> {
        refuse_text_and_node()
    }

    fn literal_ops() -> LiteralOps<V> {
        element_literal_ops()
    }
}

/// Text is refused; a node is the value.
impl Route<NodeId> for AsChild {
    fn value_ops() -> ValueOps<NodeId> {
        ValueOps {
            parse: not_text,
            node: |node, _| Ok(node),
        }
    }

    fn literal_ops() -> LiteralOps<NodeId> {
        element_literal_ops()
    }
}

/// A template needs its own factory. Neither text nor a node supplies one.
impl Route<ControlTemplate> for AsTemplate {
    fn value_ops() -> ValueOps<ControlTemplate> {
        refuse_text_and_node()
    }

    fn literal_ops() -> LiteralOps<ControlTemplate> {
        LiteralOps {
            write: |_, _| Err(TAKES_A_TEMPLATE.to_owned()),
            value: PhantomData,
        }
    }
}

/// The routes a value type's plain field may take: text or an object, never a node, since a value
/// taken out of the tree would leave the node with no owner.
#[diagnostic::on_unimplemented(
    message = "a value's `#[ui]` fields are plain data, not a `NodeId`",
    label = "its node would stay in the tree with no owner once the value is taken out"
)]
pub trait PlainRoute<V>: Route<V> {
    /// Gives the thunks' conversions, as [`Route::value_ops`] does, for a plain field.
    fn plain_value_ops() -> ValueOps<V> {
        Self::value_ops()
    }
}

impl<V> PlainRoute<V> for AsText where AsText: Route<V> {}

impl<V> PlainRoute<V> for AsObject where AsObject: Route<V> {}

/// The routes of a registered static item. A node id belongs to a particular tree.
#[diagnostic::on_unimplemented(
    message = "`#[ui_static]` needs a text or object value, not a `NodeId`",
    label = "a node id belongs to a single tree"
)]
pub trait StaticRoute<V>: Route<V> {}

impl<V> StaticRoute<V> for AsText where AsText: Route<V> {}

impl<V> StaticRoute<V> for AsObject where AsObject: Route<V> {}

/// How a staged object becomes a value of type `V`, as the marker `Self` says: generated code
/// names it as `<<V as Written>::FromObject as ObjectRoute<V>>`.
///
/// The derive checks every property's object route outside the thunks the `access` feature keeps,
/// so a value type whose `Written` impl says it takes objects but which can't be taken from one
/// fails to compile with the feature off too:
///
/// ```compile_fail,E0277
/// use artic_core::property::Property;
/// use artic_core::{AsText, RustExpr, TakesObject, ToRust, Written};
/// use artic_macros::UiType;
/// use std::convert::Infallible;
/// use std::str::FromStr;
///
/// #[derive(Debug, Default, PartialEq)]
/// struct Telemetry;
///
/// impl FromStr for Telemetry {
///     type Err = Infallible;
///
///     fn from_str(_text: &str) -> Result<Self, Self::Err> {
///         Ok(Telemetry)
///     }
/// }
///
/// impl ToRust for Telemetry {
///     fn to_rust(&self, out: &mut RustExpr) {
///         out.raw("Telemetry");
///     }
/// }
///
/// impl Written for Telemetry {
///     type As = AsText;
///     type FromObject = TakesObject;
/// }
///
/// #[derive(Debug, UiType)]
/// struct Gauge {
///     #[ui]
///     reading: Property<Telemetry>,
/// }
/// ```
///
/// An attached property's value type is checked the same way:
///
/// ```compile_fail,E0277
/// use artic_core::{AsText, RustExpr, TakesObject, ToRust, Written};
/// use artic_macros::UiType;
/// use std::convert::Infallible;
/// use std::str::FromStr;
///
/// #[derive(Debug, Clone, Default, PartialEq)]
/// struct Telemetry;
///
/// impl FromStr for Telemetry {
///     type Err = Infallible;
///
///     fn from_str(_text: &str) -> Result<Self, Self::Err> {
///         Ok(Telemetry)
///     }
/// }
///
/// impl ToRust for Telemetry {
///     fn to_rust(&self, out: &mut RustExpr) {
///         out.raw("Telemetry");
///     }
/// }
///
/// impl Written for Telemetry {
///     type As = AsText;
///     type FromObject = TakesObject;
/// }
///
/// #[derive(Debug, UiType)]
/// #[ui(attached(name = "Reading", ty = Telemetry, target = any))]
/// struct Gauge;
/// ```
pub trait ObjectRoute<V> {
    /// Whether a concrete field needs an object conversion.
    const CONVERT: bool = false;

    /// The object types the checker can accept as a value of this type.
    fn objects() -> &'static [&'static TypeInfo];

    /// Gives the conversion that takes the staged object out of the tree as the value of the
    /// owner's property, or refuses it.
    fn object_ops() -> ObjectOps<V>;
}

impl<V: FromUiObject> ObjectRoute<V> for TakesObject {
    const CONVERT: bool = V::CONVERT;

    fn objects() -> &'static [&'static TypeInfo] {
        V::objects()
    }

    fn object_ops() -> ObjectOps<V> {
        ObjectOps {
            take: |tree, owner, object, _| {
                check_staged(tree, owner, object)?;
                V::from_object(tree, object)
            },
        }
    }
}

/// The staged object is taken out, so none is left behind, and refused.
impl<V> ObjectRoute<V> for RefusesObject {
    fn objects() -> &'static [&'static TypeInfo] {
        &[]
    }

    fn object_ops() -> ObjectOps<V> {
        ObjectOps {
            take: |tree, owner, object, expected| {
                check_staged(tree, owner, object)?;
                drop(tree.take(object));
                Err(ValueError::WrongType {
                    expected,
                    found: AN_OBJECT,
                })
            },
        }
    }
}

/// The kind of type an object route fits: a staged value type's object becomes the value, and a
/// node type's object stays in the tree, so nothing takes it.
pub trait RouteKind {
    /// The kind a type with this object route must have.
    const KIND: TypeKind;
}

impl RouteKind for TakesObject {
    const KIND: TypeKind = TypeKind::Value;
}

impl RouteKind for RefusesObject {
    const KIND: TypeKind = TypeKind::Node;
}

/// Whether a type written as the marker `Self` says has the kind its object route fits: generated
/// code reads `<<V as Written>::As as KindCheck<V>>::MISMATCH` in a const and fails to compile on
/// `Some`. Only an object has a kind to check.
pub trait KindCheck<V> {
    /// The type's own kind when its object route fits the other kind, else `None`.
    const MISMATCH: Option<TypeKind>;
}

impl<V> KindCheck<V> for AsText {
    const MISMATCH: Option<TypeKind> = None;
}

impl<V> KindCheck<V> for AsChild {
    const MISMATCH: Option<TypeKind> = None;
}

impl<V> KindCheck<V> for AsTemplate {
    const MISMATCH: Option<TypeKind> = None;
}

impl<V> KindCheck<V> for AsObject
where
    V: UiType + Written<FromObject: RouteKind>,
{
    const MISMATCH: Option<TypeKind> =
        kind_mismatch(V::TYPE_INFO.kind, <V::FromObject as RouteKind>::KIND);
}

/// `kind` when it isn't `fits`, else `None`.
const fn kind_mismatch(kind: TypeKind, fits: TypeKind) -> Option<TypeKind> {
    match (kind, fits) {
        (TypeKind::Node, TypeKind::Node) | (TypeKind::Value, TypeKind::Value) => None,
        _ => Some(kind),
    }
}

/// How a property's `set_object` takes a staged object as a value of type `V`. The value's
/// [`ObjectRoute`] gives it.
#[derive(Debug)]
pub struct ObjectOps<V> {
    /// Takes the staged `object` out of the tree as the value of `owner`'s property, or refuses it
    /// as `expected`.
    pub take: fn(&mut UiTree, NodeId, NodeId, &'static str) -> std::result::Result<V, ValueError>,
}

/// Sets a value type's plain field, which `field` reaches in a `node` of the type `O`: the end of
/// a value type's [`PropertyAccess`] setters. A value has no precedence levels.
pub fn set_field<O: Object, T>(
    tree: &mut UiTree,
    node: NodeId,
    field: fn(&mut O) -> &mut T,
    value: T,
) -> std::result::Result<(), ValueError> {
    let owner = tree.get_as_mut::<O>(node).ok_or(ValueError::WrongNode)?;
    *field(owner) = value;
    Ok(())
}

/// Sets `value` at `level` on `node`'s property of the kind `key`: the end of every
/// [`PropertyAccess`] setter.
pub fn set_property<T>(
    tree: &UiTree,
    node: NodeId,
    key: &'static PropertyKey<T>,
    level: Precedence,
    value: T,
) -> std::result::Result<(), ValueError>
where
    T: PartialEq + 'static,
{
    crate::access::property_of(tree, node, key)?.set_at(level, value);
    Ok(())
}

/// Empties `level` of `node`'s property of the kind `key`: [`PropertyAccess::clear`].
pub fn clear_property<T>(
    tree: &UiTree,
    node: NodeId,
    key: &'static PropertyKey<T>,
    level: Precedence,
) -> std::result::Result<(), ValueError>
where
    T: PartialEq + 'static,
{
    crate::access::property_of(tree, node, key)?.clear(level);
    Ok(())
}

/// Sets `value` at `level` on `node`'s attached property of the kind `key`, created the first
/// time: the end of every attached property's [`PropertyAccess`] setter.
pub fn set_attached<T>(
    tree: &mut UiTree,
    node: NodeId,
    key: &'static AttachedKey<T>,
    level: Precedence,
    value: T,
) -> std::result::Result<(), ValueError>
where
    T: PartialEq + std::fmt::Debug + 'static,
{
    crate::access::live(tree, node)?;
    tree.attached_property(node, key).set_at(level, value);
    Ok(())
}

/// Empties `level` of `node`'s attached property of the kind `key`, storing nothing on a node that
/// holds none: an attached property's [`PropertyAccess::clear`].
pub fn clear_attached<T>(
    tree: &UiTree,
    node: NodeId,
    key: &'static AttachedKey<T>,
    level: Precedence,
) -> std::result::Result<(), ValueError>
where
    T: PartialEq + 'static,
{
    crate::access::live(tree, node)?;
    if let Some(property) = tree.property(node, key.key()) {
        property.clear(level);
    }
    Ok(())
}

/// The function `PropertyInfo::literal` holds for a property of value type `$value`: `Some` with
/// the `literals` feature, `None` without, so an app's registry keeps no `ToRust` code.
///
/// It names the value's route by its full path, so a trait in scope with the route's method name
/// changes nothing:
///
/// ```
/// struct Mine;
///
/// trait Lookalike {
///     fn literal_ops() -> Mine {
///         Mine
///     }
/// }
///
/// impl<T> Lookalike for T {}
///
/// let write = artic_registry::__private::literal!(f32).expect("the literals feature is on");
/// let mut out = artic_registry::RustExpr::new();
/// write("1.5", &mut out).expect("a number");
/// assert_eq!(out.take(), "1.5_f32");
/// ```
#[cfg(feature = "literals")]
#[doc(hidden)]
#[macro_export]
macro_rules! __literal {
    ($value:ty) => {
        ::core::option::Option::Some({
            fn literal(
                text: &str,
                out: &mut $crate::RustExpr,
            ) -> ::core::result::Result<(), ::std::string::String> {
                let ops =
                    <<$value as $crate::__private::Written>::As as $crate::__private::Route<
                        $value,
                    >>::literal_ops();
                (ops.write)(text, out)
            }
            literal as $crate::WriteLiteral
        })
    };
}

/// The function `PropertyInfo::literal` holds for a property of value type `$value`: `Some` with
/// the `literals` feature, `None` without, so an app's registry keeps no `ToRust` code.
#[cfg(not(feature = "literals"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __literal {
    ($value:ty) => {
        ::core::option::Option::None
    };
}

pub use crate::__literal as literal;

/// What `PropertyInfo::access` and `AttachedPropertyInfo::access` hold for a property whose thunks
/// are `$access`: `Some` with the `access` feature, `None` without, so an app without a runtime
/// loader keeps no thunks.
#[cfg(feature = "access")]
#[doc(hidden)]
#[macro_export]
macro_rules! __access {
    ($access:expr) => {
        ::core::option::Option::Some($access)
    };
}

/// What `PropertyInfo::access` and `AttachedPropertyInfo::access` hold for a property whose thunks
/// are `$access`: `Some` with the `access` feature, `None` without, so an app without a runtime
/// loader keeps no thunks.
#[cfg(not(feature = "access"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __access {
    ($access:expr) => {
        ::core::option::Option::None
    };
}

pub use crate::__access as access;

/// What `TypeInfo::from_view` holds for the code type `$code_type`, whose view's named nodes are
/// `$view`: `Some` with the `access` feature, a function that builds `$view` with its
/// `from_nodes`, creates the code type from it with `new` and allocates it, and `None` without,
/// so an app without a runtime loader keeps no thunk.
#[cfg(feature = "access")]
#[doc(hidden)]
#[macro_export]
macro_rules! __from_view {
    ($view:ty, $code_type:ty) => {
        ::core::option::Option::Some({
            fn from_view(
                tree: &mut $crate::__private::UiTree,
                lookup: &dyn ::core::ops::Fn(&str) -> ::core::option::Option<$crate::__private::NodeId>,
            ) -> ::core::result::Result<$crate::__private::NodeId, ::std::vec::Vec<$crate::ViewError>> {
                let ui = <$view>::from_nodes(tree, lookup)?;
                ::core::result::Result::Ok(tree.alloc(::std::boxed::Box::new(<$code_type>::new(ui))))
            }
            from_view as $crate::FromView
        })
    };
}

/// What `TypeInfo::from_view` holds for the code type `$code_type`, whose view's named nodes are
/// `$view`: `None` without the `access` feature.
#[cfg(not(feature = "access"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __from_view {
    ($view:ty, $code_type:ty) => {
        ::core::option::Option::None
    };
}

pub use crate::__from_view as from_view;

/// What `TypeInfo::rebind_view` holds for the code type `$code_type`, whose view's named nodes are
/// `$view`: `Some` with the `access` feature, a function that copies the `ui` of one node of the
/// code type into another, and `None` without, so an app without a runtime loader keeps no thunk.
#[cfg(feature = "access")]
#[doc(hidden)]
#[macro_export]
macro_rules! __rebind_view {
    ($view:ty, $code_type:ty) => {
        ::core::option::Option::Some({
            fn rebind_view(
                tree: &mut $crate::__private::UiTree,
                from: $crate::__private::NodeId,
                into: $crate::__private::NodeId,
            ) -> bool {
                let ::core::option::Option::Some(ui) = tree
                    .get_as::<$code_type>(from)
                    .map(|from| -> $view { from.ui })
                else {
                    return false;
                };
                match tree.get_as_mut::<$code_type>(into) {
                    ::core::option::Option::Some(into) => {
                        into.ui = ui;
                        true
                    }
                    ::core::option::Option::None => false,
                }
            }
            rebind_view as $crate::RebindView
        })
    };
}

/// What `TypeInfo::rebind_view` holds for the code type `$code_type`, whose view's named nodes are
/// `$view`: `None` without the `access` feature.
#[cfg(not(feature = "access"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __rebind_view {
    ($view:ty, $code_type:ty) => {
        ::core::option::Option::None
    };
}

pub use crate::__rebind_view as rebind_view;

/// The function `AttachedPropertyInfo::literal` holds for an attached property of type
/// `Option<$value>`: it writes the `$value` text gives inside `Some(...)`, since the owner's setter
/// takes the whole `Option`. `None` without the `literals` feature.
#[cfg(feature = "literals")]
#[doc(hidden)]
#[macro_export]
macro_rules! __optional_literal {
    ($value:ty) => {
        ::core::option::Option::Some({
            fn literal(
                text: &str,
                out: &mut $crate::RustExpr,
            ) -> ::core::result::Result<(), ::std::string::String> {
                let inner = $crate::__literal!($value)
                    .expect("the literals feature gives every value a literal");
                out.raw("::core::option::Option::Some(");
                inner(text, out)?;
                out.raw(")");
                ::core::result::Result::Ok(())
            }
            literal as $crate::WriteLiteral
        })
    };
}

/// The function `AttachedPropertyInfo::literal` holds for an attached property of type
/// `Option<$value>`: `None` without the `literals` feature.
#[cfg(not(feature = "literals"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __optional_literal {
    ($value:ty) => {
        ::core::option::Option::None
    };
}

pub use crate::__optional_literal as optional_literal;

/// Whether `a` and `b` are the same text, in const code.
const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Whether a compiled view's code type is `path`, in const code.
pub const fn same_code_type(code_type: Option<&str>, path: &str) -> bool {
    match code_type {
        Some(code_type) => same_text(code_type, path),
        None => false,
    }
}

/// `name` without a raw identifier's `r#`, which a field's method name doesn't have, in const
/// code.
const fn unraw(name: &str) -> &str {
    match name.as_bytes() {
        [b'r', b'#', ..] => name.split_at(2).1,
        _ => name,
    }
}

/// Whether a group's `properties` hold a field named `name`, with or without `r#` on either side,
/// since `r#width` and `width` both get a method named `width`.
pub const fn group_has_field(properties: &[PropertyInfo], name: &str) -> bool {
    let mut index = 0;
    while index < properties.len() {
        if same_text(unraw(properties[index].field), unraw(name)) {
            return true;
        }
        index += 1;
    }
    false
}

/// Whether two groups' `properties` hold a field of one name.
pub const fn groups_share_field(a: &[PropertyInfo], b: &[PropertyInfo]) -> bool {
    let mut index = 0;
    while index < a.len() {
        if group_has_field(b, a[index].field) {
            return true;
        }
        index += 1;
    }
    false
}

/// Compiles only if `T` is a property group.
pub const fn assert_property_group<T: PropertyGroup>() {}

/// The content a flattened group gives the type that holds it in `field`.
pub const fn group_content(
    field: &'static str,
    info: Option<&'static PropertyInfo>,
) -> Option<ContentInfo> {
    match info {
        Some(info) => Some(ContentInfo::Property(PropertyRef {
            group: Some(field),
            info,
        })),
        None => None,
    }
}

/// The one content candidate that is set, if any.
///
/// # Panics
///
/// At compile time, when more than one is set: a type has at most one content member, counting the
/// groups it flattens.
pub const fn one_content(candidates: &[Option<ContentInfo>]) -> Option<ContentInfo> {
    let mut found = None;
    let mut index = 0;
    while index < candidates.len() {
        if let Some(candidate) = candidates[index] {
            assert!(
                found.is_none(),
                "a type has at most one `#[ui(content)]` member, counting the groups it flattens"
            );
            found = Some(candidate);
        }
        index += 1;
    }
    found
}

/// Checks the space left in a collection before taking any staged values.
///
/// # Errors
///
/// Returns [`ValueError::TooManyItems`] if the new items do not fit.
pub fn check_capacity(
    max: usize,
    len: usize,
    adding: usize,
) -> std::result::Result<(), ValueError> {
    if adding > max.saturating_sub(len) {
        Err(ValueError::TooManyItems { max })
    } else {
        Ok(())
    }
}

/// A collection a value's content may be: values taken from staged objects, never child nodes,
/// which taking the value out of the tree would free.
#[diagnostic::on_unimplemented(
    message = "a value's content is a collection of values, not `{Self}`",
    label = "a value can't hold child nodes",
    note = "use `Vec<T>` or `Arc<[T]>` of a value type, such as `Vec<GradientStop>`"
)]
pub trait ValueCollection {}

impl<T: FromUiObject> ValueCollection for Vec<T> {}

impl<T: FromUiObject + Clone> ValueCollection for std::sync::Arc<[T]> {}

/// Accepts only a [`ValueCollection`], so a value's generated code fails to compile on any other
/// content.
pub const fn value_collection<C: ValueCollection>() {}

/// A key a field may name its own default beside: a property key, through any number of
/// references. An attached key brings its own default, and two could disagree.
#[diagnostic::on_unimplemented(
    message = "`default` can't go beside an attached key",
    label = "this attached key already gives the field its default",
    note = "remove `default = ...`; the field starts at the attached property's default"
)]
pub trait TakesDefault {}

impl<T> TakesDefault for PropertyKey<T> {}

impl<K: TakesDefault + ?Sized> TakesDefault for &K {}

/// Returns `value`, the default a field names beside `key`, once the compiler has checked that
/// `key` may take one.
pub fn default_beside<K: TakesDefault + ?Sized, T>(key: &K, value: T) -> T {
    let _ = key;
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    // A batch may use all remaining slots.
    #[test]
    fn capacity_accepts_an_exact_fit() {
        assert_eq!(check_capacity(4, 1, 3), Ok(()));
    }

    // A batch cannot take even one slot beyond the cap.
    #[test]
    fn capacity_refuses_one_past_the_limit() {
        let error = check_capacity(4, 1, 4).expect_err("one too many");

        assert_eq!(error, ValueError::TooManyItems { max: 4 });
        assert_eq!(error.to_string(), "more than 4 items");
    }

    // A full list refuses another item even at the largest representable length.
    #[test]
    fn capacity_refuses_an_item_when_full() {
        assert_eq!(
            check_capacity(usize::MAX, usize::MAX, 1),
            Err(ValueError::TooManyItems { max: usize::MAX })
        );
    }

    // A list filled directly in Rust may already exceed the cap.
    #[test]
    fn capacity_refuses_an_item_when_already_over_the_limit() {
        assert_eq!(
            check_capacity(4, 5, 1),
            Err(ValueError::TooManyItems { max: 4 })
        );
    }

    /// A group property whose field is written `field`.
    fn property(field: &'static str) -> PropertyInfo {
        PropertyInfo::new("Width", field, "f32").with_affects(Affects::LAYOUT)
    }

    // A raw field and a plain one of the same name clash, either way round, since both get the
    // same method; another name doesn't.
    #[test]
    fn group_field_check_ignores_raw_spelling() {
        for (group, own) in [
            ("width", "r#width"),
            ("r#width", "width"),
            ("r#width", "r#width"),
        ] {
            assert!(
                group_has_field(&[property(group)], own),
                "{group} and {own}"
            );
        }
        assert!(!group_has_field(&[property("width")], "r#height"));
        assert!(!group_has_field(&[property("r")], "r#"));
    }

    #[derive(Debug)]
    struct Gauge;

    impl UiType for Gauge {
        const TYPE_INFO: &'static TypeInfo = &GAUGE;
    }

    static GAUGE: TypeInfo = TypeInfo::node("Gauge", "tests::Gauge", |_| false);

    impl Object for Gauge {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }

    artic_core::node_type_value!(Gauge);

    /// A tree holding two gauges: an owner, and a detached one to stage or set as a node.
    fn two_gauges() -> (UiTree, NodeId, NodeId) {
        let mut tree = UiTree::new();
        let owner = tree.alloc(Box::new(Gauge));
        let other = tree.alloc(Box::new(Gauge));
        (tree, owner, other)
    }

    // Text parses through a text value's route, which refuses a node.
    #[test]
    fn text_route_parses_and_refuses_a_node() {
        let (_, _, node) = two_gauges();
        let ops = <<f32 as Written>::As as Route<f32>>::value_ops();

        assert_eq!((ops.parse)("1.5", "f32"), Ok(1.5));
        assert_eq!(
            (ops.node)(node, "f32"),
            Err(ValueError::WrongType {
                expected: "f32",
                found: "an element",
            })
        );
    }

    // Both text routes read bools in any ASCII case and give the same refusal for other text.
    #[test]
    fn text_route_reads_bool_in_any_letter_case() {
        let parse = <<bool as Written>::As as Route<bool>>::value_ops().parse;
        let write = <<bool as Written>::As as Route<bool>>::literal_ops().write;
        for (text, expected) in [
            ("True", true),
            ("False", false),
            ("TRUE", true),
            ("false", false),
            ("tRuE", true),
        ] {
            assert_eq!(parse(text, "bool"), Ok(expected), "{text}");
            let mut out = RustExpr::new();
            write(text, &mut out).expect(text);
            assert_eq!(out.take(), expected.to_string(), "{text}");
        }
        for text in ["yes", "1", "", " true", "tru\u{435}", "fal\u{17f}e"] {
            let message = write(text, &mut RustExpr::new()).expect_err(text);
            assert_eq!(
                parse(text, "bool"),
                Err(ValueError::Parse {
                    expected: "bool",
                    message
                }),
                "{text:?}"
            );
        }
    }

    // A node type that refuses objects fits its kind, text and a child have none to check, and a
    // kind its object route doesn't fit is the mismatch.
    #[test]
    fn kind_check_finds_a_route_that_misfits_the_kind() {
        assert_eq!(<<Gauge as Written>::As as KindCheck<Gauge>>::MISMATCH, None);
        assert_eq!(<<f32 as Written>::As as KindCheck<f32>>::MISMATCH, None);
        assert_eq!(
            <<NodeId as Written>::As as KindCheck<NodeId>>::MISMATCH,
            None
        );
        assert_eq!(
            kind_mismatch(TypeKind::Value, TypeKind::Node),
            Some(TypeKind::Value)
        );
        assert_eq!(
            kind_mismatch(TypeKind::Node, TypeKind::Value),
            Some(TypeKind::Node)
        );
        assert_eq!(kind_mismatch(TypeKind::Value, TypeKind::Value), None);
    }

    // An object's route refuses both text and a node: the loader moves the object in as one.
    #[test]
    fn object_route_refuses_text_and_a_node() {
        let (_, _, node) = two_gauges();
        let ops = <<Gauge as Written>::As as Route<Gauge>>::value_ops();

        assert_eq!(
            (ops.parse)("1.5", "Gauge").err(),
            Some(ValueError::WrongType {
                expected: "Gauge",
                found: "text",
            })
        );
        assert_eq!(
            (ops.node)(node, "Gauge").err(),
            Some(ValueError::WrongType {
                expected: "Gauge",
                found: "an element",
            })
        );
    }

    // A plain field's route converts as the value's own route does: text parses, a node is refused.
    #[test]
    fn plain_route_converts_as_the_value_route() {
        let (_, _, node) = two_gauges();
        let ops = <<f32 as Written>::As as PlainRoute<f32>>::plain_value_ops();

        assert_eq!((ops.parse)("1.5", "f32"), Ok(1.5));
        assert_eq!(
            (ops.node)(node, "f32"),
            Err(ValueError::WrongType {
                expected: "f32",
                found: "an element",
            })
        );
    }

    // A child's route takes the node as the value and refuses text.
    #[test]
    fn child_route_takes_a_node_and_refuses_text() {
        let (_, _, node) = two_gauges();
        let ops = <<NodeId as Written>::As as Route<NodeId>>::value_ops();

        assert_eq!((ops.node)(node, "NodeId"), Ok(node));
        assert_eq!(
            (ops.parse)("1.5", "NodeId"),
            Err(ValueError::WrongType {
                expected: "NodeId",
                found: "text",
            })
        );
    }

    // A text value's literal writes the Rust the text parses to; an object's and a child's refuse
    // text.
    #[test]
    fn literal_routes_write_text_and_refuse_elements() {
        let mut out = RustExpr::new();
        (<<f32 as Written>::As as Route<f32>>::literal_ops().write)("1.5", &mut out)
            .expect("a number");
        assert_eq!(out.take(), "1.5_f32");

        let object = <<Gauge as Written>::As as Route<Gauge>>::literal_ops().write;
        let child = <<NodeId as Written>::As as Route<NodeId>>::literal_ops().write;
        for write in [object, child] {
            assert_eq!(
                write("1.5", &mut RustExpr::new()),
                Err(TAKES_AN_ELEMENT.to_owned())
            );
        }
    }

    // Text a property's thunks refuse gives the message its literal gives for the same text: the
    // parser's for a text value, and the one for an element's value for an object or a child.
    #[test]
    fn literal_message_matches_the_literal() {
        let text = (<<f32 as Written>::As as Route<f32>>::value_ops().parse)("wide", "f32");
        let object = (<<Gauge as Written>::As as Route<Gauge>>::value_ops().parse)("wide", "Gauge");
        let child =
            (<<NodeId as Written>::As as Route<NodeId>>::value_ops().parse)("wide", "NodeId");
        let written = |write: fn(&str, &mut RustExpr) -> Result<(), String>| {
            write("wide", &mut RustExpr::new())
        };

        assert_eq!(
            text.map(drop).map_err(|error| error.literal_message()),
            written(<<f32 as Written>::As as Route<f32>>::literal_ops().write)
        );
        assert_eq!(
            object.map(drop).map_err(|error| error.literal_message()),
            written(<<Gauge as Written>::As as Route<Gauge>>::literal_ops().write)
        );
        assert_eq!(
            child.map(drop).map_err(|error| error.literal_message()),
            written(<<NodeId as Written>::As as Route<NodeId>>::literal_ops().write)
        );
    }

    // A refusal no literal gives, such as a node that isn't the property's owner, is its own
    // message.
    #[test]
    fn literal_message_of_another_refusal_is_its_own() {
        assert_eq!(
            ValueError::WrongNode.literal_message(),
            ValueError::WrongNode.to_string()
        );
    }

    // A value type not taken from objects takes the staged object out of the tree, so none is left
    // behind, and refuses it.
    #[test]
    fn refused_object_is_taken_out_and_refused() {
        let (mut tree, owner, object) = two_gauges();
        let ops = <<f32 as Written>::FromObject as ObjectRoute<f32>>::object_ops();

        assert_eq!(
            (ops.take)(&mut tree, owner, object, "f32"),
            Err(ValueError::WrongType {
                expected: "f32",
                found: "an object",
            })
        );
        assert!(!tree.contains(object));
        assert!(tree.contains(owner));
    }

    static SLOT: AttachedKey<usize> =
        AttachedKey::new("Slot", Affects::LAYOUT, Inheritance::None, || 0);

    // An attached value is set at its level on a node with no field for it, created the first time,
    // and the local level overrides a style level.
    #[test]
    fn set_attached_creates_the_value_at_its_level() {
        let (mut tree, node, _) = two_gauges();

        set_attached(&mut tree, node, &SLOT, Precedence::StyleSetter, 2).expect("a live node");
        set_attached(&mut tree, node, &SLOT, Precedence::Local, 3).expect("a live node");
        assert_eq!(tree.attached(node, &SLOT), 3);

        clear_attached(&tree, node, &SLOT, Precedence::Local).expect("a live node");
        assert_eq!(tree.attached(node, &SLOT), 2);
    }

    // A node no longer in the tree is refused by both, before the tree is asked for its value.
    #[test]
    fn attached_writes_refuse_a_freed_node() {
        let (mut tree, node, _) = two_gauges();
        tree.free(node);

        assert_eq!(
            set_attached(&mut tree, node, &SLOT, Precedence::Local, 1),
            Err(ValueError::WrongNode)
        );
        assert_eq!(
            clear_attached(&tree, node, &SLOT, Precedence::Local),
            Err(ValueError::WrongNode)
        );
    }

    // Clearing a value the node never held succeeds and stores nothing on it.
    #[test]
    fn clear_attached_on_a_node_without_it_stores_nothing() {
        let (tree, node, _) = two_gauges();

        assert_eq!(
            clear_attached(&tree, node, &SLOT, Precedence::Local),
            Ok(())
        );
        assert!(tree.property(node, SLOT.key()).is_none());
    }

    // A code type matches only the same whole path, and a view without one matches nothing.
    #[test]
    fn same_code_type_compares_whole_paths() {
        assert!(same_code_type(
            Some("app::views::LoginView"),
            "app::views::LoginView"
        ));
        assert!(!same_code_type(
            Some("app::views::LoginView"),
            "app::views::LoginViews"
        ));
        assert!(!same_code_type(
            Some("other::views::LoginView"),
            "app::views::LoginView"
        ));
        assert!(!same_code_type(None, "app::views::LoginView"));
    }
}
