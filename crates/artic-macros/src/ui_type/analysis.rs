use crate::members::{Content, Kind, Members, named_collection, unraw_name};
use crate::ui_type::attributes::{TypeAttributes, Whitespace, parse_type_attributes};
use syn::{DeriveInput, Error, Ident};

/// A struct read for `UiType`: its fields and its struct attributes.
pub struct TypeAnalysis<'a> {
    pub ident: &'a Ident,
    pub members: Members<'a>,
    pub attributes: TypeAttributes,
}

/// Reads the struct's attributes and its fields, and checks what they generate together.
pub fn analyze(input: &DeriveInput) -> syn::Result<TypeAnalysis<'_>> {
    let attributes = parse_type_attributes(input)?;
    check_value(&attributes)?;
    let kind = if attributes.value.is_some() {
        Kind::Value
    } else {
        Kind::Type
    };
    let members = Members::analyze(input, kind)?;
    check_attached(&attributes)?;
    members.check_names(attributes.attached.iter().flat_map(|attached| {
        let name = attached.name.value();
        [
            (&attached.getter, "getter"),
            (&attached.setter, "setter"),
            (&attached.constant, "constant"),
        ]
        .map(|(item, role)| {
            (
                unraw_name(item),
                format!("the {role} of the attached property `{name}`"),
                attached.name.span(),
            )
        })
    }))?;
    check_positional(&input.ident, &attributes, &members)?;
    check_code_type_root(&attributes, &members)?;
    check_view(&attributes, &members)?;
    Ok(TypeAnalysis {
        ident: &input.ident,
        members,
        attributes,
    })
}

/// Rejects, on a value, the settings only a node type has: a value has no element of its own in
/// the tree, so it owns no attached property, is no value provider, view root or code type, and
/// keeps its text as its content gives it.
fn check_value(attributes: &TypeAttributes) -> syn::Result<()> {
    let Some(span) = attributes.value else {
        if let Some(text) = attributes.text {
            return Err(Error::new(text, "`text` requires `value`"));
        }
        return Ok(());
    };
    let node_only = !attributes.attached.is_empty()
        || attributes.value_provider.is_some()
        || attributes.override_defaults
        || attributes.code_type_root
        || attributes.view.is_some()
        || attributes.whitespace != Whitespace::Collapse;
    if node_only {
        return Err(Error::new(
            span,
            "a value takes no `attached`, `value_provider`, `override_defaults`, `code_type_root`, `view` or `whitespace`",
        ));
    }
    Ok(())
}

/// Rejects two attached properties with one name.
fn check_attached(attributes: &TypeAttributes) -> syn::Result<()> {
    for (index, attached) in attributes.attached.iter().enumerate() {
        let name = attached.name.value();
        if attributes.attached[..index]
            .iter()
            .any(|earlier| earlier.name.value() == name)
        {
            return Err(Error::new_spanned(
                &attached.name,
                format_args!("this type already declares the attached property `{name}`"),
            ));
        }
    }
    Ok(())
}

/// Rejects a code type root whose content is a collection other than `Child` or `Children`: a
/// view's code type takes the root's content as a field of one of those two types.
fn check_code_type_root(attributes: &TypeAttributes, members: &Members) -> syn::Result<()> {
    match &members.content {
        Some(Content::Collection { ty, .. })
            if attributes.code_type_root && named_collection(ty).is_none() =>
        {
            Err(Error::new_spanned(
                ty,
                "a `code_type_root` type's content must be a `Child` or `Children` field",
            ))
        }
        _ => Ok(()),
    }
}

/// Rejects `view` on a type whose required fields aren't `ui` alone: its thunk creates the type
/// with `new` from the view's named nodes and nothing else. It also rejects `view` on an
/// `unregistered` type because a view's code type must be registered.
fn check_view(attributes: &TypeAttributes, members: &Members) -> syn::Result<()> {
    match (&attributes.view, &members.required[..]) {
        (Some(view), _) if attributes.unregistered => Err(Error::new_spanned(
            view,
            "a view's code type must be registered",
        )),
        (Some(view), required) if !matches!(required, [field] if field.ident == "ui") => {
            Err(Error::new_spanned(
                view,
                "`view` needs `ui`, the view's named nodes, as the only `required` field",
            ))
        }
        _ => Ok(()),
    }
}

