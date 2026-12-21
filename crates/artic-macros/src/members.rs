pub(crate) mod attributes;
pub(crate) mod emit;

use crate::members::attributes::{FieldAttributes, Inherits, parse_field_attributes};
use artic_ident::{pascal_case, screaming_snake_case};
use proc_macro2::Span;
use quote::format_ident;
use syn::ext::IdentExt;
use syn::{
    Data, DeriveInput, Error, Expr, Field, Fields, GenericArgument, Ident, Path, PathArguments,
    PathSegment, Type, Visibility,
};

/// The derive a struct is read for, which decides what its fields may be.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Kind {
    /// `UiType`: a type with properties, events, flattened groups and content.
    Type,
    /// `UiProperties`: a property group, which holds only properties.
    Group,
    /// `UiType` with `#[ui(value)]`: a value, whose `#[ui]` fields are plain data, with at most a
    /// collection of values as its content.
    Value,
}

impl Kind {
    /// The derive's name, for errors.
    fn derive(self) -> &'static str {
        match self {
            Kind::Type | Kind::Value => "UiType",
            Kind::Group => "UiProperties",
        }
    }

    /// The names a member can't take, with what already holds each: a type's builder start and
    /// finish and `UiType::TYPE_INFO`, which a constant would hide; for a group, the builder items
    /// of every type that flattens it.
    fn reserved(self) -> Vec<(String, String)> {
        match self {
            Kind::Type => [
                ("new", "the builder's start"),
                ("build", "the builder's finish"),
                ("TYPE_INFO", "`UiType::TYPE_INFO`"),
            ]
            .into_iter()
            .map(|(name, what)| (name.to_owned(), what.to_owned()))
            .collect(),
            Kind::Value => vec![("TYPE_INFO".to_owned(), "`UiType::TYPE_INFO`".to_owned())],
            Kind::Group => ["new", "build", "child", "children"]
                .into_iter()
                .map(|name| {
                    (
                        name.to_owned(),
                        format!("the `{name}` of every type that flattens the group"),
                    )
                })
                .collect(),
        }
    }
}

/// A struct's fields read for a derive, sorted by what they are.
pub struct Members<'a> {
    kind: Kind,
    pub properties: Vec<PropertyField<'a>>,
    /// A value's plain `#[ui]` fields.
    pub values: Vec<ValueField<'a>>,
    pub events: Vec<EventField<'a>>,
    pub groups: Vec<GroupField<'a>>,
    pub content: Option<Content<'a>>,
    pub unmarked: Vec<&'a Ident>,
    /// The fields marked `#[ui(required)]`, in order: the arguments of the type's `new`.
    pub required: Vec<RequiredField<'a>>,
}

/// A field marked `#[ui(required)]`, which has no default: code gives it its value.
pub struct RequiredField<'a> {
    pub ident: &'a Ident,
    pub ty: &'a Type,
}

/// A `Property<T>` field marked `#[ui]`.
pub struct PropertyField<'a> {
    pub ident: &'a Ident,
    /// The field's visibility, which its generated method and key constant share.
    pub vis: &'a Visibility,
    pub inner: &'a Type,
    /// `T`, or the `X` of `Option<X>`: what text or an element sets.
    pub value: &'a Type,
    /// The name in UI languages: the `name` override, or the field name in PascalCase.
    pub ui_name: String,
    pub default: Option<Expr>,
    pub key: Key,
}

/// A value type's plain field marked `#[ui]`: data set in place on the staged value.
pub struct ValueField<'a> {
    pub ident: &'a Ident,
    /// The field's type, `T` or `Option<X>`.
    pub ty: &'a Type,
    /// `T`, or the `X` of `Option<X>`: what text or an element sets.
    pub value: &'a Type,
    /// The name in UI languages: the `name` override, or the field name in PascalCase.
    pub ui_name: String,
}

/// The key a property is stored under.
pub enum Key {
    /// A key the derive writes, as the static `key_static`, named in the type by `constant`.
    Own {
        key_static: Ident,
        constant: Ident,
        affects: Vec<Ident>,
        inherits: Option<Inherits>,
    },
    /// `key = PATH`: a key another type owns.
    Shared(Path),
}

