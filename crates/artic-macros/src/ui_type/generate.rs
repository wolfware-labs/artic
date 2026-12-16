use crate::crate_root::{REGISTRY, crate_root};
use crate::members::emit::{
    Access, access_tokens, affects_tokens, checks, default_impl, inheritance_tokens, key_path,
    key_static, properties_static, property_checks, visits,
};
use crate::members::{Content, GroupField, Members, PropertyField, generic_argument, value_type};
use crate::ui_type::analysis::TypeAnalysis;
use crate::ui_type::attributes::{Attached, Target, Whitespace};
use crate::ui_type::builders::builders;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::Ident;
use syn::ext::IdentExt;
use syn::spanned::Spanned;

/// Writes the code for one derived struct: its property keys, `Default`, `Object` and `UiType`
/// impls, its registry descriptors and entry, and the checks on its field types.
pub fn generate(analysis: &TypeAnalysis) -> syn::Result<TokenStream> {
    let root = crate_root(
        analysis.attributes.crate_path.as_ref(),
        analysis.ident,
        REGISTRY,
    )?;
    let ident = analysis.ident;
    let members = &analysis.members;
    let attached = &analysis.attributes.attached;
    let is_value = analysis.attributes.value.is_some();
    let keys = members.properties.iter().map(key_static);
    let default_impl = (members.required.is_empty() && !is_value)
        .then(|| default_impl(ident, members, override_defaults(analysis)));
    let visits = visits(members);
    let group_items = group_items(ident, members);
    let descriptors = descriptors(ident, members, attached);
    let attached_keys = attached.iter().map(attached_key);
    let value_provider = value_provider(analysis);
    let content_functions = content_functions(ident, members, is_value);
    let builders = (!is_value).then(|| builders(analysis));
    let value_impl = is_value.then(|| quote!(impl __artic::UiValue for #ident {}));
    let written_as = if analysis.attributes.text.is_some() {
        quote!(__artic::AsText)
    } else {
        quote!(__artic::AsObject)
    };
    let from_object = if is_value {
        quote!(__artic::TakesObject)
    } else {
        quote!(__artic::RefusesObject)
    };
    let attached_helpers = attached
        .iter()
        .map(|attached| attached_helpers(ident, attached));
    let type_info = type_info(analysis);
    let checks = checks(
        members,
        attached
            .iter()
            .flat_map(|attached| property_checks(value_type(&attached.ty))),
    );
    Ok(quote! {
        const _: () = {
            use #root::__private as __artic;

            #(#keys)*

            #default_impl

            impl __artic::Object for #ident {
                fn visit_properties(&self, visitor: &mut __artic::PropertyVisitor<'_>) {
                    #visits
                }
            }

            #group_items

            #descriptors

            #(#attached_keys)*

            #value_provider

            #content_functions

            impl #ident {
                #builders

                #(#attached_helpers)*
            }

            #type_info

            impl __artic::Written for #ident {
                type As = #written_as;
                type FromObject = #from_object;
            }

            #value_impl

            #checks
        };
    })
}

/// The call to `OverrideDefaults::override_defaults` on the new value, for a type that asks for it.
pub fn override_defaults(analysis: &TypeAnalysis) -> Option<TokenStream> {
    analysis
        .attributes
        .override_defaults
        .then(|| quote!(<Self as __artic::OverrideDefaults>::override_defaults(&__artic_value);))
}

