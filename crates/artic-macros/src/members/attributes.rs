use crate::members::unraw_name;
use proc_macro2::Span;
use syn::meta::ParseNestedMeta;
use syn::parse::ParseStream;
use syn::{Error, Expr, Field, Ident, LitStr, Meta, Path, Token};

/// The settings a field property and an attached property share.
#[derive(Default)]
#[cfg_attr(test, derive(Debug))]
pub struct PropertySpec {
    pub default: Option<Expr>,
    pub affects: Vec<Ident>,
    pub inherits: Option<Inherits>,
}

/// What `#[ui(...)]` on a field says.
#[derive(Default)]
#[cfg_attr(test, derive(Debug))]
pub struct FieldAttributes {
    pub spec: PropertySpec,
    pub key: Option<Path>,
    pub name: Option<LitStr>,
    pub flatten: Option<Span>,
    pub content: Option<Span>,
    pub max: Option<Box<Expr>>,
    pub required: Option<Span>,
}

impl FieldAttributes {
    /// Whether the field has a setting only a property takes: `default`, `key`, `affects` or
    /// `inherits`.
    pub fn sets_property(&self) -> bool {
        self.spec.default.is_some()
            || self.key.is_some()
            || !self.spec.affects.is_empty()
            || self.spec.inherits.is_some()
    }
}

/// How a property inherits, from a bare `inherits` or `inherits = path`.
#[cfg_attr(test, derive(Debug))]
pub enum Inherits {
    Replace,
    Combine(Path),
}

/// Reads `meta` into `spec` if it's `default`, `affects` or `inherits`, and returns whether it
/// was. `affects` takes lowercase stage names joined with `|`: artic-core's `Affects` names the
/// stages, so one it doesn't have fails to compile at its span.
pub fn parse_spec_setting(meta: &ParseNestedMeta, spec: &mut PropertySpec) -> syn::Result<bool> {
    if meta.path.is_ident("default") {
        spec.default = Some(meta.value()?.parse::<Expr>()?);
    } else if meta.path.is_ident("affects") {
        let input = meta.value()?;
        spec.affects = vec![parse_stage(input)?];
        while input.peek(Token![|]) {
            input.parse::<Token![|]>()?;
            spec.affects.push(parse_stage(input)?);
        }
    } else if meta.path.is_ident("inherits") {
        spec.inherits = Some(if meta.input.peek(Token![=]) {
            Inherits::Combine(meta.value()?.parse::<Path>()?)
        } else {
            Inherits::Replace
        });
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Reads one stage of `affects`, which is written in lowercase: `layout`, not `Layout`.
fn parse_stage(input: ParseStream) -> syn::Result<Ident> {
    let stage: Ident = input.parse()?;
    let name = unraw_name(&stage);
    let lowercase = name.to_lowercase();
    if name != lowercase {
        return Err(Error::new_spanned(
            &stage,
            format_args!("write the stage `{name}` in lowercase, as `{lowercase}`"),
        ));
    }
    Ok(stage)
}

/// Reads a field's `#[ui]` or `#[ui(...)]` attribute, or returns `None` if it has none.
pub fn parse_field_attributes(field: &Field) -> syn::Result<Option<FieldAttributes>> {
    let mut found = None;
    for attribute in field
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("ui"))
    {
        let attributes = found.get_or_insert_with(FieldAttributes::default);
        if matches!(attribute.meta, Meta::Path(_)) {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if parse_spec_setting(&meta, &mut attributes.spec)? {
                return Ok(());
            }
            if meta.path.is_ident("key") {
                attributes.key = Some(meta.value()?.parse::<Path>()?);
            } else if meta.path.is_ident("name") {
                attributes.name = Some(meta.value()?.parse::<LitStr>()?);
            } else if meta.path.is_ident("flatten") {
                attributes.flatten = Some(key_span(&meta));
            } else if meta.path.is_ident("content") {
                attributes.content = Some(key_span(&meta));
                if meta.input.peek(syn::token::Paren) {
                    meta.parse_nested_meta(|setting| {
                        if !setting.path.is_ident("max") {
                            return Err(unknown_key(&setting, "`max`"));
                        }
                        if attributes.max.is_some() {
                            return Err(setting.error("duplicate `max`"));
                        }
                        attributes.max = Some(setting.value()?.parse()?);
                        Ok(())
                    })?;
                }
            } else if meta.path.is_ident("required") {
                attributes.required = Some(key_span(&meta));
            } else {
                return Err(unknown_key(
                    &meta,
                    "`default`, `key`, `affects`, `inherits`, `name`, `flatten`, `content` or `required`",
                ));
            }
            Ok(())
        })?;
    }
    if let Some(attributes) = &found
        && attributes.flatten.is_some()
        && (attributes.sets_property() || attributes.name.is_some() || attributes.content.is_some())
    {
        return Err(Error::new_spanned(
            field,
            "`flatten` takes no other settings: the group's properties carry their own",
        ));
    }
    if let Some(attributes) = &found
        && attributes.required.is_some()
        && (attributes.sets_property()
            || attributes.name.is_some()
            || attributes.flatten.is_some()
            || attributes.content.is_some())
    {
        return Err(Error::new_spanned(
            field,
            "`required` takes no other settings: the code that creates the type gives the field its value",
        ));
    }
    if let Some(attributes) = &found
        && let Some(key) = &attributes.key
        && (!attributes.spec.affects.is_empty() || attributes.spec.inherits.is_some())
    {
        return Err(Error::new_spanned(
            key,
            "a shared `key` already holds `affects` and `inherits`; set them on the key instead",
        ));
    }
    Ok(found)
}