/// An `Event<A>` field marked `#[ui]`, with `args` the `A` handlers receive.
pub struct EventField<'a> {
    pub ident: &'a Ident,
    pub ui_name: String,
    pub args: &'a Type,
}

/// A `#[ui(flatten)]` field: a property group whose properties are listed as the type's.
pub struct GroupField<'a> {
    pub ident: &'a Ident,
    pub ty: &'a Type,
}

/// The member marked `#[ui(content)]`.
pub enum Content<'a> {
    /// The property at this index in `Members::properties`.
    Property(usize),
    /// A collection field, which holds child nodes or values.
    Collection {
        ident: &'a Ident,
        vis: &'a Visibility,
        ty: &'a Type,
        method: Option<ContentMethod>,
        max: Option<Box<Expr>>,
    },
}

/// What the builder method named after a collection content field takes, as the registry's
/// `ContentMethod` says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentMethod {
    /// One child, for a field written `Child`.
    Child,
    /// Any number of children, in order.
    Children,
}

impl ContentMethod {
    /// The registry's variant, for the type's descriptor.
    pub fn variant(self) -> Ident {
        match self {
            ContentMethod::Child => format_ident!("Child"),
            ContentMethod::Children => format_ident!("Children"),
        }
    }
}

impl<'a> Members<'a> {
    /// Reads the fields of `input` for the derive `kind`, rejecting what that derive can't hold.
    pub fn analyze(input: &'a DeriveInput, kind: Kind) -> syn::Result<Members<'a>> {
        let derive = kind.derive();
        let Data::Struct(data) = &input.data else {
            return Err(Error::new_spanned(
                &input.ident,
                format_args!("`{derive}` can only be derived for a struct"),
            ));
        };
        let fields = match &data.fields {
            Fields::Named(fields) => fields.named.iter().collect(),
            Fields::Unit if kind != Kind::Group => Vec::new(),
            _ => {
                return Err(Error::new_spanned(
                    &data.fields,
                    format_args!("`{derive}` needs a struct with named fields"),
                ));
            }
        };
        if !input.generics.params.is_empty() {
            return Err(Error::new_spanned(
                &input.generics,
                format_args!("`{derive}` can't be derived for a generic struct"),
            ));
        }
        let mut members = Members {
            kind,
            properties: Vec::new(),
            values: Vec::new(),
            events: Vec::new(),
            groups: Vec::new(),
            content: None,
            unmarked: Vec::new(),
            required: Vec::new(),
        };
        let mut marked = Vec::new();
        let mut collections = Vec::new();
        for field in fields {
            let ident = field.ident.as_ref().expect("named fields have names");
            let Some(mut attributes) = parse_field_attributes(field)? else {
                reject_unmarked_member(field, kind)?;
                members.unmarked.push(ident);
                continue;
            };
            if kind == Kind::Value && attributes.content.is_none() {
                members.values.push(value_field(field, ident, attributes)?);
                continue;
            }
            if let Some(span) = attributes.required {
                if kind == Kind::Group {
                    return Err(Error::new(
                        span,
                        "a property group's fields all have defaults; `required` is for a type's fields",
                    ));
                }
                members.required.push(RequiredField {
                    ident,
                    ty: &field.ty,
                });
                continue;
            }
            let content = attributes.content;
            let max = attributes.max.take();
            let member = classify(field, ident, attributes)?;
            let method = match member {
                Member::Collection => collection_method(kind, &field.ty),
                _ => None,
            };
            if let Some(max) = &max
                && (!matches!(member, Member::Collection) || method.is_some())
            {
                return Err(Error::new_spanned(
                    max,
                    "`max` applies only to a collection of values",
                ));
            }
            if kind == Kind::Group && !matches!(member, Member::Property(_)) {
                return Err(Error::new_spanned(
                    &field.ty,
                    "a property group holds only `Property` fields",
                ));
            }
            if kind == Kind::Value && !matches!(member, Member::Collection) {
                return Err(Error::new_spanned(
                    &field.ty,
                    "a value's content is a collection of values, such as `Vec<GradientStop>`",
                ));
            }
            let marks = match member {
                Member::Property(property) => {
                    members.properties.push(*property);
                    Some(Marked::Content(Content::Property(
                        members.properties.len() - 1,
                    )))
                }
                Member::Event(event) => {
                    members.events.push(event);
                    Some(Marked::Event)
                }
                Member::Group(group) => {
                    members.groups.push(group);
                    None
                }
                Member::Collection => {
                    collections.push((&field.ty, content.is_some()));
                    Some(Marked::Content(Content::Collection {
                        ident,
                        vis: &field.vis,
                        ty: &field.ty,
                        method,
                        max,
                    }))
                }
            };
            if let (Some(span), Some(marks)) = (content, marks) {
                marked.push((span, marks));
            }
        }
        members.content = resolve_content(marked)?;
        check_collections(&collections)?;
        Ok(members)
    }
}

impl Members<'_> {
    /// Rejects two items of one name in the `impl`s the derive writes: the reserved names, the
    /// content method, each property's method and key constant, then each of `extra_names` (a
    /// type's attached property helpers), as name, what it is and where it comes from. A type
    /// writes them all in one `impl`; a group writes its methods in its trait and its constants on
    /// itself, where `PropertyGroup`'s descriptors are taken, so each is checked only against its
    /// own kind. The error points at the second item's source.
    pub fn check_names(
        &self,
        extra_names: impl IntoIterator<Item = (String, String, Span)>,
    ) -> syn::Result<()> {
        let mut taken = self.kind.reserved();
        let mut group_constants: Vec<(String, String)> = ["PROPERTIES", "METHODS"]
            .into_iter()
            .map(|item| (item.to_owned(), format!("`PropertyGroup::{item}`")))
            .collect();
        if self.kind == Kind::Type
            && let Some(Content::Collection { ident, .. }) = &self.content
        {
            take(
                &mut taken,
                unraw_name(ident),
                format!("the content method of `{ident}`"),
                ident.span(),
            )?;
        }
        for field in &self.properties {
            let ident = field.ident;
            take(
                &mut taken,
                unraw_name(ident),
                format!("the method of the property `{ident}`"),
                ident.span(),
            )?;
            if let Key::Own { constant, .. } = &field.key {
                let constants = match self.kind {
                    Kind::Type | Kind::Value => &mut taken,
                    Kind::Group => &mut group_constants,
                };
                take(
                    constants,
                    constant.to_string(),
                    format!("the key constant of the property `{ident}`"),
                    ident.span(),
                )?;
            }
        }
        for (name, what, source) in extra_names {
            take(&mut taken, name, what, source)?;
        }
        Ok(())
    }
}

