use crate::crate_root::{LAUNCH, crate_root};
use crate::members::unraw_name;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Error, ItemFn, ReturnType, Safety, Signature};

/// Checks the declaration before looking up the launcher in the caller's dependencies.
pub fn expand(attribute: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !attribute.is_empty() {
        return Err(Error::new_spanned(
            attribute,
            "`#[artic_launch::main]` takes no arguments",
        ));
    }
    let function: ItemFn = syn::parse2(item.clone()).map_err(|_| {
        Error::new_spanned(
            item,
            "`#[artic_launch::main]` goes on the function that returns the app's `artic::App`",
        )
    })?;
    validate(&function.sig)?;
    let root = crate_root(None, &function.sig.ident, LAUNCH)?;
    Ok(entry(function, root))
}

/// Reports every incompatible part of the signature together.
fn validate(sig: &Signature) -> syn::Result<()> {
    let mut errors: Option<Error> = None;
    let mut reject = |error| match &mut errors {
        Some(errors) => errors.combine(error),
        None => errors = Some(error),
    };
    if unraw_name(&sig.ident) == "main" {
        reject(Error::new_spanned(
            &sig.ident,
            "name the app's function something other than `main`, such as `app`. \
             The attribute writes `main`",
        ));
    }
    if let Some(token) = sig.constness {
        reject(Error::new_spanned(
            token,
            "the app's function can't be `const`",
        ));
    }
    if let Some(token) = sig.asyncness {
        reject(Error::new_spanned(
            token,
            "the app's function can't be `async`",
        ));
    }
    if let Safety::Unsafe(token) = sig.safety {
        reject(Error::new_spanned(
            token,
            "the app's function can't be `unsafe`",
        ));
    }
    if let Some(abi) = &sig.abi {
        reject(Error::new_spanned(
            abi,
            "the app's function can't be `extern`",
        ));
    }
    if !sig.generics.params.is_empty() {
        reject(Error::new_spanned(
            &sig.generics,
            "the app's function can't have generic parameters",
        ));
    }
    if !sig.inputs.is_empty() || sig.variadic.is_some() {
        reject(Error::new(
            sig.paren_token.span.join(),
            "the app's function takes no parameters",
        ));
    }
    errors.map_or(Ok(()), Err)
}

/// Keeps the function and selects the entry on the app's target.
fn entry(function: ItemFn, root: TokenStream) -> TokenStream {
    let mut name = function.sig.ident.clone();
    let span = match &function.sig.output {
        ReturnType::Type(_, ty) => ty.span(),
        ReturnType::Default => name.span(),
    };
    name.set_span(name.span().located_at(span));
    let call = quote_spanned!(span=> #root::__private::launch(#name()));
    let unsupported = quote!(any(
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32"
    ));
    quote! {
        #function

        #[cfg(not(#unsupported))]
        fn main() -> ::core::result::Result<(), #root::__private::Report> {
            #call
        }

        #[cfg(#unsupported)]
        ::core::compile_error!("`#[artic_launch::main]` has no entry for this target yet");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::members::emit::tests::unparse;
    use quote::quote;
    use syn::parse_quote;

    // The caller's target selects the desktop entry or a diagnostic on mobile and web.
    #[test]
    fn target_entries() {
        let item = parse_quote! {
            #[allow(dead_code, reason = "check that the entry keeps this attribute")]
            pub fn build() -> App { todo!() }
        };
        insta::assert_snapshot!(unparse(entry(item, quote!(::desktop))), @r#"
        #[allow(dead_code, reason = "check that the entry keeps this attribute")]
        pub fn build() -> App {
            todo!()
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        fn main() -> ::core::result::Result<(), ::desktop::__private::Report> {
            ::desktop::__private::launch(build())
        }
        #[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
        ::core::compile_error!("`#[artic_launch::main]` has no entry for this target yet");
        "#);
    }

    // A raw identifier still takes the name reserved for the generated entry.
    #[test]
    fn raw_main_is_reserved() {
        let error = expand(
            quote!(),
            quote!(
                fn r#main() {}
            ),
        )
        .unwrap_err();
        assert!(error.to_string().contains("other than `main`"));
    }
}