/// Rejects a positional argument that isn't a property, or that is listed twice.
fn check_positional(
    owner: &Ident,
    attributes: &TypeAttributes,
    members: &Members,
) -> syn::Result<()> {
    let Some(positional) = &attributes.value_provider else {
        return Ok(());
    };
    for (index, argument) in positional.iter().enumerate() {
        let is_property = members
            .properties
            .iter()
            .any(|field| field.ident == argument);
        if !is_property {
            return Err(Error::new_spanned(
                argument,
                format_args!("`positional({argument})` names no property of `{owner}`"),
            ));
        }
        if positional[..index].contains(argument) {
            return Err(Error::new_spanned(
                argument,
                format_args!("`{argument}` is listed twice in `positional(...)`"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use syn::parse_quote;

    /// The error `analyze` gives for `input`.
    fn error(input: &DeriveInput) -> String {
        analyze(input).err().expect("a name clash").to_string()
    }

    // `view` needs the struct's required fields to be `ui` alone, the view's named nodes, which its
    // thunk passes to `new`.
    #[test]
    fn view_needs_ui_as_the_only_required_field() {
        let fits: DeriveInput = parse_quote! {
            #[ui(view = login_view)]
            struct Login { #[ui(required)] ui: login_view::View, attempts: u32 }
        };
        let extra: DeriveInput = parse_quote! {
            #[ui(view = login_view)]
            struct Login { #[ui(required)] ui: login_view::View, #[ui(required)] session: u32 }
        };
        let other: DeriveInput = parse_quote! {
            #[ui(view = login_view)]
            struct Login { #[ui(required)] session: login_view::View }
        };
        let none: DeriveInput = parse_quote! {
            #[ui(view = login_view)]
            struct Login { attempts: u32 }
        };

        assert!(analyze(&fits).is_ok());
        for input in [extra, other, none] {
            assert_eq!(
                error(&input),
                "`view` needs `ui`, the view's named nodes, as the only `required` field"
            );
        }
    }

    // A property named like the builder's start or finish is rejected: its method would clash.
    #[test]
    fn builder_names_are_reserved() {
        for (field, words) in [
            ("new", "the builder's start"),
            ("build", "the builder's finish"),
        ] {
            let field = Ident::new(field, proc_macro2::Span::call_site());
            let input: DeriveInput = parse_quote! { struct Border { #[ui] #field: Property<f32> } };

            assert_eq!(
                error(&input),
                format!(
                    "`{field}` would be both {words} and the method of the property `{field}`; rename one"
                )
            );
        }
    }

    // A field that generates no member may use a builder name.
    #[test]
    fn builder_names_are_free_for_members_without_methods() {
        let input: DeriveInput = parse_quote! { struct Button { #[ui] new: Event<ClickArgs> } };

        assert!(analyze(&input).is_ok());
    }

    // A property named `type_info` with its own key is rejected: its key constant would hide
    // `UiType::TYPE_INFO`.
    #[test]
    fn type_info_is_reserved() {
        let input: DeriveInput = parse_quote! { struct Border { #[ui] type_info: Property<f32> } };

        assert_eq!(
            error(&input),
            "`TYPE_INFO` would be both `UiType::TYPE_INFO` and the key constant of the property `type_info`; rename one"
        );
    }

    // A property with a shared key gets no constant, so it may be named `type_info`.
    #[test]
    fn type_info_is_free_with_a_shared_key() {
        let input: DeriveInput =
            parse_quote! { struct Border { #[ui(key = INFO)] type_info: Property<f32> } };

        assert!(analyze(&input).is_ok());
    }

    // A property written in SCREAMING_SNAKE_CASE would get a method and a key constant of one name.
    #[test]
    fn method_clashing_with_its_own_key_constant_is_an_error() {
        let input: DeriveInput = parse_quote! { struct Border { #[ui] PADDING: Property<f32> } };

        assert_eq!(
            error(&input),
            "`PADDING` would be both the method of the property `PADDING` and the key constant of the property `PADDING`; rename one"
        );
    }

    // An attached property whose getter would be `new` or `build` is rejected.
    #[test]
    fn attached_getter_named_like_a_builder_method_is_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "Build", ty = usize, target = children))]
            struct Grid;
        };

        assert_eq!(
            error(&input),
            "`build` would be both the builder's finish and the getter of the attached property `Build`; rename one"
        );
    }

    // Two attached properties whose names differ but give the same helpers are rejected.
    #[test]
    fn attached_names_with_the_same_helpers_are_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "FooBar", ty = usize, target = any))]
            #[ui(attached(name = "fooBar", ty = usize, target = any))]
            struct Grid;
        };

        assert_eq!(
            error(&input),
            "`foo_bar` would be both the getter of the attached property `FooBar` and the getter of the attached property `fooBar`; rename one"
        );
    }

    // A property's key constant and an attached property's constant with one name are rejected.
    #[test]
    fn key_constant_clashing_with_an_attached_constant_is_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "Row", ty = usize, target = children))]
            struct Grid { #[ui] Row: Property<usize> }
        };

        assert_eq!(
            error(&input),
            "`ROW` would be both the key constant of the property `Row` and the constant of the attached property `Row`; rename one"
        );
    }

    // An attached property's helpers split an acronym as a word, so `URLField`'s getter is
    // `url_field`, and a property of that name clashes with it.
    #[test]
    fn attached_acronym_gives_one_word_helpers() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "URLField", ty = usize, target = children))]
            struct Form { #[ui] url_field: Property<usize> }
        };

        assert_eq!(
            error(&input),
            "`url_field` would be both the method of the property `url_field` and the getter of the attached property `URLField`; rename one"
        );
    }

    // An attached name whose getter isn't an identifier is rejected, rather than panicking later.
    #[test]
    fn attached_name_that_is_not_an_identifier_is_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "Row Span", ty = usize, target = children))]
            struct Grid;
        };

        assert_eq!(
            error(&input),
            "`Row Span` can't name an attached property: its getter would be `row span`, which isn't a Rust identifier"
        );
    }

    // An attached name whose getter is `self`, `crate` or `super` is rejected: those can't be raw.
    #[test]
    fn attached_name_that_is_a_path_keyword_is_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(attached(name = "SELF", ty = usize, target = children))]
            struct Grid;
        };

        assert_eq!(
            error(&input),
            "`SELF` can't name an attached property: its getter would be `self`, which can't be a raw identifier"
        );
    }

    // Two fields whose key constants are one name, such as `row_span` and `rowSpan`, are rejected.
    #[test]
    fn fields_with_one_key_constant_are_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Grid { #[ui] row_span: Property<usize>, #[ui] rowSpan: Property<usize> }
        };

        assert_eq!(
            error(&input),
            "`ROW_SPAN` would be both the key constant of the property `row_span` and the key constant of the property `rowSpan`; rename one"
        );
    }

    // The content method, named after its field, takes part in the name check, so it can't take a
    // reserved name.
    #[test]
    fn content_method_clashing_with_a_reserved_name_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Panel {
                #[ui(content)] build: Children,
            }
        };

        assert_eq!(
            error(&input),
            "`build` would be both the builder's finish and the content method of `build`; rename one"
        );
    }

    // A code type root's content can't be a collection of its own: the code type takes it as a
    // `Child` or `Children` field.
    #[test]
    fn code_type_root_with_another_collection_is_an_error() {
        let input: DeriveInput = parse_quote! {
            #[ui(code_type_root)]
            struct Host {
                #[ui(content)] items: Items,
            }
        };
        let children: DeriveInput = parse_quote! {
            #[ui(code_type_root)]
            struct Host {
                #[ui(content)] items: Children,
            }
        };

        assert_eq!(
            error(&input),
            "a `code_type_root` type's content must be a `Child` or `Children` field"
        );
        assert!(analyze(&children).is_ok());
    }

    // A raw content field is checked by the name it stands for, as its method is.
    #[test]
    fn raw_content_method_clashing_with_a_reserved_name_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Panel {
                #[ui(content)] r#build: Children,
            }
        };

        assert_eq!(
            error(&input),
            "`build` would be both the builder's finish and the content method of `r#build`; rename one"
        );
    }
}