/// Records that `what` is named `name`, or fails if an earlier item already is.
fn take(
    taken: &mut Vec<(String, String)>,
    name: String,
    what: String,
    source: Span,
) -> syn::Result<()> {
    if let Some((_, earlier)) = taken.iter().find(|(other, _)| *other == name) {
        return Err(Error::new(
            source,
            format_args!("`{name}` would be both {earlier} and {what}; rename one"),
        ));
    }
    taken.push((name, what));
    Ok(())
}

/// A value type's `#[ui]` field that isn't its content: plain data, which takes no property
/// settings and can't be a `Property`, an `Event` or a group.
fn value_field<'a>(
    field: &'a Field,
    ident: &'a Ident,
    attributes: FieldAttributes,
) -> syn::Result<ValueField<'a>> {
    let not_plain = ["Property", "Event"]
        .into_iter()
        .any(|wrapper| generic_argument(&field.ty, wrapper).is_some());
    if not_plain
        || attributes.flatten.is_some()
        || attributes.required.is_some()
        || attributes.sets_property()
    {
        return Err(Error::new_spanned(
            &field.ty,
            "a value's `#[ui]` fields are plain data, such as `#[ui] color: Color`, with no property settings",
        ));
    }
    let value = value_type(&field.ty);
    if is_node_id(value) {
        return Err(Error::new_spanned(
            value,
            "a value's `#[ui]` fields are plain data, not a `NodeId`: its node would stay in the tree with no owner once the \
       value is taken out",
        ));
    }
    Ok(ValueField {
        ident,
        ty: &field.ty,
        value,
        ui_name: ui_name(ident, &attributes),
    })
}

