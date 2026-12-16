//! Registers a static item through `__private`'s `StaticInfo`, `StaticValue`, `Written`,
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

            #[allow(dead_code)]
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

            static __ITEM: __artic::StaticInfo = __artic::StaticInfo {
                value: __artic::access!({
                    static GET: fn() -> #ty = __get;
                    __artic::StaticValue::new(&GET)
                }),
                ..__artic::StaticInfo::new(
                    ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#name)),
                    ::core::stringify!(#ty),
                    ::core::any::TypeId::of::<#ty>,
                )#expose
            };
            __artic::register_static!(__ITEM);
        };
    })
}