/// The const checks that no group in `groups` has a field named like `field`, the type's `what`,
/// whose method would hide the group's.
fn hides_no_group_field<'a>(
    groups: &'a [GroupField<'a>],
    what: &str,
    field: &Ident,
) -> impl Iterator<Item = TokenStream> + 'a {
    let field_name = field.to_string();
    let message = format!(
        "the {what} `{}` has the name of a field of a group this type flattens; its method would hide the group's",
        field.unraw()
    );
    groups.iter().map(move |group| {
        let ty = group.ty;
        quote!(::core::assert!(!__artic::group_has_field(<#ty as __artic::PropertyGroup>::PROPERTIES, #field_name), #message);)
    })
}

/// For each flattened group: its `HasGroup` impl, and the const checks that no property of the
/// type and no other group has a field of one of its names, whose methods would clash.
fn group_items(ident: &Ident, members: &Members) -> TokenStream {
    let groups = &members.groups;
    let impls = groups.iter().map(|group| {
        let (ty, field_ident) = (group.ty, group.ident);
        quote! {
            impl __artic::HasGroup<#ty> for #ident {
                fn group(&self) -> &#ty {
                    &self.#field_ident
                }
            }
        }
    });
    let own_field_checks = members
        .properties
        .iter()
        .flat_map(|field| hides_no_group_field(groups, "property", field.ident));
    let content_checks = match &members.content {
        Some(Content::Collection { ident: field, .. }) => {
            hides_no_group_field(groups, "content field", field).collect()
        }
        _ => Vec::new(),
    };
    let pair_checks = groups.iter().enumerate().flat_map(|(index, first)| {
        groups[index + 1..].iter().map(move |second| {
            let (a, b) = (first.ty, second.ty);
            let message = format!(
                "the groups in `{}` and `{}` have a field of one name; their methods would clash",
                first.ident, second.ident
            );
            quote!(::core::assert!(!__artic::groups_share_field(<#a as __artic::PropertyGroup>::PROPERTIES, <#b as __artic::PropertyGroup>::PROPERTIES), #message);)
        })
    });
    quote! {
        #(#impls)*

        const _: () = {
            #(#own_field_checks)*
            #(#content_checks)*
            #(#pair_checks)*
        };
    }
}

/// The descriptor statics the type's `TypeInfo` points at: its properties, a value's plain fields
/// among them, its events, attached properties and groups.
fn descriptors(ident: &Ident, members: &Members, attached: &[Attached]) -> TokenStream {
    let properties = properties_static(ident, members);
    let events = members.events.iter().map(|event| {
        let (name, args) = (&event.ui_name, event.args);
        quote!(__artic::EventInfo { name: #name, args_type: ::core::stringify!(#args) })
    });
    let attached_infos = attached.iter().map(attached_info);
    let groups = members.groups.iter().map(|group| {
        let ty = group.ty;
        let field_name = group.ident.to_string();
        quote!(__artic::PropertyGroupInfo {
            field: #field_name,
            properties: <#ty as __artic::PropertyGroup>::PROPERTIES,
            methods: <#ty as __artic::PropertyGroup>::METHODS,
        })
    });
    let (event_count, attached_count, group_count) =
        (members.events.len(), attached.len(), members.groups.len());
    quote! {
        #properties
        static __EVENTS: [__artic::EventInfo; #event_count] = [#(#events),*];
        static __ATTACHED: [__artic::AttachedPropertyInfo; #attached_count] = [#(#attached_infos),*];
        static __GROUPS: [__artic::PropertyGroupInfo; #group_count] = [#(#groups),*];
    }
}

/// Checks a value collection's capacity or restores its items after a refused batch.
/// The collection reports a wrong owner.
fn with_content_field(body: TokenStream) -> TokenStream {
    quote! {
        if let ::core::option::Option::Some(items) = __content_field(tree, owner) {
            #body
        }
    }
}

/// The collection field accessor and the operation for adding one child. A value's collection
/// must be a `ValueCollection`. Both operations on its `ContentInfo` use the same accessor.
fn content_functions(ident: &Ident, members: &Members, is_value: bool) -> Option<TokenStream> {
    let Some(Content::Collection {
        ident: field_ident,
        ty,
        max,
        ..
    }) = &members.content
    else {
        return None;
    };
    let limit = max
        .as_ref()
        .map(|max| quote!(const __MAX_ITEMS: usize = #max;));
    let check = max.as_ref().map(|_| {
        with_content_field(quote! {
            __artic::check_capacity(__MAX_ITEMS, items.len(), 1)?;
        })
    });
    let value_check = is_value.then(|| quote!(const _: () = __artic::value_collection::<#ty>();));
    Some(quote! {
        #limit
        fn __content_field<'a>(
            tree: &'a mut __artic::UiTree,
            owner: __artic::NodeId,
        ) -> ::core::option::Option<&'a mut #ty> {
            tree.get_as_mut::<#ident>(owner).map(|node| &mut node.#field_ident)
        }

        fn __add_child(
            tree: &mut __artic::UiTree,
            owner: __artic::NodeId,
            child: __artic::NodeId,
        ) -> ::core::result::Result<(), __artic::ValueError> {
            #value_check
            #check
            <#ty as __artic::UiCollection>::add_child(tree, owner, child, __content_field)
        }
    })
}

/// The type's content as `one_content` resolves it at compile time: its own content member, if
/// any, and each flattened group's.
fn content_info(members: &Members) -> TokenStream {
    let own = match &members.content {
        None => quote!(::core::option::Option::None),
        Some(Content::Property(index)) => {
            quote!(::core::option::Option::Some(__artic::ContentInfo::Property(__artic::PropertyRef {
                group: ::core::option::Option::None,
                info: &__PROPERTIES[#index],
            })))
        }
        Some(Content::Collection {
            ident,
            ty,
            method,
            max,
            ..
        }) => {
            let name = ident.to_string();
            let add = quote! {
                <#ty as __artic::UiCollection>::add_children(
                    tree, owner, children, __content_field,
                )
            };
            let add_children = if method.is_none() {
                let check = max.as_ref().map(|_| {
                    quote! {
                        __artic::check_capacity(__MAX_ITEMS, 0, children.len())?;
                    }
                });
                let restore = with_content_field(quote! {
                    *items = old;
                });
                quote! {
                    let old = match __content_field(tree, owner) {
                        ::core::option::Option::Some(items) => {
                            #check
                            ::core::option::Option::Some(::core::mem::take(items))
                        }
                        ::core::option::Option::None => ::core::option::Option::None,
                    };
                    let result = #add;
                    if result.is_err() && let ::core::option::Option::Some(old) = old {
                        #restore
                    }
                    result
                }
            } else {
                add
            };
            let max = match max {
                Some(_) => quote!(::core::option::Option::Some(__MAX_ITEMS)),
                None => quote!(::core::option::Option::None),
            };
            let method = match method {
                Some(method) => {
                    let variant = method.variant();
                    quote!(::core::option::Option::Some(__artic::ContentMethod::#variant))
                }
                None => quote!(::core::option::Option::None),
            };
            quote!(::core::option::Option::Some(__artic::ContentInfo::Collection {
                field: #name,
                method: #method,
                max: #max,
                takes: <#ty as __artic::UiCollection>::takes,
                convert_items: <#ty as __artic::UiCollection>::CONVERT_ITEMS,
                text_wrapper: <#ty as __artic::UiCollection>::text_wrapper,
                add_child: __add_child,
                add_children: |tree, owner, children| { #add_children },
            }))
        }
    };
    let groups = members.groups.iter().map(|group| {
        let ty = group.ty;
        let field_name = group.ident.to_string();
        quote!(__artic::group_content(#field_name, <#ty as __artic::PropertyGroup>::CONTENT))
    });
    quote!(__artic::one_content(&[#own, #(#groups),*]))
}

/// The type's `TypeInfo`, its `UiType` impl and its registry entry.
fn type_info(analysis: &TypeAnalysis) -> TokenStream {
    let ident = analysis.ident;
    let content = content_info(&analysis.members);
    let value_provider = if analysis.attributes.value_provider.is_some() {
        quote!(::core::option::Option::Some(&__VALUE_PROVIDER))
    } else {
        quote!(::core::option::Option::None)
    };
    let whitespace = match analysis.attributes.whitespace {
        Whitespace::Collapse => quote!(__artic::Whitespace::Collapse),
        Whitespace::Significant => quote!(__artic::Whitespace::Significant),
    };
    let code_type_root = analysis.attributes.code_type_root;
    let register =
        (!analysis.attributes.unregistered).then(|| quote!(__artic::register_type!(__TYPE_INFO);));
    let kind = if analysis.attributes.value.is_some() {
        quote!(__artic::TypeKind::Value)
    } else {
        quote!(__artic::TypeKind::Node)
    };
    let (new_fn, new) = if analysis.members.required.is_empty() {
        let new_fn = quote! {
            fn __new(tree: &mut __artic::UiTree) -> __artic::NodeId {
                tree.alloc(::std::boxed::Box::new(<#ident as ::core::default::Default>::default()))
            }
        };
        (new_fn, quote!(::core::option::Option::Some(__new)))
    } else {
        (TokenStream::new(), quote!(::core::option::Option::None))
    };
    let (from_view, rebind_view) = match &analysis.attributes.view {
        Some(view) => (
            quote!(__artic::from_view!(#view::View, #ident)),
            quote!(__artic::rebind_view!(#view::View, #ident)),
        ),
        None => (
            quote!(::core::option::Option::None),
            quote!(::core::option::Option::None),
        ),
    };
    quote! {
        #new_fn

        static __TYPE_INFO: __artic::TypeInfo = __artic::TypeInfo {
            name: ::core::stringify!(#ident),
            rust_path: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)),
            is: __artic::is_a::<#ident>,
            new: #new,
            from_view: #from_view,
            rebind_view: #rebind_view,
            kind: #kind,
            content: #content,
            properties: &__PROPERTIES,
            groups: &__GROUPS,
            events: &__EVENTS,
            attached_properties: &__ATTACHED,
            value_provider: #value_provider,
            whitespace: #whitespace,
            code_type_root: #code_type_root,
        };

        impl __artic::UiType for #ident {
            const TYPE_INFO: &'static __artic::TypeInfo = &__TYPE_INFO;
        }

        #register
    }
}

/// The `ValueProviderInfo` static of a value provider, or nothing for another type. Every
/// property is a named argument, and `positional(...)` lists those also set by position.
fn value_provider(analysis: &TypeAnalysis) -> TokenStream {
    let Some(positional) = &analysis.attributes.value_provider else {
        return TokenStream::new();
    };
    let properties = &analysis.members.properties;
    let by_position: Vec<&PropertyField> = positional
        .iter()
        .map(|argument| {
            properties
                .iter()
                .find(|field| field.ident == argument)
                .expect("checked to name a property")
        })
        .collect();
    let positional = by_position.iter().map(|field| arg_info(field));
    let named = properties.iter().map(|field| arg_info(field));
    let (positional_count, named_count) = (by_position.len(), properties.len());
    quote! {
        static __POSITIONAL: [__artic::ArgInfo; #positional_count] = [#(#positional),*];
        static __NAMED: [__artic::ArgInfo; #named_count] = [#(#named),*];
        static __VALUE_PROVIDER: __artic::ValueProviderInfo = __artic::ValueProviderInfo {
            positional: &__POSITIONAL,
            named: &__NAMED,
        };
    }
}

/// The `ArgInfo` of a property used as a value provider argument: its name and value type, as in
/// its `PropertyInfo`.
fn arg_info(field: &PropertyField) -> TokenStream {
    let inner = field.inner;
    let key = key_path(field);
    quote!(__artic::ArgInfo { name: #key.name(), value_type: ::core::stringify!(#inner) })
}

/// The `static AttachedKey` of one attached property.
fn attached_key(attached: &Attached) -> TokenStream {
    let Attached {
        name,
        ty,
        spec,
        key_static: key,
        ..
    } = attached;
    let default = match &spec.default {
        Some(expression) => quote!(#expression),
        None => quote_spanned!(ty.span()=> <#ty as ::core::default::Default>::default()),
    };
    let affects = affects_tokens(&spec.affects);
    let inheritance = inheritance_tokens(spec.inherits.as_ref());
    quote! {
        static #key: __artic::AttachedKey<#ty> = __artic::AttachedKey::new(#name, #affects, #inheritance, || #default);
    }
}

/// The key constant and the `set_<name>` and `<name>` helpers of one attached property.
fn attached_helpers(owner: &Ident, attached: &Attached) -> TokenStream {
    let Attached {
        ty,
        key_static: key,
        constant,
        getter,
        setter,
        ..
    } = attached;
    let name = attached.name.value();
    let property = format!("`{owner}.{name}`");
    let constant_doc = format!("The {property} attached property.");
    let setter_doc = format!("Sets {property} on `node`, at local precedence.");
    let getter_doc = format!("Returns {property} of `node`, or its default when nothing set it.");
    quote! {
        #[doc = #constant_doc]
        pub const #constant: &'static __artic::AttachedKey<#ty> = &#key;

        #[doc = #setter_doc]
        pub fn #setter(tree: &mut __artic::UiTree, node: impl ::core::convert::Into<__artic::NodeId>, value: #ty) {
            tree.attached_property(node.into(), Self::#constant).set(value);
        }

        #[doc = #getter_doc]
        #[must_use]
        pub fn #getter(tree: &__artic::UiTree, node: impl ::core::convert::Into<__artic::NodeId>) -> #ty {
            tree.attached(node.into(), Self::#constant)
        }
    }
}

/// The `AttachedPropertyInfo` of one attached property, whose access writes the node's value of
/// the property's key: its attached value, or its field that shares the key.
fn attached_info(attached: &Attached) -> TokenStream {
    let Attached {
        name,
        ty,
        target,
        key_static: key,
        ..
    } = attached;
    let target = match target {
        Target::Any => quote!(__artic::AttachedTarget::Any),
        Target::Children => quote!(__artic::AttachedTarget::ChildrenOfOwner),
    };
    let inner = generic_argument(ty, "Option");
    let optional = inner.is_some();
    let literal = match inner {
        Some(inner) => quote!(__artic::optional_literal!(#inner)),
        None => quote!(__artic::literal!(#ty)),
    };
    let value = inner.unwrap_or(ty);
    let access = access_tokens(&Access {
        value,
        optional,
        name: quote!(#name),
        level: quote!(level),
        write: &|value| quote!(__artic::set_attached(tree, node, &#key, level, #value)),
        clear: quote!(|tree, node, level| __artic::clear_attached(tree, node, &#key, level)),
    });
    quote! {
        __artic::AttachedPropertyInfo {
            name: #name,
            value_type: ::core::stringify!(#ty),
            value_type_id: ::core::option::Option::Some(::core::any::TypeId::of::<#value>),
            nullable: #optional,
            target: #target,
            literal: #literal,
            access: __artic::access!(#access),
        }
    }
}