/// Whether `ty` is written `NodeId`, possibly with a path in front. An alias passes here, and the
/// value field's check refuses it instead.
fn is_node_id(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|segment| segment.ident == "NodeId")
}

/// The name of a field in UI languages: the `name` override, or the field name in PascalCase.
fn ui_name(ident: &Ident, attributes: &FieldAttributes) -> String {
    match &attributes.name {
        Some(name) => name.value(),
        None => pascal_case(&ident.to_string()),
    }
}

/// A `#[ui]` field read by `classify`, before `Members::analyze` files it.
enum Member<'a> {
    Property(Box<PropertyField<'a>>),
    Event(EventField<'a>),
    Group(GroupField<'a>),
    Collection,
}

/// Decides what a `#[ui]` field is from its attributes and how its type is written.
fn classify<'a>(
    field: &'a Field,
    ident: &'a Ident,
    attributes: FieldAttributes,
) -> syn::Result<Member<'a>> {
    let ui_name = ui_name(ident, &attributes);
    if attributes.flatten.is_some() {
        return Ok(Member::Group(GroupField {
            ident,
            ty: &field.ty,
        }));
    }
    if let Some(inner) = generic_argument(&field.ty, "Property") {
        let spec = attributes.spec;
        let key = match attributes.key {
            Some(path) => Key::Shared(path),
            None => {
                let constant = screaming_snake_case(&unraw_name(ident));
                Key::Own {
                    key_static: format_ident!("__KEY_{constant}"),
                    constant: format_ident!("{constant}"),
                    affects: spec.affects,
                    inherits: spec.inherits,
                }
            }
        };
        return Ok(Member::Property(Box::new(PropertyField {
            ident,
            vis: &field.vis,
            inner,
            value: value_type(inner),
            ui_name,
            default: spec.default,
            key,
        })));
    }
    if attributes.sets_property() {
        return Err(Error::new_spanned(
            &field.ty,
            "`default`, `key`, `affects` and `inherits` only apply to `Property` fields",
        ));
    }
    match generic_argument(&field.ty, "Event") {
        Some(args) => Ok(Member::Event(EventField {
            ident,
            ui_name,
            args,
        })),
        None => match &attributes.name {
            Some(name) => Err(Error::new_spanned(
                name,
                "`name` only applies to `Property` and `Event` fields",
            )),
            None => Ok(Member::Collection),
        },
    }
}

/// What a member marked `#[ui(content)]` would make the content: itself, or nothing, for an event.
/// A group can't be marked: `flatten` takes no other settings.
enum Marked<'a> {
    Content(Content<'a>),
    Event,
}

