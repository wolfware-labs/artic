//! Registers a static item through `__private`'s `StaticInfo`, `Written`,
//! `StaticRoute`, `register_static!` and `access!` (the re-export of `__access!`).

use crate::crate_root::{REGISTRY, crate_root};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Error, Ident, Item, StaticMutability, Token, Visibility};

/// Keeps the item and registers its exact type and the getter a runtime loader uses.
pub fn expand(attribute: TokenStream, tokens: TokenStream) -> syn::Result<TokenStream> {
    let args = Punctuated::<Ident, Token![,]>::parse_terminated.parse2(attribute)?;
    let mut exposed = false;
    for arg in args {
        if arg != "expose" {
            return Err(Error::new(arg.span(), "expected `expose`"));
        }
        if exposed {
            return Err(Error::new(arg.span(), "repeated `expose`"));
        }
        exposed = true;
    }
    let item: Item = syn::parse2(tokens)?;
    let (visibility, name, ty) = match &item {
        Item::Const(item) => (&item.vis, &item.ident, &item.ty),
        Item::Static(item) if matches!(item.mutability, StaticMutability::None) => {
            (&item.vis, &item.ident, &item.ty)
        }
        _ => {
            return Err(Error::new(
                item.span(),
                "`#[ui_static]` requires a constant or immutable static",
            ));
        }
    };
    if !matches!(visibility, Visibility::Public(_)) {
        return Err(Error::new(
            name.span(),
            "`#[ui_static]` requires a public item",
        ));
    }
    if name == "_" {
        return Err(Error::new(
            name.span(),
            "`#[ui_static]` requires a named item",
        ));
    }
    let root = crate_root(None, name, REGISTRY)?;
    let expose = exposed.then(|| quote!(.with_exposed()));
    let route = quote_spanned!(ty.span()=>
        <#ty as __artic::Written>::As: __artic::StaticRoute<#ty>
    );
    let clone = quote_spanned!(ty.span()=> ::core::clone::Clone::clone(&self::#name));
    Ok(quote! {
        #item
        const _: () = {
            use #root::__private as __artic;

            #[allow(dead_code, reason = "only the compiler reads these bounds")]
            fn __checks() where #route {
                let _ = __get;
            }

            #[allow(
                clippy::clone_on_copy,
                reason = "the getter must clone the item even when its type also implements Copy"
            )]
            fn __get() -> #ty {
                #clone
            }

            const __INFO: __artic::StaticInfo = __artic::StaticInfo::new(
                ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#name)),
                ::core::stringify!(#ty),
                ::core::any::TypeId::of::<#ty>,
            )#expose;
            static __ITEM: __artic::StaticInfo = match __artic::access!({
                static GET: fn() -> #ty = __get;
                __INFO.with_getter(&GET)
            }) {
                ::core::option::Option::Some(__info) => __info,
                ::core::option::Option::None => __INFO,
            };
            __artic::register_static!(__ITEM);
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    /// Returns the diagnostic for an invalid registration.
    fn error(attribute: TokenStream, item: TokenStream) -> String {
        expand(attribute, item)
            .expect_err("invalid static")
            .to_string()
    }

    // An unknown argument points the author to the supported option.
    #[test]
    fn unknown_argument_names_the_expected_option() {
        let item = quote! { pub const SIZE: i32 = 2; };
        assert_eq!(error(quote!(public), item), "expected `expose`");
    }

    // A second expose flag is an error even when the first one is valid.
    #[test]
    fn expose_cannot_be_repeated() {
        let item = quote! { pub const SIZE: i32 = 2; };
        assert_eq!(error(quote!(expose, expose), item), "repeated `expose`");
    }

    // The generated getter cannot safely read a mutable static.
    #[test]
    fn mutable_statics_are_rejected() {
        let item = quote! { pub static mut SIZE: i32 = 2; };
        assert_eq!(
            error(quote!(), item),
            "`#[ui_static]` requires a constant or immutable static"
        );
    }

    // Runtime exposure cannot override Rust visibility.
    #[test]
    fn expose_does_not_make_a_restricted_item_public() {
        let item = quote! { pub(crate) const SIZE: i32 = 2; };
        assert_eq!(
            error(quote!(expose), item),
            "`#[ui_static]` requires a public item"
        );
    }

    // An anonymous constant has no path a view can name.
    #[test]
    fn anonymous_constants_are_rejected() {
        let item = quote! { pub const _: i32 = 2; };
        assert_eq!(
            error(quote!(), item),
            "`#[ui_static]` requires a named item"
        );
    }
}