/// The span of a `ui` key, for the setting it turns on.
fn key_span(meta: &ParseNestedMeta) -> Span {
    meta.path
        .get_ident()
        .map_or_else(Span::call_site, Ident::span)
}

/// The error for a `ui` key that isn't one of `expected`.
pub fn unknown_key(meta: &ParseNestedMeta, expected: &str) -> Error {
    let key = meta
        .path
        .get_ident()
        .map_or_else(|| "?".to_owned(), ToString::to_string);
    meta.error(format_args!(
        "unknown `ui` key `{key}`; expected {expected}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use syn::{DeriveInput, parse_quote};

    /// Returns the first field of `input`.
    fn first_field(input: &DeriveInput) -> &Field {
        let syn::Data::Struct(data) = &input.data else {
            unreachable!("tests pass structs")
        };
        data.fields.iter().next().expect("the struct has a field")
    }

    /// The attributes of the first field of `input`.
    fn field_attributes(input: &DeriveInput) -> FieldAttributes {
        parse_field_attributes(first_field(input))
            .expect("valid attributes")
            .expect("has #[ui]")
    }

    // A field's `affects` lists stages joined with `|`, beside its other settings.
    #[test]
    fn affects_lists_stages() {
        let input: DeriveInput = parse_quote! {
            struct Text { #[ui(affects = layout | render, inherits, default = 12.0)] size: u8 }
        };

        let attributes = field_attributes(&input);

        let stages: Vec<String> = attributes
            .spec
            .affects
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(stages, ["layout", "render"]);
        assert!(attributes.spec.inherits.is_some() && attributes.spec.default.is_some());
    }

    // `affects` keeps any name as written: artic-core's `Affects` decides which stages exist.
    #[test]
    fn affects_names_any_stage() {
        let input: DeriveInput =
            parse_quote! { struct Text { #[ui(affects = render | layut)] size: u8 } };

        let attributes = field_attributes(&input);

        let stages: Vec<String> = attributes
            .spec
            .affects
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(stages, ["render", "layut"]);
    }

    // A stage is written in lowercase, as artic's docs and every example write it, so there is one
    // spelling of each.
    #[test]
    fn affects_takes_lowercase_stages() {
        let input: DeriveInput =
            parse_quote! { struct Text { #[ui(affects = render | Layout)] size: u8 } };

        let error = parse_field_attributes(first_field(&input)).expect_err("a capitalized stage");

        assert_eq!(
            error.to_string(),
            "write the stage `Layout` in lowercase, as `layout`"
        );
    }

    // A bare `inherits` replaces what the field inherits, and `inherits = path` combines with it.
    #[test]
    fn inherits_takes_a_combining_function() {
        let replace: DeriveInput = parse_quote! { struct A { #[ui(inherits)] size: u8 } };
        let combine: DeriveInput =
            parse_quote! { struct A { #[ui(inherits = and)] enabled: bool } };

        assert!(matches!(
            field_attributes(&replace).spec.inherits,
            Some(Inherits::Replace)
        ));
        assert!(
            matches!(field_attributes(&combine).spec.inherits, Some(Inherits::Combine(path)) if path.is_ident("and"))
        );
    }

    // A bare `#[ui]` marks the field with no settings, and no attribute means not a UI field.
    #[test]
    fn bare_and_missing_field_attributes() {
        let bare: DeriveInput = parse_quote! { struct A { #[ui] value: u8 } };
        let missing: DeriveInput = parse_quote! { struct A { value: u8 } };

        assert!(
            parse_field_attributes(first_field(&bare))
                .expect("valid")
                .is_some()
        );
        assert!(
            parse_field_attributes(first_field(&missing))
                .expect("valid")
                .is_none()
        );
    }

    // `default`, `key`, `affects` and `inherits` each make a field a property; `name` alone
    // doesn't.
    #[test]
    fn each_property_setting_is_property_only() {
        let sets = |input: DeriveInput| field_attributes(&input).sets_property();

        assert!(sets(parse_quote! { struct A { #[ui(default = 1)] a: u8 } }));
        assert!(sets(parse_quote! { struct A { #[ui(key = KEY)] a: u8 } }));
        assert!(sets(
            parse_quote! { struct A { #[ui(affects = layout)] a: u8 } }
        ));
        assert!(sets(parse_quote! { struct A { #[ui(inherits)] a: u8 } }));
        assert!(!sets(parse_quote! { struct A { #[ui(name = "B")] a: u8 } }));
        assert!(!sets(parse_quote! { struct A { #[ui] a: u8 } }));
    }

    // `flatten` takes no other setting, each one refused alone.
    #[test]
    fn flatten_takes_no_other_setting() {
        for setting in [
            "default = 1",
            "key = KEY",
            "affects = layout",
            "inherits",
            "name = \"B\"",
            "content",
        ] {
            let setting: proc_macro2::TokenStream = setting.parse().expect("tokens");
            let input: DeriveInput = parse_quote! { struct A { #[ui(flatten, #setting)] a: u8 } };

            let error =
                parse_field_attributes(first_field(&input)).expect_err(&setting.to_string());

            assert!(
                error
                    .to_string()
                    .starts_with("`flatten` takes no other settings"),
                "{setting}"
            );
        }
    }

    // `required` takes no other setting, each one refused alone.
    #[test]
    fn required_takes_no_other_setting() {
        for setting in [
            "default = 1",
            "key = KEY",
            "affects = layout",
            "inherits",
            "name = \"B\"",
            "flatten",
            "content",
        ] {
            let setting: proc_macro2::TokenStream = setting.parse().expect("tokens");
            let input: DeriveInput = parse_quote! { struct A { #[ui(required, #setting)] a: u8 } };

            let error =
                parse_field_attributes(first_field(&input)).expect_err(&setting.to_string());

            assert!(
                error
                    .to_string()
                    .starts_with("`required` takes no other settings"),
                "{setting}"
            );
        }
    }

    // A shared key can't be combined with `affects` or `inherits`, which the key already holds.
    #[test]
    fn key_with_affects_is_an_error() {
        let input: DeriveInput = parse_quote! {
            struct Text { #[ui(key = FONT_SIZE, affects = layout)] size: u8 }
        };

        let error = parse_field_attributes(first_field(&input)).expect_err("conflict");

        assert!(
            error
                .to_string()
                .starts_with("a shared `key` already holds")
        );
    }
}