/// The content from the members marked `#[ui(content)]`, in field order. The first mark on an
/// event is an error, and so is a second mark.
fn resolve_content(marked: Vec<(Span, Marked<'_>)>) -> syn::Result<Option<Content<'_>>> {
    let mut marked = marked.into_iter();
    let Some((span, first)) = marked.next() else {
        return Ok(None);
    };
    let Marked::Content(content) = first else {
        return Err(Error::new(
            span,
            "`content` goes on a `Property` or a collection field, not an event",
        ));
    };
    if let Some((span, _)) = marked.next() {
        return Err(Error::new(
            span,
            "a type has at most one `#[ui(content)]` member",
        ));
    }
    Ok(Some(content))
}

/// Rejects a collection field that isn't the content: a type's children reach it only through
/// its content, by a UI language and by `WithChildren` alike, so nothing could fill another one.
fn check_collections(collections: &[(&Type, bool)]) -> syn::Result<()> {
    for (ty, is_content) in collections {
        if !is_content {
            let message = match named_collection(ty) {
                Some(method) => format!(
                    "a `{}` field must be the type's content: mark it `#[ui(content)]`",
                    method.variant()
                ),
                None => "`#[ui]` makes this field a collection of children, and only the content can be one: mark it \
                 `#[ui(content)]`, or make it a `Property` field"
                    .to_owned(),
            };
            return Err(Error::new_spanned(ty, message));
        }
    }
    Ok(())
}

/// A `Property` or `Event` field must be marked `#[ui]`: the derive builds properties with their
/// keys, and an unmarked one would have none. In a type, a `Child` or `Children` field must be
/// marked `#[ui(content)]`, since children reach a type only through its content; a group holds
/// neither children nor events.
fn reject_unmarked_member(field: &Field, kind: Kind) -> syn::Result<()> {
    let held_by_types_only =
        named_collection(&field.ty).is_some() || generic_argument(&field.ty, "Event").is_some();
    if kind == Kind::Group && held_by_types_only {
        return Err(Error::new_spanned(
            &field.ty,
            "a property group holds only `Property` fields",
        ));
    }
    if let Some(method) = named_collection(&field.ty) {
        return Err(Error::new_spanned(
            &field.ty,
            format_args!(
                "add `#[ui(content)]` to this `{}` field so it holds the type's children",
                method.variant()
            ),
        ));
    }
    for wrapper in ["Property", "Event"] {
        if generic_argument(&field.ty, wrapper).is_some() {
            return Err(Error::new_spanned(
                &field.ty,
                format_args!("add `#[ui]` to this `{wrapper}` field so the derive can create it"),
            ));
        }
    }
    Ok(())
}

/// A value has no builder. On a node, `Child` takes one child, `Vec<T>` and `Arc<[T]>` hold
/// values and any other collection takes any number of children.
fn collection_method(kind: Kind, ty: &Type) -> Option<ContentMethod> {
    if kind == Kind::Value {
        return None;
    }
    match named_collection(ty) {
        Some(method) => Some(method),
        None if generic_argument(ty, "Vec").is_some() => None,
        None if matches!(generic_argument(ty, "Arc"), Some(Type::Slice(_))) => None,
        None => Some(ContentMethod::Children),
    }
}

/// The element collection a field's type names: `Child` or `Children`, else `None`.
pub fn named_collection(ty: &Type) -> Option<ContentMethod> {
    match last_segment(ty)?.ident.to_string().as_str() {
        "Child" => Some(ContentMethod::Child),
        "Children" => Some(ContentMethod::Children),
        _ => None,
    }
}

/// The name `ident` stands for, without the `r#` of a raw identifier.
pub fn unraw_name(ident: &Ident) -> String {
    ident.unraw().to_string()
}

/// What text or an element sets for a value of type `ty`: `X` for `Option<X>`, whose `None` is
/// the default, else `ty`.
pub fn value_type(ty: &Type) -> &Type {
    generic_argument(ty, "Option").unwrap_or(ty)
}

/// Whether `ty` is written `Option<X>`, so a loader and a builder set an `X` and null sets `None`.
pub fn is_optional(ty: &Type) -> bool {
    generic_argument(ty, "Option").is_some()
}

/// If `ty` is written `Wrapper<T>`, possibly with a path in front, returns `T`.
pub fn generic_argument<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
    let segment = last_segment(ty)?;
    if segment.ident != wrapper {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    match arguments.args.first()? {
        GenericArgument::Type(argument) if arguments.args.len() == 1 => Some(argument),
        _ => None,
    }
}

/// The last segment of the path `ty` is written as: `Option<X>` for `core::option::Option<X>`.
/// The derive sees how a field's type is written, not what it names, so an alias isn't seen
/// through.
fn last_segment(ty: &Type) -> Option<&PathSegment> {
    let Type::Path(path) = ty else {
        return None;
    };
    path.path.segments.last()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::ToTokens;
    use syn::parse_quote;

    /// Returns the source text of `ty`, for comparing types.
    fn text(ty: &Type) -> String {
        ty.to_token_stream().to_string()
    }

    /// The error `Members::analyze` gives for `input` read for `kind`.
    fn error(input: &DeriveInput, kind: Kind) -> String {
        Members::analyze(input, kind)
            .err()
            .expect("an error")
            .to_string()
    }

    // Each `#[ui]` field is filed by how its type is written, looking through `Option` for a
    // property's value; unmarked fields are kept apart.
    #[test]
    fn fields_are_sorted_by_role() {
        let input: DeriveInput = parse_quote! {
            struct Border {
                layout: Layout,
                #[ui] child: Property<Option<NodeId>>,
                #[ui(default = Thickness::ZERO)] padding: artic::Property<Thickness>,
                #[ui] pointer_pressed: Event<PointerEvent>,
                #[ui(content)] items: Vec<NodeId>,
            }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");

        let values: Vec<String> = members
            .properties
            .iter()
            .map(|property| text(property.value))
            .collect();
        assert_eq!(values, ["NodeId", "Thickness"]);
        let args: Vec<String> = members
            .events
            .iter()
            .map(|event| text(event.args))
            .collect();
        assert_eq!(args, ["PointerEvent"]);
        assert!(
            matches!(members.content, Some(Content::Collection { ident, method: None, .. }) if ident == "items")
        );
        assert_eq!(members.unmarked, ["layout"]);
    }

    // The derive keeps the cap as an expression for the generated descriptor.
    #[test]
    fn content_max_keeps_the_expression() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content(max = 4))] items: Vec<Stop> }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");
        let Some(Content::Collection { max: Some(max), .. }) = members.content else {
            panic!("a capped collection");
        };

        assert_eq!(max.to_token_stream().to_string(), "4");
    }

    // A property takes one value and cannot use a collection cap.
    #[test]
    fn content_max_refuses_a_property() {
        let input: DeriveInput = parse_quote! {
            struct Label { #[ui(content(max = 2))] text: Property<String> }
        };

        assert_eq!(
            error(&input, Kind::Type),
            "`max` applies only to a collection of values"
        );
    }

    // A typo in the cap cannot silently leave the list unlimited.
    #[test]
    fn content_max_refuses_an_unknown_key() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content(limit = 4))] items: Vec<Stop> }
        };

        assert_eq!(
            error(&input, Kind::Type),
            "unknown `ui` key `limit`; expected `max`"
        );
    }

    // Only one cap can govern a collection.
    #[test]
    fn content_max_refuses_a_second_cap() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content(max = 4, max = 5))] items: Vec<Stop> }
        };

        assert_eq!(error(&input, Kind::Type), "duplicate `max`");
    }

    // A shared slice on a node takes values just as a vector does.
    #[test]
    fn a_node_arc_of_a_slice_holds_values() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content)] stops: Arc<[Stop]> }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");

        assert!(matches!(
            members.content,
            Some(Content::Collection {
                method: None,
                max: None,
                ..
            })
        ));
    }

    // An Arc around any other type still takes children.
    #[test]
    fn a_node_arc_of_a_non_slice_keeps_its_children_method() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content)] items: Arc<Other> }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");

        assert!(matches!(
            members.content,
            Some(Content::Collection {
                method: Some(ContentMethod::Children),
                ..
            })
        ));
    }

    // A node's value setter cannot take the name of the builder's finish.
    #[test]
    fn a_node_collection_cannot_use_the_build_method_name() {
        let input: DeriveInput = parse_quote! {
            struct Rack { #[ui(content)] build: Vec<Stop> }
        };
        let members = Members::analyze(&input, Kind::Type).expect("valid fields");

        let error = members.check_names([]).expect_err("a reserved name");

        assert_eq!(
            error.to_string(),
            "`build` would be both the builder's finish and the content method of `build`; rename one"
        );
    }

    // `#[ui(flatten)]` makes a field a group, whatever its type looks like.
    #[test]
    fn flatten_makes_a_group() {
        let input: DeriveInput = parse_quote! {
            struct Border { #[ui(flatten)] layout: Layout }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");

        assert_eq!(members.groups[0].ident, "layout");
    }

    // A field's name in UI languages is its name in PascalCase unless `name` overrides it.
    #[test]
    fn ui_names() {
        let input: DeriveInput = parse_quote! {
            struct Border {
                #[ui] corner_radius: Property<f32>,
                #[ui(name = "BorderBrush")] brush: Property<f32>,
            }
        };

        let members = Members::analyze(&input, Kind::Type).expect("valid struct");

        let names: Vec<&str> = members
            .properties
            .iter()
            .map(|property| property.ui_name.as_str())
            .collect();
        assert_eq!(names, ["CornerRadius", "BorderBrush"]);
    }

    // An event can't be content: content is a value or child elements.
    #[test]
    fn content_on_an_event_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Button { #[ui(content)] click: Event<ClickEvent> }
        };

        assert!(error(&input, Kind::Type).contains("not an event"));
    }

    // A `Property` field without `#[ui]` is rejected, since the derive must create it with a key.
    #[test]
    fn unmarked_property_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Border { padding: Property<f32> }
        };

        assert!(error(&input, Kind::Type).starts_with("add `#[ui]` to this `Property` field"));
    }

    // Property settings on an event field are rejected.
    #[test]
    fn property_settings_on_an_event_are_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Button { #[ui(affects = render)] clicked: Event<ClickArgs> }
        };

        assert!(error(&input, Kind::Type).contains("only apply to `Property` fields"));
    }

    // A content field has no name in a UI language, so `name` on one is rejected rather than
    // dropped.
    #[test]
    fn a_name_on_content_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Border { #[ui(content, name = "Inner")] child: Child }
        };

        assert_eq!(
            error(&input, Kind::Type),
            "`name` only applies to `Property` and `Event` fields"
        );
    }

    // A `Child` or `Children` field without `#[ui]` is rejected too, rather than left as plain data
    // that no child ever reaches.
    #[test]
    fn unmarked_child_fields_are_an_error() {
        let input: DeriveInput = parse_quote! { struct Panel { items: Children } };

        assert_eq!(
            error(&input, Kind::Type),
            "add `#[ui(content)]` to this `Children` field so it holds the type's children"
        );
    }

    // A collection field that isn't the content is rejected, whatever its type: children reach a
    // type only through its content, so nothing could fill it.
    #[test]
    fn collection_fields_must_be_the_content() {
        for (ty, name) in [
            (quote::quote!(Child), "Child"),
            (quote::quote!(artic::Children), "Children"),
        ] {
            let input: DeriveInput = parse_quote! { struct Panel { #[ui] items: #ty } };

            assert_eq!(
                error(&input, Kind::Type),
                format!("a `{name}` field must be the type's content: mark it `#[ui(content)]`")
            );
        }
        let input: DeriveInput = parse_quote! { struct Gradient { #[ui] stops: Items } };
        assert_eq!(
            error(&input, Kind::Type),
            "`#[ui]` makes this field a collection of children, and only the content can be one: mark it `#[ui(content)]`, or make it a `Property` field"
        );
    }

    // A group holds only properties, and says so on the first error, marked or not.
    #[test]
    fn a_group_holds_only_properties() {
        let inputs: [DeriveInput; 4] = [
            parse_quote! { struct Common { items: Children } },
            parse_quote! { struct Common { clicked: Event<()> } },
            parse_quote! { struct Common { #[ui(content)] items: Children } },
            parse_quote! { struct Common { #[ui] clicked: Event<()> } },
        ];

        for input in inputs {
            assert_eq!(
                error(&input, Kind::Group),
                "a property group holds only `Property` fields"
            );
        }
    }

    // Only a type may be a unit struct, and the error names the derive.
    #[test]
    fn a_unit_group_is_an_error() {
        let input: DeriveInput = parse_quote! { struct Common; };

        assert!(Members::analyze(&input, Kind::Type).is_ok());
        assert_eq!(
            error(&input, Kind::Group),
            "`UiProperties` needs a struct with named fields"
        );
    }

    // A wrapper takes one type argument: two make it another type.
    #[test]
    fn two_type_arguments_are_no_wrapper() {
        assert!(generic_argument(&parse_quote!(Property<u8, u16>), "Property").is_none());
        assert_eq!(
            generic_argument(&parse_quote!(Property<u8>), "Property").map(text),
            Some("u8".to_owned())
        );
    }
}
